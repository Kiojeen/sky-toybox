//! MP4 files with one H.264 track and at most one AAC track.
//!
//! Samples go to a side file as they are made. When everything is known, the index (`moov`) is
//! written first and the samples are copied behind it, so the film starts playing before it is
//! fully downloaded.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, ensure};

use super::aac::{AacTrack, PACKET};
use super::h264::ParameterSets;
use super::settings::{Fps, SAMPLE_RATE};

/// Sizes and places of one track's samples in the side file.
#[derive(Default)]
struct Index {
    sizes: Vec<u32>,
    /// Offset of each run of neighbouring samples, and how many it holds.
    chunks: Vec<(u64, u32)>,
}

pub(super) struct Mp4Writer {
    side: BufWriter<File>,
    written: u64,
    fps: Fps,
    video: Index,
    /// Numbers, from 1, of the frames decoding can start at.
    keys: Vec<u32>,
    sound: Option<AacTrack>,
    sound_index: Index,
    sound_bytes: usize,
    /// Use 64-bit offsets. Set by itself once the file could pass 4 GB.
    pub wide: bool,
}

/// One coded picture: length-prefixed NAL units without parameter sets.
pub(super) struct Sample {
    pub data: Vec<u8>,
    pub key: bool,
}

impl Mp4Writer {
    /// `side` receives the samples until [`Mp4Writer::finish`] copies them to the real file.
    pub fn create(side: &Path, fps: Fps, sound: Option<AacTrack>) -> Result<Self> {
        let file = File::create(side).with_context(|| format!("Could not create {}", side.display()))?;
        Ok(Self {
            side: BufWriter::with_capacity(1 << 20, file),
            written: 0,
            fps,
            video: Index::default(),
            keys: Vec::new(),
            sound: sound.filter(|s| s.samples > 0),
            sound_index: Index::default(),
            sound_bytes: 0,
            wide: false,
        })
    }

    /// Appends pictures, then the sound heard while they show.
    pub fn push(&mut self, pictures: &[Sample]) -> Result<()> {
        self.video.chunks.push((self.written, pictures.len() as u32));
        for p in pictures {
            self.side.write_all(&p.data)?;
            self.written += p.data.len() as u64;
            self.video.sizes.push(p.data.len() as u32);
            if p.key {
                self.keys.push(self.video.sizes.len() as u32);
            }
        }
        let Some(sound) = &self.sound else { return Ok(()) };
        let until = self.fps.samples(self.video.sizes.len() as u64).min(sound.samples);
        // A packet is only fully heard with the next one's overlap, which the priming covers.
        let packets = (until + u64::from(sound.priming)).div_ceil(u64::from(PACKET)) as usize;
        let from = self.sound_index.sizes.len();
        let packets = packets.min(sound.sizes.len());
        if packets <= from {
            return Ok(());
        }
        let sizes = &sound.sizes[from..packets];
        let bytes = sizes.iter().map(|&n| n as usize).sum::<usize>();
        self.side.write_all(&sound.data[self.sound_bytes..self.sound_bytes + bytes])?;
        self.sound_index.chunks.push((self.written, sizes.len() as u32));
        self.sound_index.sizes.extend_from_slice(sizes);
        self.sound_bytes += bytes;
        self.written += bytes as u64;
        Ok(())
    }

