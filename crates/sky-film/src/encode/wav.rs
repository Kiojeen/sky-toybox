//! Writes 48 kHz stereo WAV files as the samples arrive.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use anyhow::{Context, Result, ensure};

use super::settings::SAMPLE_RATE;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Depth {
    /// 24-bit integers, which every editor opens.
    Int24,
    /// The mixer's own samples, for handing on to ffmpeg.
    Float32,
}

impl Depth {
    fn bytes(self) -> u32 {
        match self {
            Self::Int24 => 3,
            Self::Float32 => 4,
        }
    }
}

const HEADER: u32 = 44;

pub(super) struct WavWriter {
    out: BufWriter<File>,
    depth: Depth,
    data_bytes: u64,
}

impl WavWriter {
    pub fn create(path: &Path, depth: Depth) -> Result<Self> {
        let file = File::create(path).with_context(|| format!("Could not create {}", path.display()))?;
        let mut out = BufWriter::with_capacity(1 << 16, file);
        out.write_all(&header(depth, 0))?;
        Ok(Self { out, depth, data_bytes: 0 })
    }

    /// Interleaved left and right, full scale at ±1.
    pub fn push(&mut self, samples: &[f32]) -> Result<()> {
        self.data_bytes += samples.len() as u64 * u64::from(self.depth.bytes());
        ensure!(
            self.data_bytes <= u64::from(u32::MAX - HEADER),
            "The sound is too long for a WAV file (4 GB)."
        );
        for &s in samples {
            match self.depth {
                Depth::Float32 => self.out.write_all(&s.to_le_bytes())?,
                Depth::Int24 => {
                    let v = (f64::from(s).clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                    self.out.write_all(&v.to_le_bytes()[..3])?;
                }
            }
        }
        Ok(())
    }

    /// Fills in the sizes left open at the start of the file.
    pub fn finish(mut self) -> Result<()> {
        if self.data_bytes % 2 == 1 {
            self.out.write_all(&[0])?;
        }
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&header(self.depth, self.data_bytes as u32))?;
        self.out.flush()?;
        Ok(())
    }
}

fn header(depth: Depth, data_bytes: u32) -> [u8; HEADER as usize] {
    let frame = 2 * depth.bytes();
    let format: u16 = if depth == Depth::Float32 { 3 } else { 1 };
    let mut h = [0; HEADER as usize];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(HEADER - 8 + data_bytes + data_bytes % 2).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&format.to_le_bytes());
    h[22..24].copy_from_slice(&2u16.to_le_bytes());
    h[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(SAMPLE_RATE * frame).to_le_bytes());
    h[32..34].copy_from_slice(&(frame as u16).to_le_bytes());
    h[34..36].copy_from_slice(&(depth.bytes() as u16 * 8).to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}
