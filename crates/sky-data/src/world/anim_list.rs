//! `AnimationList.dat`: every animation pack's clips, with the sounds each clip triggers.
//!
//! [`crate::kid::anim`] reads the same file for clip ranges and particle effects and steps over
//! the sound events; here they are kept.
//!
//! Layout: `u32 version (8), u32 packs`; per pack a length-prefixed name ending in `:` and a clip
//! count; per clip a name, first and last frame (1-based), loop flag, speed, 11 bytes, the numbers
//! of sound and particle events, then the events.

use anyhow::{Result, bail};

/// Bytes of a sound event after its name, and of a particle event after its two names.
const SOUND_TAIL: usize = 37;
const PARTICLE_TAIL: usize = 22;

#[derive(Clone, Debug, PartialEq)]
pub struct AnimPackInfo {
    pub name: String,
    pub clips: Vec<ClipInfo>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClipInfo {
    pub name: String,
    /// First and last frame, 1-based, within the pack's single timeline.
    pub first: u32,
    pub last: u32,
    pub loops: bool,
    pub speed: f32,
    pub sounds: Vec<ClipSound>,
}

impl ClipInfo {
    /// First frame counted from 0, as `kid::anim::embedded_frame_skin` and the packs count.
    pub fn first_key(&self) -> u32 {
        self.first.saturating_sub(1)
    }

    /// The 0-based frame to show after `seconds` at the packs' 30 frames a second. Wraps round.
    pub fn key_at(&self, seconds: f32) -> u32 {
        let speed = if self.speed > 0.05 { self.speed } else { 1.0 };
        let length = self.last.saturating_sub(self.first) + 1;
        self.first_key() + (seconds.max(0.0) * 30.0 * speed) as u32 % length
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipSound {
    /// Frame on the pack's timeline, like [`ClipInfo::first`].
    pub frame: u32,
    /// Last part of the FMOD event path.
    pub event: String,
    /// Full volume up to the first distance, silent past the second, in metres.
    pub min_dist: f32,
    pub max_dist: f32,
    pub heard_by: Audience,
    /// `None` when the clip leaves it to the event.
    pub volume: Option<f32>,
}

/// Clips often name two versions of a sound: a close one for the player doing it and one for
/// everybody else. The meaning of the numbers is inferred from those pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    Everyone,
    /// 1: only the player whose kid plays the clip.
    Player,
    /// 3: only other players.
    Others,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let Some(s) = self.pos.checked_add(n).and_then(|end| self.data.get(self.pos..end)) else {
            bail!("unexpected end of AnimationList at {}", self.pos);
        };
        self.pos += n;
        Ok(s)
    }

    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }

    fn text(&mut self) -> Result<String> {
        let n = self.u32()? as usize;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }

    /// A count of records that take at least `least` bytes each.
    fn count(&mut self, least: usize) -> Result<usize> {
        let n = self.u32()? as usize;
        if n > (self.data.len() - self.pos) / least {
            bail!("count {n} does not fit the file at {}", self.pos);
        }
        Ok(n)
    }
}

pub fn parse(data: &[u8]) -> Result<Vec<AnimPackInfo>> {
    let mut r = Reader { data, pos: 0 };
    let version = r.u32()?;
    if version != 8 {
        bail!("AnimationList version {version} is not known");
    }
    let packs = r.count(8)?;
    let mut out = Vec::with_capacity(packs);
    for _ in 0..packs {
        let mut name = r.text()?;
        name.truncate(name.trim_end_matches(':').len());
        let clips = r.count(39)?;
        let mut pack = AnimPackInfo { name, clips: Vec::with_capacity(clips) };
        for _ in 0..clips {
            pack.clips.push(clip(&mut r)?);
        }
        out.push(pack);
    }
    Ok(out)
}

fn clip(r: &mut Reader) -> Result<ClipInfo> {
    let name = r.text()?;
    let (first, last, loops, speed) = (r.u32()?, r.u32()?, r.u32()? != 0, r.f32()?);
    r.take(11)?;
    let (n_sounds, n_particles) = (r.count(4)?, r.u32()?);
    let mut sounds = Vec::with_capacity(n_sounds.min(256));
    for _ in 0..n_sounds {
        let frame = r.u32()?;
        let event = r.text()?;
        let start = r.pos;
        r.u32()?;
        let (min_dist, max_dist) = (r.f32()?, r.f32()?);
        let heard_by = match r.u32()? {
            1 => Audience::Player,
            3 => Audience::Others,
            _ => Audience::Everyone,
        };
        let volume = r.f32()?;
        r.take(SOUND_TAIL - (r.pos - start))?;
        sounds.push(ClipSound {
            frame,
            event,
            min_dist,
            max_dist,
            heard_by,
            volume: (volume.is_finite() && volume >= 0.0).then_some(volume),
        });
    }
    for _ in 0..n_particles {
        r.take(8)?;
        for _ in 0..2 {
            let n = r.u32()? as usize;
            r.take(n)?;
        }
        r.take(PARTICLE_TAIL)?;
    }
    Ok(ClipInfo { name, first, last, loops, speed, sounds })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn text(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }

    /// One pack with one clip that makes one sound and one particle effect.
    pub fn sample(pack: &str, clip: &str, sound: &str) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&8u32.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        text(&mut b, &format!("{pack}:"));
        b.extend_from_slice(&1u32.to_le_bytes());
        text(&mut b, clip);
        for v in [11u32, 40, 1] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&1.25f32.to_le_bytes());
        b.extend_from_slice(&[0; 11]);
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&15u32.to_le_bytes());
        text(&mut b, sound);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&2f32.to_le_bytes());
        b.extend_from_slice(&9f32.to_le_bytes());
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&(-1f32).to_le_bytes());
        b.extend_from_slice(&[0; SOUND_TAIL - 20]);
        b.extend_from_slice(&[0; 8]);
        text(&mut b, "Sparkle");
        text(&mut b, "M_head");
        b.extend_from_slice(&[0; PARTICLE_TAIL]);
        b
    }

    #[test]
    fn reads_clips_and_sound_events() {
        let packs = parse(&sample("PackA", "waveLoopLv1", "wave_swish")).unwrap();
        assert_eq!(packs[0].name, "PackA");
        let c = &packs[0].clips[0];
        assert_eq!((c.name.as_str(), c.first, c.last, c.loops, c.speed), ("waveLoopLv1", 11, 40, true, 1.25));
        let s = &c.sounds[0];
        assert_eq!((s.frame, s.event.as_str(), s.min_dist, s.max_dist), (15, "wave_swish", 2.0, 9.0));
        assert_eq!((s.heard_by, s.volume), (Audience::Others, None));
    }

    #[test]
    fn damaged_files_are_errors() {
        let good = sample("P", "c", "s");
        for cut in 0..good.len() {
            assert!(parse(&good[..cut]).is_err(), "cut at {cut}");
        }
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] = 0xff;
            let _ = parse(&bad);
        }
    }

    #[test]
    fn keys_count_from_zero_and_wrap() {
        let clip = ClipInfo { first: 11, last: 20, ..Default::default() };
        assert_eq!((clip.first_key(), clip.key_at(0.0), clip.key_at(0.301), clip.key_at(-1.0)), (10, 10, 19, 10));
        assert_eq!(clip.key_at(0.34), 10);
        assert_eq!(ClipInfo::default().key_at(5.0), 0);
    }
}
