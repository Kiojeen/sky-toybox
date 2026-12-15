//! The user's own sound files: WAV, Ogg Vorbis and MP3.

use std::io::Cursor;
use std::path::Path;

use anyhow::{Context, Result, bail};
use sky_data::game::Progress;

use crate::bank::decode::MAX_FRAMES;
use crate::bank::{Pcm, wav};
use crate::mix::MAX_RATE;

/// File name endings that can be opened, for file dialogs and drops.
pub const EXTENSIONS: [&str; 4] = ["wav", "ogg", "oga", "mp3"];
/// Largest file read (50 minutes of 32-bit stereo at 48 kHz, and some room).
const MAX_BYTES: u64 = 1_300_000_000;

/// Whether the file's name says it is one of [`EXTENSIONS`].
pub fn is_sound(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Reads a sound file. The kind is told from the contents, not the name. Also returns the first
/// loop of a WAV file that has one.
pub fn load(path: &Path, progress: &Progress) -> Result<(Pcm, Option<(u32, u32)>)> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let size = std::fs::metadata(path).with_context(|| format!("{name} cannot be opened"))?.len();
    if size > MAX_BYTES {
        bail!("{name} is too large");
    }
    let bytes = std::fs::read(path).with_context(|| format!("{name} cannot be read"))?;
    decode(&bytes, progress).with_context(|| format!("{name} cannot be used"))
}

/// [`load`] for bytes in memory.
pub fn decode(d: &[u8], progress: &Progress) -> Result<(Pcm, Option<(u32, u32)>)> {
    let (mut pcm, loop_points) = match d {
        [b'R', b'I', b'F', b'F', ..] => wav::from_bytes(d)?,
        [b'O', b'g', b'g', b'S', ..] => (ogg(d, progress)?, None),
        [b'f', b'L', b'a', b'C', ..] => bail!("FLAC files are not supported; save it as WAV, Ogg Vorbis or MP3"),
        _ if d.get(4..8) == Some(b"ftyp") => bail!("M4A files are not supported; save it as WAV, Ogg Vorbis or MP3"),
        _ if nanomp3::detect(d) => (mp3(d, progress)?, None),
        _ => bail!("not a WAV, Ogg Vorbis or MP3 file"),
    };
    if !(1..=MAX_RATE).contains(&pcm.sample_rate) {
        bail!("its sample rate of {} Hz makes no sense", pcm.sample_rate);
    }
    if pcm.frames() == 0 {
        bail!("there is no sound in it");
    }
    if pcm.frames() > MAX_FRAMES as usize {
        bail!("it is longer than {} minutes", MAX_FRAMES / 48_000 / 60);
    }
    for s in &mut pcm.samples {
        // Float files can hold anything; a damaged number would spoil every echo after it.
        *s = if s.is_finite() { s.clamp(-16.0, 16.0) } else { 0.0 };
    }
    let frames = pcm.frames() as u32;
    Ok((pcm, loop_points.map(|(a, b)| (a, b.min(frames))).filter(|(a, b)| a < b)))
}

fn ogg(d: &[u8], progress: &Progress) -> Result<Pcm> {
    use lewton::inside_ogg::OggStreamReader;
    if d.windows(8).take(512).any(|w| w == b"OpusHead") {
        bail!("Ogg Opus files are not supported; save it as WAV, Ogg Vorbis or MP3");
    }
    let mut r = OggStreamReader::new(Cursor::new(d)).context("not Ogg Vorbis")?;
    let (rate, ch) = (r.ident_hdr.audio_sample_rate, usize::from(r.ident_hdr.audio_channels.max(1)));
    // Vorbis puts the centre second and the sub last; everything else here follows WAV.
    let order: &[usize] = match ch {
        3 => &[0, 2, 1],
        5 => &[0, 2, 1, 3, 4],
        6 => &[0, 2, 1, 5, 3, 4],
        7 => &[0, 2, 1, 6, 5, 3, 4],
        8 => &[0, 2, 1, 7, 5, 6, 3, 4],
        _ => &[],
    };
    let mut samples: Vec<f32> = Vec::new();
    while let Some(packet) = r.read_dec_packet_generic::<Vec<Vec<f32>>>().context("damaged Ogg Vorbis data")? {
        progress.check_cancelled()?;
        let frames = packet.iter().map(Vec::len).min().unwrap_or(0);
        if packet.len() != ch || samples.len() / ch + frames > MAX_FRAMES as usize {
            bail!("the file is too long or changes its layout");
        }
        for i in 0..frames {
            samples.extend((0..ch).map(|c| packet[order.get(c).copied().unwrap_or(c)][i]));
        }
    }
    // The last packet is padded; the stream says where the sound ends.
    if let Some(end) = r.get_last_absgp() {
        samples.truncate((end as usize).saturating_mul(ch));
    }
    Ok(Pcm::new(rate, ch as u16, samples))
}

fn mp3(d: &[u8], progress: &Progress) -> Result<Pcm> {
    let mut r = nanomp3::SliceReader::<f32>::new(d);
    let (rate, ch) = (r.sample_rate(), r.channels().map_or(1, |c| c as u16));
    let most = MAX_FRAMES as usize * usize::from(ch);
    let mut samples: Vec<f32> = Vec::new();
    while let Some(frame) = r.read_frame().context("damaged MP3 data")? {
        progress.check_cancelled()?;
        if samples.len() + frame.len() > most {
            bail!("it is longer than {} minutes", MAX_FRAMES / 48_000 / 60);
        }
        samples.extend_from_slice(frame);
    }
    Ok(Pcm::new(rate, ch, samples))
}