    /// Writes the playable file. `check` runs between pieces of the copy and can stop it.
    pub fn finish(
        mut self,
        side: &Path,
        target: &Path,
        size: (u32, u32),
        sets: &ParameterSets,
        check: &dyn Fn() -> Result<()>,
    ) -> Result<()> {
        ensure!(!self.video.sizes.is_empty(), "There are no frames to save.");
        self.side.flush()?;
        // The index holds file offsets and its own length moves them, so it is built twice.
        // 64-bit offsets are used when anything could lie past 4 GB.
        let ftyp = make_box(b"ftyp", |b| {
            b.extend_from_slice(b"isom\0\0\x02\0isomiso2avc1mp41");
        });
        let wide = self.wide || self.written + (64 << 20) > u64::from(u32::MAX);
        let mdat_head = if wide { 16 } else { 8 };
        let len = self.moov(size, sets, 0, wide)?.len() as u64;
        let base = ftyp.len() as u64 + len + mdat_head;
        let moov = self.moov(size, sets, base, wide)?;

        let file = File::create(target).with_context(|| format!("Could not create {}", target.display()))?;
        let mut out = BufWriter::with_capacity(1 << 16, file);
        out.write_all(&ftyp)?;
        out.write_all(&moov)?;
        if wide {
            out.write_all(&1u32.to_be_bytes())?;
            out.write_all(b"mdat")?;
            out.write_all(&(self.written + mdat_head).to_be_bytes())?;
        } else {
            out.write_all(&((self.written + mdat_head) as u32).to_be_bytes())?;
            out.write_all(b"mdat")?;
        }
        out.flush()?;
        drop(self.side);
        let mut from = BufReader::new(File::open(side)?);
        let mut left = self.written;
        while left > 0 {
            check()?;
            let piece = left.min(64 << 20);
            let copied = std::io::copy(&mut (&mut from).take(piece), out.get_mut())?;
            ensure!(copied == piece, "The temporary file is shorter than expected.");
            left -= piece;
        }
        Ok(())
    }

    /// Ticks per second and per frame of the picture track. At least 10000 a second, since
    /// some players round times badly on coarse clocks.
    fn clock(&self) -> (u32, u32) {
        let mut scale = 1;
        while self.fps.num * scale < 10_000 {
            scale *= 2;
        }
        (self.fps.num * scale, self.fps.den * scale)
    }

    fn moov(&self, size: (u32, u32), sets: &ParameterSets, base: u64, wide: bool) -> Result<Vec<u8>> {
        let (timescale, delta) = self.clock();
        let frames = self.video.sizes.len() as u32;
        let duration = u64::from(frames) * u64::from(delta);
        let duration = u32::try_from(duration).context("The film is too long for an MP4 file.")?;

        Ok(make_box(b"moov", |b| {
            full_box(b, b"mvhd", 0, 0, |b| {
                put32(b, &[0, 0, timescale, duration, 0x10000]);
                b.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                b.extend_from_slice(&[0; 2]);
                matrix(b);
                put32(b, &[0; 6]);
                put32(b, &[3]);
            });
            // Pictures.
            push_box(b, b"trak", |b| {
                tkhd(b, 1, duration, 0, size);
                push_box(b, b"mdia", |b| {
                    mdhd(b, timescale, duration);
                    hdlr(b, b"vide", b"VideoHandler\0");
                    push_box(b, b"minf", |b| {
                        full_box(b, b"vmhd", 0, 1, |b| b.extend_from_slice(&[0; 8]));
                        dinf(b);
                        push_box(b, b"stbl", |b| {
                            full_box(b, b"stsd", 0, 0, |b| {
                                put32(b, &[1]);
                                avc1(b, size, sets);
                            });
                            full_box(b, b"stts", 0, 0, |b| put32(b, &[1, frames, delta]));
                            if self.keys.len() < self.video.sizes.len() {
                                full_box(b, b"stss", 0, 0, |b| {
                                    put32(b, &[self.keys.len() as u32]);
                                    put32(b, &self.keys);
                                });
                            }
                            sample_places(b, &self.video, base, wide);
                        });
                    });
                });
            });
            let Some(sound) = &self.sound else { return };
            let packets = self.sound_index.sizes.len() as u32;
            let heard = sound.samples.min(self.fps.samples(u64::from(frames)));
            let shown = (u128::from(heard) * u128::from(timescale) / u128::from(SAMPLE_RATE)) as u32;
            push_box(b, b"trak", |b| {
                tkhd(b, 2, shown, 0x100, (0, 0));
                // Start after the encoder's run-in, so sound and picture begin together.
                push_box(b, b"edts", |b| {
                    full_box(b, b"elst", 0, 0, |b| put32(b, &[1, shown, sound.priming, 0x10000]));
                });
                push_box(b, b"mdia", |b| {
                    mdhd(b, SAMPLE_RATE, packets * PACKET);
                    hdlr(b, b"soun", b"SoundHandler\0");
                    push_box(b, b"minf", |b| {
                        full_box(b, b"smhd", 0, 0, |b| b.extend_from_slice(&[0; 4]));
                        dinf(b);
                        push_box(b, b"stbl", |b| {
                            full_box(b, b"stsd", 0, 0, |b| {
                                put32(b, &[1]);
                                mp4a(b, sound, &self.sound_index.sizes);
                            });
                            full_box(b, b"stts", 0, 0, |b| put32(b, &[1, packets, PACKET]));
                            sample_places(b, &self.sound_index, base, wide);
                        });
                    });
                });
            });
        }))
    }
}

