//! FSB5 sound banks: the sample container inside an FMOD Studio bank.
//!
//! Layout: a fixed header (`FSB5`, version, subsound count, sizes of the
//! subsound headers and of the name table, data size, codec), then one 64-bit
//! packed header per subsound, each optionally followed by "extra" chunks
//! (channel count, sample rate, loop points, Vorbis setup id, ...), then the
//! name table (one offset per subsound, NUL-terminated names), then the sample
//! data. Subsounds are stored back to back; each one's size is the gap to the
//! next one's offset.

use anyhow::{Context, Result, bail};

use super::le;

/// Header size of version 1 files (Sky's); version 0 headers are 4 bytes longer.
pub const HEADER_V1: usize = 0x3C;
pub const HEADER_V0: usize = 0x40;
/// Sanity limits for values read from files.
pub const MAX_SUBSOUNDS: u32 = 1 << 20;
pub const MAX_TABLE_BYTES: u32 = 256 << 20;

/// FMOD's sample formats (`FMOD_SOUND_FORMAT`), as stored in the FSB5 header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    Pcm8,
    Pcm16,
    Pcm24,
    Pcm32,
    PcmFloat,
    GcAdpcm,
    ImaAdpcm,
    Vag,
    HeVag,
    Xma,
    Mpeg,
    Celt,
    Atrac9,
    Xwma,
    Vorbis,
    Fadpcm,
    Opus,
    Unknown(u32),
}

impl Codec {
    pub fn from_mode(mode: u32) -> Self {
        match mode {
            1 => Self::Pcm8,
            2 => Self::Pcm16,
            3 => Self::Pcm24,
            4 => Self::Pcm32,
            5 => Self::PcmFloat,
            6 => Self::GcAdpcm,
            7 => Self::ImaAdpcm,
            8 => Self::Vag,
            9 => Self::HeVag,
            10 => Self::Xma,
            11 => Self::Mpeg,
            12 => Self::Celt,
            13 => Self::Atrac9,
            14 => Self::Xwma,
            15 => Self::Vorbis,
            16 => Self::Fadpcm,
            17 => Self::Opus,
            m => Self::Unknown(m),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pcm8 => "PCM 8-bit",
            Self::Pcm16 => "PCM 16-bit",
            Self::Pcm24 => "PCM 24-bit",
            Self::Pcm32 => "PCM 32-bit",
            Self::PcmFloat => "PCM float",
            Self::GcAdpcm => "GameCube ADPCM",
            Self::ImaAdpcm => "IMA ADPCM",
            Self::Vag => "VAG",
            Self::HeVag => "HEVAG",
            Self::Xma => "XMA",
            Self::Mpeg => "MPEG",
            Self::Celt => "CELT",
            Self::Atrac9 => "ATRAC9",
            Self::Xwma => "xWMA",
            Self::Vorbis => "Vorbis",
            Self::Fadpcm => "FADPCM",
            Self::Opus => "Opus",
            Self::Unknown(_) => "Unknown",
        }
    }
}

/// An extra chunk after a subsound header: its type and payload size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtraChunk {
    pub kind: u8,
    pub size: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Subsound {
    pub index: u32,
    /// From the name table; `sound_<index>` when the bank has none.
    pub name: String,
    pub sample_rate: u32,
    pub channels: u16,
    /// Length in sample frames.
    pub samples: u32,
    /// Loop start and end (exclusive) in sample frames.
    pub loop_points: Option<(u32, u32)>,
    /// Offset of the sound's data from the start of the FSB5 data section.
    pub data_offset: u64,
    pub data_size: u64,
    /// The Vorbis setup header id (CRC-32 of the header FMOD leaves out).
    pub vorbis_crc: Option<u32>,
    pub extra: Vec<ExtraChunk>,
}

