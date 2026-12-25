//! Subsound data to `f32` PCM.

use anyhow::{Result, bail};

use super::fsb5::{Codec, Subsound};
use super::vorbis::VorbisSetups;
use super::{fadpcm, le};

/// Most sample frames decoded for one sound (about 50 minutes at 48 kHz).
pub const MAX_FRAMES: u32 = 48_000 * 60 * 50;

/// Decoded audio: interleaved `f32` samples in -1..1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pcm {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl Pcm {
    pub fn new(sample_rate: u32, channels: u16, samples: Vec<f32>) -> Self {
        Self { sample_rate, channels: channels.max(1), samples }
    }

    /// Length in sample frames.
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }

    pub fn duration_secs(&self) -> f64 {
        if self.sample_rate == 0 { 0.0 } else { self.frames() as f64 / f64::from(self.sample_rate) }
    }

    /// Largest absolute sample.
    pub fn peak(&self) -> f32 {
        self.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }

    /// Root mean square over all samples.
    pub fn rms(&self) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        (self.samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / self.samples.len() as f64).sqrt() as f32
    }

    /// One channel as its own buffer.
    pub fn channel(&self, c: usize) -> Vec<f32> {
        let ch = usize::from(self.channels.max(1));
        self.samples.iter().skip(c).step_by(ch).copied().collect()
    }

    /// Frames `start..end` (clamped) as a new buffer.
    pub fn slice(&self, start: usize, end: usize) -> Pcm {
        let ch = usize::from(self.channels.max(1));
        let end = end.min(self.frames());
        let start = start.min(end);
        Pcm::new(self.sample_rate, self.channels, self.samples[start * ch..end * ch].to_vec())
    }
}

/// Why a sound can't be decoded, if it can't. Checks the codec and, for Vorbis,
/// that its setup header is known and the decoder is built in.
pub fn support(codec: Codec, sound: &Subsound, setups: Option<&VorbisSetups>) -> Result<(), String> {
    match codec {
        Codec::Fadpcm | Codec::Pcm8 | Codec::Pcm16 | Codec::Pcm24 | Codec::Pcm32 | Codec::PcmFloat => Ok(()),
        Codec::Vorbis => {
            if !cfg!(feature = "vorbis") {
                return Err("Vorbis decoding is not built in".into());
            }
            let crc = sound.vorbis_crc.ok_or("Vorbis sound without a setup id")?;
            match setups {
                Some(s) if s.get(crc).is_some() => Ok(()),
                Some(s) if s.is_empty() => Err("the Vorbis tables of the game are missing (they are in fmod.dll, or libfmod.so on Android)".into()),
                _ => Err(format!("its Vorbis tables ({crc:08x}) cannot be read from the game's sound library")),
            }
        }
        other => Err(format!("unsupported codec ({})", other.label())),
    }
}

/// Decodes one subsound's data (exactly its `data_size` bytes).
pub fn decode(codec: Codec, sound: &Subsound, data: &[u8], setups: Option<&VorbisSetups>) -> Result<Pcm> {
    if let Err(why) = support(codec, sound, setups) {
        bail!(why);
    }
    let ch = sound.channels.max(1);
    let chs = usize::from(ch);
    let frames = sound.samples.min(MAX_FRAMES);
    let samples: Vec<f32> = match codec {
        Codec::Fadpcm => fadpcm::decode(data, ch, frames),
        Codec::Pcm8 => data.iter().take(frames as usize * chs).map(|&b| (f32::from(b) - 128.0) / 128.0).collect(),
        Codec::Pcm16 => (0..(data.len() / 2).min(frames as usize * chs))
            .filter_map(|i| le::i16(data, i * 2))
            .map(|s| f32::from(s) / 32768.0)
            .collect(),
        Codec::Pcm24 => data
            .as_chunks::<3>()
            .0
            .iter()
            .take(frames as usize * chs)
            .map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0)
            .collect(),
        Codec::Pcm32 => (0..(data.len() / 4).min(frames as usize * chs))
            .filter_map(|i| le::u32(data, i * 4))
            .map(|s| s as i32 as f32 / 2_147_483_648.0)
            .collect(),
        Codec::PcmFloat => (0..(data.len() / 4).min(frames as usize * chs))
            .filter_map(|i| le::u32(data, i * 4))
            .map(|s| {
                let f = f32::from_bits(s);
                if f.is_finite() { f } else { 0.0 }
            })
            .collect(),
        #[cfg(feature = "vorbis")]
        Codec::Vorbis => {
            let setup = setups.and_then(|s| s.get(sound.vorbis_crc.unwrap_or(0))).unwrap_or(&[]);
            super::vorbis::decode(data, ch, sound.sample_rate, frames, setup)?
        }
        other => bail!("unsupported codec ({})", other.label()),
    };
    if samples.is_empty() {
        bail!("no audio decoded");
    }
    let whole = samples.len() - samples.len() % chs;
    let mut samples = samples;
    samples.truncate(whole);
    Ok(Pcm::new(sound.sample_rate, ch, samples))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::fsb5::{build_test_fsb, parse};

    fn one(codec_mode: u32, channels: u16, samples: u32, data: Vec<u8>) -> (Codec, Subsound, Vec<u8>) {
        let fsb = build_test_fsb(codec_mode, &[("t", 22050, channels, samples, None, data)]);
        let f = parse(&fsb).unwrap();
        let s = f.subsounds[0].clone();
        let start = (f.data_start + s.data_offset) as usize;
        let bytes = fsb[start..start + s.data_size as usize].to_vec();
        (f.codec, s, bytes)
    }

    #[test]
    fn pcm16_and_pcm8_decode() {
        let mut d = Vec::new();
        for v in [0i16, 16384, -16384, 32767] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        let (c, s, bytes) = one(2, 2, 2, d);
        let pcm = decode(c, &s, &bytes, None).unwrap();
        assert_eq!(pcm.frames(), 2);
        assert_eq!(pcm.samples[1], 0.5);
        assert_eq!(pcm.channel(1), vec![0.5, 32767.0 / 32768.0]);
        let (c, s, bytes) = one(1, 1, 3, vec![128, 255, 0]);
        let pcm = decode(c, &s, &bytes, None).unwrap();
        assert_eq!(pcm.samples, vec![0.0, 127.0 / 128.0, -1.0]);
    }

    #[test]
    fn unsupported_codecs_are_reported_not_decoded() {
        let (_, s, bytes) = one(10, 1, 10, vec![0; 64]);
        let err = decode(Codec::Xma, &s, &bytes, None).unwrap_err().to_string();
        assert!(err.contains("XMA"), "{err}");
        let mut v = s.clone();
        v.vorbis_crc = Some(42);
        assert!(support(Codec::Vorbis, &v, Some(&VorbisSetups::default())).is_err());
        assert!(decode(Codec::Vorbis, &v, &[1, 2, 3], None).is_err());
    }

    #[test]
    fn short_data_is_an_error_or_short_sound() {
        let (c, s, _) = one(16, 1, 10_000, vec![0; 0x8c]);
        assert!(decode(c, &s, &[], None).is_err());
        let pcm = decode(c, &s, &[0; 0x8c * 3 + 5], None).unwrap();
        assert_eq!(pcm.frames(), 768);
        assert_eq!(pcm.slice(10, 20).frames(), 10);
        assert_eq!(pcm.slice(900, 20).frames(), 0);
    }
}