fn put32(b: &mut Vec<u8>, values: &[u32]) {
    for v in values {
        b.extend_from_slice(&v.to_be_bytes());
    }
}

fn push_box(b: &mut Vec<u8>, kind: &[u8; 4], body: impl FnOnce(&mut Vec<u8>)) {
    let start = b.len();
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(kind);
    body(b);
    let len = (b.len() - start) as u32;
    b[start..start + 4].copy_from_slice(&len.to_be_bytes());
}

fn make_box(kind: &[u8; 4], body: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut b = Vec::new();
    push_box(&mut b, kind, body);
    b
}

fn full_box(b: &mut Vec<u8>, kind: &[u8; 4], version: u8, flags: u32, body: impl FnOnce(&mut Vec<u8>)) {
    push_box(b, kind, |b| {
        put32(b, &[u32::from(version) << 24 | flags]);
        body(b);
    });
}

/// No rotation or scaling.
fn matrix(b: &mut Vec<u8>) {
    put32(b, &[0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000]);
}

fn tkhd(b: &mut Vec<u8>, id: u32, duration: u32, volume: u16, size: (u32, u32)) {
    // Flags: enabled, in the film, in the preview.
    full_box(b, b"tkhd", 0, 7, |b| {
        put32(b, &[0, 0, id, 0, duration, 0, 0, 0]);
        b.extend_from_slice(&volume.to_be_bytes());
        b.extend_from_slice(&[0; 2]);
        matrix(b);
        put32(b, &[size.0 << 16, size.1 << 16]);
    });
}

fn mdhd(b: &mut Vec<u8>, timescale: u32, duration: u32) {
    full_box(b, b"mdhd", 0, 0, |b| {
        put32(b, &[0, 0, timescale, duration]);
        // Language "und", three letters of five bits.
        b.extend_from_slice(&[0x55, 0xC4, 0, 0]);
    });
}

fn hdlr(b: &mut Vec<u8>, kind: &[u8; 4], name: &[u8]) {
    full_box(b, b"hdlr", 0, 0, |b| {
        put32(b, &[0]);
        b.extend_from_slice(kind);
        put32(b, &[0; 3]);
        b.extend_from_slice(name);
    });
}

/// "The samples are in this same file."
fn dinf(b: &mut Vec<u8>) {
    push_box(b, b"dinf", |b| {
        full_box(b, b"dref", 0, 0, |b| {
            put32(b, &[1]);
            full_box(b, b"url ", 0, 1, |_| {});
        });
    });
}