impl Subsound {
    pub fn duration_secs(&self) -> f64 {
        if self.sample_rate == 0 { 0.0 } else { f64::from(self.samples) / f64::from(self.sample_rate) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fsb5 {
    pub version: u32,
    pub codec: Codec,
    pub subsounds: Vec<Subsound>,
    /// Bytes from the `FSB5` magic to the data section.
    pub data_start: u64,
    pub data_size: u64,
}

impl Fsb5 {
    /// Total size of the FSB5 (header, tables and data).
    pub fn total_len(&self) -> u64 {
        self.data_start + self.data_size
    }
}

/// How many bytes from the `FSB5` magic [`parse`] needs (header, subsound headers
/// and name table). `prefix` must hold at least the first 0x40 bytes or the whole file.
pub fn header_len(prefix: &[u8]) -> Result<u64> {
    let (base, _, shs, nts, _, _) = fixed_header(prefix)?;
    Ok(base as u64 + u64::from(shs) + u64::from(nts))
}

/// (header size, count, subsound header bytes, name table bytes, data size, mode)
fn fixed_header(d: &[u8]) -> Result<(usize, u32, u32, u32, u32, u32)> {
    if d.get(0..4) != Some(b"FSB5") {
        bail!("not an FSB5 sound bank");
    }
    let r = |o| le::u32(d, o).context("FSB5 header cut short");
    let version = r(4)?;
    let count = r(8)?;
    let shs = r(0x0C)?;
    let nts = r(0x10)?;
    let data = r(0x14)?;
    let mode = r(0x18)?;
    let base = match version {
        0 => HEADER_V0,
        1 => HEADER_V1,
        v => bail!("unsupported FSB5 version {v}"),
    };
    if count == 0 || count > MAX_SUBSOUNDS {
        bail!("implausible subsound count {count}");
    }
    if shs > MAX_TABLE_BYTES || nts > MAX_TABLE_BYTES || u64::from(shs) < u64::from(count) * 8 {
        bail!("implausible FSB5 table sizes");
    }
    Ok((base, count, shs, nts, data, mode))
}

/// Parses the header, subsound table and names. `d` starts at the `FSB5` magic
/// and holds at least [`header_len`] bytes (the data itself is not needed).
pub fn parse(d: &[u8]) -> Result<Fsb5> {
    let (base, count, shs, nts, data_size, mode) = fixed_header(d)?;
    let version = le::u32(d, 4).unwrap_or(1);
    let table_end = base + shs as usize;
    let names_end = table_end + nts as usize;
    if d.len() < names_end {
        bail!("FSB5 tables cut short ({} of {} bytes)", d.len(), names_end);
    }
    let table = &d[base..table_end];
    let names = &d[table_end..names_end];
    let mut subsounds = Vec::with_capacity(count as usize);
    let mut pos = 0usize;
    for index in 0..count {
        let mode_bits = le::u64(table, pos).with_context(|| format!("subsound {index} header cut short"))?;
        pos += 8;
        let mut s = Subsound {
            index,
            name: String::new(),
            sample_rate: match (mode_bits >> 1) & 0x0F {
                0 => 4000,
                1 => 8000,
                2 => 11000,
                3 => 11025,
                4 => 16000,
                5 => 22050,
                6 => 24000,
                7 => 32000,
                8 => 44100,
                9 => 48000,
                10 => 96000,
                _ => 44100,
            },
            channels: match (mode_bits >> 5) & 0x03 {
                0 => 1,
                1 => 2,
                2 => 6,
                _ => 8,
            },
            samples: ((mode_bits >> 34) & 0x3FFF_FFFF) as u32,
            loop_points: None,
            data_offset: ((mode_bits >> 7) & 0x07FF_FFFF) << 5,
            data_size: 0,
            vorbis_crc: None,
            extra: Vec::new(),
        };
        let mut more = mode_bits & 1 != 0;
        while more {
            let head = le::u32(table, pos).with_context(|| format!("subsound {index} extra chunk cut short"))?;
            more = head & 1 != 0;
            let size = (head >> 1) & 0x00FF_FFFF;
            let kind = ((head >> 25) & 0x7F) as u8;
            let start = pos + 4;
            let body = table.get(start..start + size as usize).with_context(|| format!("subsound {index} extra chunk overruns"))?;
            match kind {
                1 => {
                    if let Some(&c) = body.first()
                        && c > 0
                    {
                        s.channels = u16::from(c);
                    }
                }
                2 => {
                    if let Some(r) = le::u32(body, 0)
                        && r > 0
                    {
                        s.sample_rate = r;
                    }
                }
                3 => {
                    if let (Some(a), Some(b)) = (le::u32(body, 0), le::u32(body, 4)) {
                        let end = b.saturating_add(1);
                        if end > a {
                            s.loop_points = Some((a, end));
                        }
                    }
                }
                0x0B => s.vorbis_crc = le::u32(body, 0),
                _ => {}
            }
            s.extra.push(ExtraChunk { kind, size });
            pos = start + size as usize;
        }
        if nts > 0
            && let Some(off) = le::u32(names, index as usize * 4)
            && let Some(rest) = names.get(off as usize..)
        {
            let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len()).min(1024);
            s.name = String::from_utf8_lossy(&rest[..end]).into_owned();
        }
        if s.name.is_empty() {
            s.name = format!("sound_{index}");
        }
        subsounds.push(s);
    }
    // Each sound runs up to the next sound's data (or the end of the data section).
    let mut starts: Vec<u64> = subsounds.iter().map(|s| s.data_offset).collect();
    starts.push(u64::from(data_size));
    starts.sort_unstable();
    for s in &mut subsounds {
        let next = starts.iter().copied().find(|&o| o > s.data_offset).unwrap_or(u64::from(data_size));
        s.data_size = next.saturating_sub(s.data_offset).min(u64::from(data_size).saturating_sub(s.data_offset));
        if let Some((a, b)) = s.loop_points {
            let b = b.min(s.samples);
            s.loop_points = (b > a).then_some((a, b));
        }
    }
    Ok(Fsb5 {
        version,
        codec: Codec::from_mode(mode),
        subsounds,
        data_start: names_end as u64,
        data_size: u64::from(data_size),
    })
}

/// Builds an FSB5 (version 1) for tests: each sound is (name, rate index or
/// explicit rate, channels, samples, loop, data).
#[cfg(test)]
pub(crate) type TestSound<'a> = (&'a str, u32, u16, u32, Option<(u32, u32)>, Vec<u8>);

#[cfg(test)]
pub(crate) fn build_test_fsb(mode: u32, sounds: &[TestSound]) -> Vec<u8> {
    let mut headers = Vec::new();
    let mut data = Vec::new();
    for (_, rate, channels, samples, lp, bytes) in sounds {
        while data.len() % 32 != 0 {
            data.push(0);
        }
        let off = (data.len() as u64) >> 5;
        let ch_bits = match channels {
            1 => 0,
            2 => 1,
            6 => 2,
            _ => 3,
        };
        let mut extras: Vec<(u8, Vec<u8>)> = vec![(2, rate.to_le_bytes().to_vec())];
        if let Some((a, b)) = lp {
            let mut v = a.to_le_bytes().to_vec();
            v.extend_from_slice(&(b - 1).to_le_bytes());
            extras.push((3, v));
        }
        let bits: u64 = 1 | (ch_bits << 5) | (off << 7) | ((*samples as u64) << 34);
        headers.extend_from_slice(&bits.to_le_bytes());
        for (i, (kind, body)) in extras.iter().enumerate() {
            let more = u32::from(i + 1 < extras.len());
            let head = more | ((body.len() as u32) << 1) | (u32::from(*kind) << 25);
            headers.extend_from_slice(&head.to_le_bytes());
            headers.extend_from_slice(body);
        }
        data.extend_from_slice(bytes);
    }
    let mut names = Vec::new();
    let mut strs = Vec::new();
    let table_len = sounds.len() * 4;
    for (name, ..) in sounds {
        names.extend_from_slice(&((table_len + strs.len()) as u32).to_le_bytes());
        strs.extend_from_slice(name.as_bytes());
        strs.push(0);
    }
    names.extend_from_slice(&strs);
    while names.len() % 16 != 0 {
        names.push(0);
    }
    let mut out = b"FSB5".to_vec();
    for v in [1u32, sounds.len() as u32, headers.len() as u32, names.len() as u32, data.len() as u32, mode] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.resize(HEADER_V1, 0);
    out.extend_from_slice(&headers);
    out.extend_from_slice(&names);
    out.extend_from_slice(&data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_subsounds_names_loops_and_sizes() {
        let fsb = build_test_fsb(
            16,
            &[
                ("first", 32000, 1, 512, Some((10, 500)), vec![1; 0x8c * 2]),
                ("second", 48000, 2, 256, None, vec![2; 0x8c * 2]),
            ],
        );
        assert_eq!(header_len(&fsb).unwrap(), parse(&fsb).unwrap().data_start);
        let f = parse(&fsb).unwrap();
        assert_eq!(f.codec, Codec::Fadpcm);
        assert_eq!(f.subsounds.len(), 2);
        let a = &f.subsounds[0];
        assert_eq!((a.name.as_str(), a.sample_rate, a.channels, a.samples), ("first", 32000, 1, 512));
        assert_eq!(a.loop_points, Some((10, 500)));
        assert_eq!(a.data_offset, 0);
        assert_eq!(a.data_size, 0x120); // padded to the next 32-byte boundary
        let b = &f.subsounds[1];
        assert_eq!((b.name.as_str(), b.sample_rate, b.channels), ("second", 48000, 2));
        assert_eq!(b.data_offset, 0x120);
        assert_eq!(b.data_size, 0x8c * 2);
        assert_eq!(f.total_len(), fsb.len() as u64);
    }

    #[test]
    fn rejects_and_survives_bad_headers() {
        assert!(parse(b"FSB4").is_err());
        assert!(parse(b"FSB5").is_err());
        let fsb = build_test_fsb(2, &[("x", 44100, 1, 4, None, vec![0; 8])]);
        for cut in 0..fsb.len() {
            let _ = parse(&fsb[..cut]);
        }
        let mut seed = 7u32;
        for _ in 0..2000 {
            let mut d = fsb.clone();
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let i = (seed as usize >> 8) % d.len();
            d[i] = (seed >> 3) as u8;
            if let Ok(f) = parse(&d) {
                for s in &f.subsounds {
                    assert!(s.data_offset + s.data_size <= f.data_size.max(s.data_offset));
                }
            }
        }
    }
}
