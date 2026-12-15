//! Decoded sounds, kept while there is room.
//!
//! The Audio section and the film timeline ask the same [`Pool`], so a sound that is on screen
//! in one and playing in the other is decoded once.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Context, Result};
use sky_data::game::Progress;

use crate::bank::{AudioIndex, Pcm};
use crate::dsp::FxSettings;
use crate::dsp::analysis::Peaks;
use crate::{files, mix};

/// Where a sound comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// A sound in one of the game's banks, as [`AudioIndex::find`] takes it.
    Game { bank: String, name: String },
    /// A file of the user's own.
    File(PathBuf),
}

/// A sound as somebody wants to hear it.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub source: Source,
    /// Effects over the whole sound; `None` (or nothing switched on) leaves it as it is.
    pub fx: Option<FxSettings>,
    /// Make the effects go round with the loop. Means nothing without effects.
    pub looping: bool,
}

impl Want {
    pub fn plain(source: Source) -> Self {
        Self { source, fx: None, looping: false }
    }

    fn key(&self) -> Key {
        let fx = self.fx.filter(|f| !f.is_clean());
        Key { source: self.source.clone(), fx: fx.map(|f| (format!("{f:?}"), self.looping)) }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    source: Source,
    /// Settings spelled out, since floats have no hash.
    fx: Option<(String, bool)>,
}

/// A decoded sound and its picture.
pub struct Sound {
    pub pcm: Arc<Pcm>,
    pub peaks: Peaks,
    pub loop_points: Option<(u32, u32)>,
}

impl Sound {
    pub fn new(pcm: Arc<Pcm>, loop_points: Option<(u32, u32)>) -> Self {
        Self { peaks: Peaks::new(&pcm), pcm, loop_points }
    }

    fn bytes(&self) -> usize {
        size_of_val(&self.pcm.samples[..])
    }
}

#[derive(Default)]
struct Kept {
    sounds: HashMap<Key, (Arc<Sound>, u64)>,
    bytes: usize,
    /// Counts uses, so the one unused for longest goes first.
    clock: u64,
}

pub struct Pool {
    kept: Mutex<Kept>,
    room: usize,
}

impl Default for Pool {
    /// Room for about eleven minutes of stereo.
    fn default() -> Self {
        Self::new(256 << 20)
    }
}

impl Pool {
    /// Keeps at most `room` bytes of samples, and always the newest sound.
    pub fn new(room: usize) -> Self {
        Self { kept: Mutex::default(), room }
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The sound if it is here already. Quick enough for every frame.
    pub fn ready(&self, want: &Want) -> Option<Arc<Sound>> {
        self.take(&want.key())
    }

    fn take(&self, key: &Key) -> Option<Arc<Sound>> {
        let mut k = self.lock();
        k.clock += 1;
        let now = k.clock;
        let (sound, used) = k.sounds.get_mut(key)?;
        *used = now;
        Some(Arc::clone(sound))
    }

    /// The sound, decoded and processed if need be. Takes from milliseconds to seconds: call it
    /// on a worker. `index` may be `None` as long as only files are wanted.
    pub fn load(&self, want: &Want, index: Option<&AudioIndex>, progress: &Progress) -> Result<Arc<Sound>> {
        let key = want.key();
        if let Some(s) = self.take(&key) {
            return Ok(s);
        }
        progress.check_cancelled()?;
        let sound = match want.fx.filter(|_| key.fx.is_some()) {
            Some(fx) => {
                let plain = self.load(&Want::plain(want.source.clone()), index, progress)?;
                let done = mix::processed(&plain.pcm, plain.loop_points, &fx, want.looping, progress)?;
                Sound::new(done.pcm, done.loop_points)
            }
            None => match &want.source {
                Source::Game { bank, name } => {
                    let index = index.context("the game's sounds are not read yet")?;
                    let i = index.find(bank, name).with_context(|| format!("there is no sound {name} in {bank}"))?;
                    Sound::new(Arc::new(index.decode(i)?), index.sounds[i].info.loop_points)
                }
                Source::File(path) => {
                    let (pcm, loop_points) = files::load(path, progress)?;
                    Sound::new(Arc::new(pcm), loop_points)
                }
            },
        };
        let sound = Arc::new(sound);
        self.keep(key, Arc::clone(&sound));
        Ok(sound)
    }

    fn keep(&self, key: Key, sound: Arc<Sound>) {
        let mut k = self.lock();
        k.clock += 1;
        let now = k.clock;
        k.bytes += sound.bytes();
        if let Some((old, _)) = k.sounds.insert(key, (sound, now)) {
            k.bytes -= old.bytes();
        }
        while k.bytes > self.room && k.sounds.len() > 1 {
            let Some(oldest) = k.sounds.iter().min_by_key(|(_, (_, used))| *used).map(|(key, _)| key.clone()) else { break };
            if let Some((old, _)) = k.sounds.remove(&oldest) {
                k.bytes -= old.bytes();
            }
        }
    }

    /// Drops everything, for when a file on disk has changed.
    pub fn clear(&self) {
        *self.lock() = Kept::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::wav::{self, WavFormat};

    #[test]
    fn keeps_the_latest_and_shares_them() {
        let dir = std::env::temp_dir().join(format!("sky-pool-{}", std::process::id()));
        let file = |n: usize| {
            let path = dir.join(format!("{n}.wav"));
            wav::write(&path, &Pcm::new(8000, 1, vec![0.1 * n as f32; 1000]), WavFormat::Float32, Some((10, 900))).unwrap();
            Want::plain(Source::File(path))
        };
        let wants: Vec<Want> = (1..4).map(file).collect();
        // Room for two sounds of 4,000 bytes.
        let pool = Pool::new(8_000);
        let p = Progress::default();
        let a = pool.load(&wants[0], None, &p).unwrap();
        assert!(Arc::ptr_eq(&a, &pool.load(&wants[0], None, &p).unwrap()));
        assert_eq!(a.loop_points, Some((10, 900)));
        pool.load(&wants[1], None, &p).unwrap();
        assert!(pool.ready(&wants[0]).is_some(), "used again, so the second is now the oldest");
        pool.load(&wants[2], None, &p).unwrap();
        assert!(pool.ready(&wants[1]).is_none() && pool.ready(&wants[0]).is_some() && pool.ready(&wants[2]).is_some());
        // Effects are their own entry, and switched off ones are none.
        let mut fx = FxSettings::default();
        let clean = Want { fx: Some(fx), looping: true, ..wants[2].clone() };
        assert!(pool.ready(&clean).is_some());
        fx.speed = crate::dsp::settings::Speed { on: true, rate: 2.0, reverse: false };
        let fast = pool.load(&Want { fx: Some(fx), ..wants[2].clone() }, None, &p).unwrap();
        assert!((fast.pcm.frames() as i64 - 500).abs() <= 1, "{}", fast.pcm.frames());
        assert!(pool.load(&Want::plain(Source::File(dir.join("none.wav"))), None, &p).is_err());
        assert!(pool.load(&Want::plain(Source::Game { bank: "a".into(), name: "b".into() }), None, &p).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
