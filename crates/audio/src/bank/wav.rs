//! WAV files: writing 16-bit or 32-bit float PCM with optional loop points (a
//! `smpl` chunk, which samplers and most editors read), and reading them back.

use anyhow::{Context, Result, bail};
use std::io::Write;
use std::path::Path;

use super::decode::Pcm;
use super::le;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum WavFormat {
    #[default]
    Pcm16,
    Float32,
}

impl WavFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pcm16 => "16-bit PCM",
            Self::Float32 => "32-bit float",
        }
    }
}

/// The complete WAV file as bytes. `loop_points` are (start, end-exclusive) frames.
pub fn to_bytes(pcm: &Pcm, format: WavFormat, loop_points: Option<(u32, u32)>) -> Vec<u8> {
    let ch = pcm.channels.max(1);
    let (tag, bits) = match format {
        WavFormat::Pcm16 => (1u16, 16u16),
        WavFormat::Float32 => (3u16, 32u16),
    };
    let block = ch * bits / 8;
    let mut data = Vec::with_capacity(pcm.samples.len() * usize::from(bits / 8));
    match format {
        WavFormat::Pcm16 => {
            for &s in &pcm.samples {
                let v = if s.is_finite() { (s * 32767.0).round().clamp(-32768.0, 32767.0) as i16 } else { 0 };
                data.extend_from_slice(&v.to_le_bytes());
            }
        }
        WavFormat::Float32 => {
            for &s in &pcm.samples {
                data.extend_from_slice(&(if s.is_finite() { s } else { 0.0 }).to_le_bytes());
            }
        }
    }
    let mut body = b"WAVE".to_vec();
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&tag.to_le_bytes());
    fmt.extend_from_slice(&ch.to_le_bytes());
    fmt.extend_from_slice(&pcm.sample_rate.to_le_bytes());
    fmt.extend_from_slice(&(pcm.sample_rate * u32::from(block)).to_le_bytes());
    fmt.extend_from_slice(&block.to_le_bytes());
    fmt.extend_from_slice(&bits.to_le_bytes());
    if format == WavFormat::Float32 {
        fmt.extend_from_slice(&0u16.to_le_bytes());
    }
    push_chunk(&mut body, b"fmt ", &fmt);
    if format == WavFormat::Float32 {
        push_chunk(&mut body, b"fact", &(pcm.frames() as u32).to_le_bytes());
    }
    push_chunk(&mut body, b"data", &data);
    if let Some((start, end)) = loop_points.filter(|&(a, b)| b > a) {
        let mut smpl = Vec::new();
        let period = 1_000_000_000u32.checked_div(pcm.sample_rate).unwrap_or(0);
        for v in [0u32, 0, period, 60, 0, 0, 0, 1, 0] {
            smpl.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0u32, 0, start, end - 1, 0, 0] {
            smpl.extend_from_slice(&v.to_le_bytes());
        }
        push_chunk(&mut body, b"smpl", &smpl);
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

fn push_chunk(out: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        out.push(0);
    }
}

/// Writes a WAV file, creating the parent folder.
pub fn write(path: &Path, pcm: &Pcm, format: WavFormat, loop_points: Option<(u32, u32)>) -> Result<()> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let bytes = to_bytes(pcm, format, loop_points);
    let mut f = std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?;
    f.write_all(&bytes)?;
    Ok(())
}

/// Reads 8/16/24/32-bit integer or 32-bit float WAV data and its first loop.
pub fn from_bytes(d: &[u8]) -> Result<(Pcm, Option<(u32, u32)>)> {
    if d.get(0..4) != Some(b"RIFF") || d.get(8..12) != Some(b"WAVE") {
        bail!("not a WAV file");
    }
    let mut pos = 12;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    let mut lp = None;
    while pos + 8 <= d.len() {
        let id = &d[pos..pos + 4];
        let size = le::u32(d, pos + 4).context("chunk header")? as usize;
        let body = &d[pos + 8..(pos + 8).saturating_add(size).min(d.len())];
        match id {
            b"fmt " => {
                let tag = le::u16(body, 0).context("fmt")?;
                let tag = if tag == 0xFFFE { le::u16(body, 24).context("fmt extensible")? } else { tag };
                fmt = Some((tag, le::u16(body, 2).context("fmt")?, le::u32(body, 4).context("fmt")?, le::u16(body, 14).context("fmt")?));
            }
            b"data" => data = Some(body),
            b"smpl" => {
                if le::u32(body, 28).unwrap_or(0) > 0
                    && let (Some(a), Some(b)) = (le::u32(body, 36 + 8), le::u32(body, 36 + 12))
                {
                    lp = Some((a, b.saturating_add(1)));
                }
            }
            _ => {}
        }
        pos = pos.saturating_add(8).saturating_add(size).saturating_add(size & 1);
    }
    let (tag, channels, rate, bits) = fmt.context("WAV without fmt chunk")?;
    let data = data.context("WAV without data chunk")?;
    if channels == 0 {
        bail!("WAV with no channels");
    }
    let samples: Vec<f32> = match (tag, bits) {
        (1, 8) => data.iter().map(|&b| (f32::from(b) - 128.0) / 128.0).collect(),
        (1, 16) => data.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect(),
        (1, 24) => data.as_chunks::<3>().0.iter().map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0).collect(),
        (1, 32) => data.as_chunks::<4>().0.iter().map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0).collect(),
        (3, 32) => data.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect(),
        _ => bail!("unsupported WAV format {tag}/{bits}-bit"),
    };
    let mut pcm = Pcm::new(rate, channels, samples);
    let whole = pcm.samples.len() - pcm.samples.len() % usize::from(channels);
    pcm.samples.truncate(whole);
    Ok((pcm, lp))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone() -> Pcm {
        let s: Vec<f32> = (0..2000).map(|i| ((i as f32) * 0.05).sin() * 0.8).collect();
        Pcm::new(32000, 2, s)
    }

    #[test]
    fn round_trips_16_bit_and_float_with_loops() {
        let pcm = tone();
        let (back, lp) = from_bytes(&to_bytes(&pcm, WavFormat::Float32, Some((100, 900)))).unwrap();
        assert_eq!(back, pcm);
        assert_eq!(lp, Some((100, 900)));
        let (back, lp) = from_bytes(&to_bytes(&pcm, WavFormat::Pcm16, None)).unwrap();
        assert_eq!(lp, None);
        assert_eq!((back.sample_rate, back.channels, back.frames()), (32000, 2, 1000));
        let err = back.samples.iter().zip(&pcm.samples).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(err < 1.0 / 16000.0, "{err}");
    }

    #[test]
    fn bad_wavs_are_errors() {
        assert!(from_bytes(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(from_bytes(b"nope").is_err());
        let bytes = to_bytes(&tone(), WavFormat::Pcm16, Some((1, 5)));
        for cut in (0..bytes.len()).step_by(7) {
            let _ = from_bytes(&bytes[..cut]);
        }
        // Clipping and NaN are written safely.
        let loud = Pcm::new(8000, 1, vec![2.0, -2.0, f32::NAN]);
        let (back, _) = from_bytes(&to_bytes(&loud, WavFormat::Pcm16, None)).unwrap();
        assert_eq!(back.samples[2], 0.0);
        assert!(back.samples[0] > 0.99 && back.samples[1] < -0.99);
    }
}
