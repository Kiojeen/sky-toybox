//! FADPCM, FMOD's own ADPCM (FSB5 codec 16).
//!
//! Each channel is a run of 0x8C-byte frames; stereo sounds interleave one
//! frame per channel. A frame holds 256 samples:
//!
//! * `0x00` u32: eight 4-bit predictor indices, one per 32-sample subframe
//! * `0x04` u32: eight 4-bit shifts, one per subframe
//! * `0x08` i16, `0x0A` i16: the two previous samples
//! * `0x0C`: 8 subframes × 16 bytes of 4-bit residuals (low nibble first,
//!   read as little-endian 32-bit words)
//!
//! Each sample is `(nibble << shift) + (hist1 * c1 - hist2 * c2) / 64`, clamped
//! to 16 bits, with the predictor pair `(c1, c2)` from a fixed table. This is
//! the scheme documented by vgmstream's FADPCM decoder, written fresh here.

/// Bytes per frame of one channel.
pub const FRAME_BYTES: usize = 0x8C;
/// Samples per frame of one channel.
pub const FRAME_SAMPLES: usize = 256;

const COEFS: [(i32, i32); 8] = [(0, 0), (60, 0), (122, 60), (115, 52), (98, 55), (0, 0), (0, 0), (0, 0)];

/// Decodes one frame into 256 samples.
pub fn decode_frame(frame: &[u8; FRAME_BYTES], out: &mut [i16; FRAME_SAMPLES]) {
    let word = |o: usize| u32::from_le_bytes([frame[o], frame[o + 1], frame[o + 2], frame[o + 3]]);
    let coefs = word(0);
    let shifts = word(4);
    let mut hist1 = i32::from(i16::from_le_bytes([frame[8], frame[9]]));
    let mut hist2 = i32::from(i16::from_le_bytes([frame[10], frame[11]]));
    let mut n = 0;
    for sub in 0..8 {
        let index = (((coefs >> (sub * 4)) & 0x0F) % 7) as usize;
        let shift = ((shifts >> (sub * 4)) & 0x0F) as i32;
        let (c1, c2) = COEFS[index];
        for w in 0..4 {
            let nibbles = word(0x0C + sub * 0x10 + w * 4);
            for k in 0..8 {
                let nib = ((nibbles >> (k * 4)) & 0x0F) as i32;
                // Sign-extend the nibble and scale it by 2^shift (kept at 6 extra
                // bits of precision until the predictor is added).
                let residual = ((nib << 28) >> 22) << shift;
                let sample = ((residual + hist1 * c1 - hist2 * c2) >> 6).clamp(-32768, 32767);
                out[n] = sample as i16;
                n += 1;
                hist2 = hist1;
                hist1 = sample;
            }
        }
    }
}

/// Decodes a whole FADPCM sound to interleaved `f32` in -1..1. Stops after
/// `samples` frames (pass `u32::MAX` for everything) or at the end of the data;
/// a partial trailing frame is ignored.
pub fn decode(data: &[u8], channels: u16, samples: u32) -> Vec<f32> {
    let ch = usize::from(channels.max(1));
    let block = FRAME_BYTES * ch;
    let frames = data.len() / block;
    let total = (frames * FRAME_SAMPLES).min(samples as usize);
    let mut out = vec![0f32; total * ch];
    let mut pcm = [0i16; FRAME_SAMPLES];
    for f in 0..frames {
        let first = f * FRAME_SAMPLES;
        if first >= total {
            break;
        }
        let n = (total - first).min(FRAME_SAMPLES);
        for c in 0..ch {
            let start = f * block + c * FRAME_BYTES;
            let Some(frame) = data.get(start..start + FRAME_BYTES).and_then(|s| <&[u8; FRAME_BYTES]>::try_from(s).ok()) else {
                continue;
            };
            decode_frame(frame, &mut pcm);
            for (i, &s) in pcm[..n].iter().enumerate() {
                out[(first + i) * ch + c] = f32::from(s) / 32768.0;
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A frame with one predictor/shift for all subframes and the given nibbles.
    pub fn frame(index: u32, shift: u32, hist: (i16, i16), nibbles: &[u8; 256]) -> [u8; FRAME_BYTES] {
        let mut f = [0u8; FRAME_BYTES];
        let rep = |v: u32| (0..8).fold(0u32, |a, i| a | (v << (i * 4)));
        f[0..4].copy_from_slice(&rep(index).to_le_bytes());
        f[4..8].copy_from_slice(&rep(shift).to_le_bytes());
        f[8..10].copy_from_slice(&hist.0.to_le_bytes());
        f[10..12].copy_from_slice(&hist.1.to_le_bytes());
        for (i, pair) in nibbles.chunks(2).enumerate() {
            f[0x0C + i] = (pair[0] & 0x0F) | (pair[1] << 4);
        }
        f
    }

    #[test]
    fn predictor_zero_is_scaled_nibbles() {
        let mut nib = [0u8; 256];
        for (i, n) in nib.iter_mut().enumerate() {
            *n = (i % 16) as u8;
        }
        let mut out = [0i16; 256];
        decode_frame(&frame(0, 4, (0, 0), &nib), &mut out);
        for (i, &s) in out.iter().enumerate() {
            let v = (i % 16) as i32;
            let signed = if v >= 8 { v - 16 } else { v };
            assert_eq!(i32::from(s), signed << 4, "sample {i}");
        }
    }

    #[test]
    fn predictor_follows_history_and_clamps() {
        // Index 1: s = (r + 60*h1) >> 6 with zero residual decays from h1.
        let mut out = [0i16; 256];
        decode_frame(&frame(1, 0, (6400, 0), &[0; 256]), &mut out);
        assert_eq!(out[0], 6000);
        assert_eq!(out[1], 5625);
        assert!(out[255].abs() < out[0].abs());
        // Large shift and max residual clamps instead of wrapping.
        decode_frame(&frame(0, 15, (0, 0), &[7; 256]), &mut out);
        assert!(out.iter().all(|&s| s == 32767));
        decode_frame(&frame(0, 15, (0, 0), &[8; 256]), &mut out);
        assert!(out.iter().all(|&s| s == -32768));
    }

    #[test]
    fn stereo_interleave_and_truncation() {
        let mut data = Vec::new();
        data.extend_from_slice(&frame(0, 8, (0, 0), &[1; 256]));
        data.extend_from_slice(&frame(0, 8, (0, 0), &[15; 256]));
        data.extend_from_slice(&[0xAB; 50]); // partial frame: ignored
        let pcm = decode(&data, 2, 100);
        assert_eq!(pcm.len(), 200);
        assert!((pcm[0] - 256.0 / 32768.0).abs() < 1e-6);
        assert!((pcm[1] + 256.0 / 32768.0).abs() < 1e-6);
        assert!(decode(&[1, 2, 3], 1, 1000).is_empty());
        assert!(decode(&[], 0, 0).is_empty());
    }
}
