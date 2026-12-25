//! One pass over every level's `Objects.level.bin`, collecting what the other modules need.

use super::camera_spots::{self, CameraSpot};
use super::creatures::{self, Sighting};
use super::sound_names::{LevelSound, SoundSource};
use super::tgcl_scan::{Scan, Val};
use crate::game::install::LevelInfo;
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Classes that name a sound: the field it is in and how it plays.
const SOUND_FIELDS: &[(&str, &str, SoundSource)] = &[
    ("SoundEmitter", "soundName", SoundSource::Placed),
    ("BirdFlock", "streamSound", SoundSource::Placed),
    ("PlayMusic", "music", SoundSource::Music),
    ("PlaySound2D", "sound", SoundSource::Triggered),
];

#[derive(Clone, Debug, Default)]
pub struct LevelFacts {
    pub level: String,
    pub cameras: Vec<CameraSpot>,
    pub sounds: Vec<LevelSound>,
    /// `NpcDefs` names placed in the level.
    pub npcs: Vec<String>,
    pub creatures: Vec<Sighting>,
}

pub fn collect(level: &str, data: &[u8]) -> Result<LevelFacts> {
    let wanted = |class: &str| {
        camera_spots::CLASSES.contains(&class)
            || matches!(class, "LevelMesh" | "Npc")
            || SOUND_FIELDS.iter().any(|(c, ..)| *c == class)
    };
    let scan = Scan::new(data, wanted)?;
    let mut sounds: BTreeMap<(&str, SoundSource), LevelSound> = BTreeMap::new();
    let mut npcs = Vec::new();
    for r in &scan.records {
        if let Some((_, field, source)) = SOUND_FIELDS.iter().find(|(c, ..)| *c == r.class) {
            // A few names in the levels end in a stray space or line break.
            let name = scan.get(r, field).and_then(Val::str).unwrap_or("").trim();
            if name.is_empty() {
                continue;
            }
            let used = sounds.entry((name, *source)).or_insert_with(|| LevelSound::new(name, *source, 0));
            used.count += 1;
            if r.class == "PlayMusic" && !used.auto {
                // The first cue with a start of its own decides how loud and how slow it comes in.
                let auto = scan.get(r, "autoStart").and_then(Val::flag).unwrap_or(false);
                let volume = scan.get(r, "volume").and_then(Val::f32).filter(|v| (0.0..=2.0).contains(v));
                let fade = scan.get(r, "fadeTime").and_then(Val::f32).filter(|v| (0.0..=60.0).contains(v));
                if auto || used.count == 1 {
                    used.auto = auto;
                    used.volume = volume.unwrap_or(1.0).min(1.0);
                    used.fade = fade.unwrap_or(1.0);
                }
            }
        } else if r.class == "Npc"
            && let Some(name) = scan.get(r, "defName").and_then(Val::str).filter(|n| !n.is_empty())
        {
            npcs.push(name.to_string());
        }
    }
    npcs.sort();
    npcs.dedup();
    let mut sounds: Vec<LevelSound> = sounds.into_values().collect();
    sounds.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.event.cmp(&b.event)));
    Ok(LevelFacts {
        level: level.to_string(),
        cameras: camera_spots::collect(&scan, level),
        creatures: creatures::collect(&scan, level),
        sounds,
        npcs,
    })
}

/// Reads all levels on up to `threads` threads, in the order given. Levels that cannot be read
/// come back as warnings.
pub fn collect_all(levels: &[LevelInfo], threads: usize) -> (Vec<LevelFacts>, Vec<String>) {
    let size = |l: &LevelInfo| crate::files::metadata(l.objects_path()).map_or(0, |m| m.len());
    // Longest first, so no thread is left with a big level at the end.
    let mut order: Vec<(u64, usize)> = levels.iter().enumerate().map(|(i, l)| (size(l), i)).collect();
    order.sort_by(|a, b| b.cmp(a));
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, Result<LevelFacts>)>> = Mutex::new(Vec::with_capacity(levels.len()));
    std::thread::scope(|s| {
        for _ in 0..threads.clamp(1, levels.len().max(1)) {
            s.spawn(|| {
                let mut buffer = Vec::new();
                while let Some(&(_, i)) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let facts = read_level(&levels[i], &mut buffer);
                    if let Ok(mut done) = done.lock() {
                        done.push((i, facts));
                    }
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(|e| e.into_inner());
    done.sort_by_key(|(i, _)| *i);
    let (mut facts, mut warnings) = (Vec::new(), Vec::new());
    for (_, result) in done {
        match result {
            Ok(f) => facts.push(f),
            Err(e) => warnings.push(format!("{e:#}")),
        }
    }
    (facts, warnings)
}

/// `buffer` is reused between levels: the files add up to 88 MB.
fn read_level(level: &LevelInfo, buffer: &mut Vec<u8>) -> Result<LevelFacts> {
    use std::io::Read;
    let read = |buffer: &mut Vec<u8>| -> std::io::Result<usize> {
        buffer.clear();
        let mut file = crate::files::File::open(level.objects_path())?;
        buffer.reserve(file.metadata()?.len() as usize);
        file.read_to_end(buffer)
    };
    read(buffer).with_context(|| format!("cannot read level {}", level.id))?;
    collect(&level.id, buffer).with_context(|| format!("cannot parse level {}", level.id))
}

#[cfg(test)]
mod tests {
    use super::super::tgcl_scan::tests::Builder;
    use super::*;

    #[test]
    fn counts_sounds_and_lists_npcs() {
        let mut b = Builder::default();
        let emitter = b.class("SoundEmitter", &[("soundName", 1, 0, 0)]);
        let music = b.class("PlayMusic", &[("autoStart", 0, 1, 0), ("volume", 0, 4, 0), ("music", 1, 0, 0)]);
        let npc = b.class("Npc", &[("defName", 1, 0, 0)]);
        for name in ["wind\0", "wind \0", "\0", "sea\0"] {
            b.object(emitter, "", &[name.as_bytes()]);
        }
        b.object(music, "", &[&[1], &0.5f32.to_le_bytes(), b"theme\0"]);
        for name in ["hop\0", "hop\0", "\0"] {
            b.object(npc, "", &[name.as_bytes()]);
        }
        let facts = collect("Hill", &b.build()).unwrap();
        assert_eq!(facts.npcs, ["hop"]);
        assert_eq!((facts.sounds[0].event.as_str(), facts.sounds[0].count), ("wind", 2));
        assert_eq!(facts.sounds.len(), 3);
        let theme = facts.sounds.iter().find(|s| s.event == "theme" && s.source == SoundSource::Music).unwrap();
        assert!(theme.auto && theme.volume == 0.5);
        assert!(!facts.sounds.iter().find(|s| s.event == "wind").unwrap().auto);
        assert!(facts.cameras.is_empty() && facts.creatures.is_empty());
    }

    #[test]
    fn missing_levels_are_warnings() {
        let level =
            LevelInfo { id: "Gone".into(), title: String::new(), realm: "Home", dir: "/nonexistent/Gone".into() };
        let (facts, warnings) = collect_all(&[level], 4);
        assert!(facts.is_empty());
        assert!(warnings[0].contains("Gone"));
        assert_eq!(collect_all(&[], 4).0.len(), 0);
    }
}