fn avc1(b: &mut Vec<u8>, (w, h): (u32, u32), sets: &ParameterSets) {
    push_box(b, b"avc1", |b| {
        b.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        b.extend_from_slice(&[0; 16]);
        b.extend_from_slice(&(w as u16).to_be_bytes());
        b.extend_from_slice(&(h as u16).to_be_bytes());
        // 72 dpi, one frame per sample, no encoder name, 24-bit colour.
        put32(b, &[0x48_0000, 0x48_0000, 0]);
        b.extend_from_slice(&[0, 1]);
        b.extend_from_slice(&[0; 32]);
        b.extend_from_slice(&[0, 24, 0xFF, 0xFF]);
        push_box(b, b"avcC", |b| {
            let (sps, pps) = (&sets.sps, &sets.pps);
            // Version, then profile, constraints and level copied from the SPS, then 4-byte
            // NAL lengths and one SPS.
            b.extend_from_slice(&[1, sps[1], sps[2], sps[3], 0xFF, 0xE1]);
            b.extend_from_slice(&(sps.len() as u16).to_be_bytes());
            b.extend_from_slice(sps);
            b.push(1);
            b.extend_from_slice(&(pps.len() as u16).to_be_bytes());
            b.extend_from_slice(pps);
            if sps[1] >= 100 {
                // High profile also states 4:2:0, 8 bits for brightness and colour.
                b.extend_from_slice(&[0xFD, 0xF8, 0xF8, 0]);
            }
        });
        push_box(b, b"colr", |b| {
            // BT.709 primaries, transfer and matrix, limited range.
            b.extend_from_slice(b"nclx\0\x01\0\x01\0\x01\0");
        });
        push_box(b, b"pasp", |b| put32(b, &[1, 1]));
    });
}

fn mp4a(b: &mut Vec<u8>, sound: &AacTrack, sizes: &[u32]) {
    let bits = |bytes: u64, packets: u64| {
        (bytes * 8 * u64::from(SAMPLE_RATE) / (packets.max(1) * u64::from(PACKET))) as u32
    };
    let average = bits(sizes.iter().map(|&n| u64::from(n)).sum(), sizes.len() as u64);
    let largest = sizes.iter().copied().max().unwrap_or(0);
    push_box(b, b"mp4a", |b| {
        b.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        put32(b, &[0, 0]);
        b.extend_from_slice(&[0, 2, 0, 16, 0, 0, 0, 0]);
        put32(b, &[SAMPLE_RATE << 16]);
        full_box(b, b"esds", 0, 0, |b| {
            // Nested descriptors, each a tag and a length; all are far below 128 bytes.
            let config = &sound.config;
            let n = config.len() as u8;
            b.extend_from_slice(&[0x03, 3 + 2 + 13 + 2 + n + 3, 0, 2, 0]);
            // MPEG-4 audio stream, and the largest packet as the decoder's buffer size.
            b.extend_from_slice(&[0x04, 13 + 2 + n, 0x40, 0x15]);
            b.extend_from_slice(&largest.to_be_bytes()[1..]);
            put32(b, &[bits(u64::from(largest), 1), average]);
            b.extend_from_slice(&[0x05, n]);
            b.extend_from_slice(config);
            b.extend_from_slice(&[0x06, 1, 2]);
        });
    });
}

/// The boxes that say how big each sample is and where its chunk starts.
fn sample_places(b: &mut Vec<u8>, index: &Index, base: u64, wide: bool) {
    full_box(b, b"stsc", 0, 0, |b| {
        // Only the chunks whose length differs from the one before are listed.
        let mut runs: Vec<u32> = Vec::new();
        let mut last = 0;
        for (i, &(_, n)) in index.chunks.iter().enumerate() {
            if n != last {
                runs.extend([i as u32 + 1, n, 1]);
                last = n;
            }
        }
        put32(b, &[runs.len() as u32 / 3]);
        put32(b, &runs);
    });
    full_box(b, b"stsz", 0, 0, |b| {
        put32(b, &[0, index.sizes.len() as u32]);
        put32(b, &index.sizes);
    });
    full_box(b, if wide { b"co64" } else { b"stco" }, 0, 0, |b| {
        put32(b, &[index.chunks.len() as u32]);
        for &(offset, _) in &index.chunks {
            if wide {
                b.extend_from_slice(&(base + offset).to_be_bytes());
            } else {
                put32(b, &[(base + offset) as u32]);
            }
        }
    });
}
