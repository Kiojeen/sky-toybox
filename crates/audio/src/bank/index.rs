//! Finding the FMOD banks of an install and indexing every sound in them.
//!
//! Banks live in `data/assets/<pack>/Data/Audio/Fmod/<platform>/`. Files that
//! share a name form one bank ([`BankGroup`]): `X.bank` (metadata), `X.assets.bank`
//! and `X.streams.bank` (sound data). `*.strings.bank` is Sky's event path
//! listing. Sounds get event names by following the event → timeline →
//! instrument → waveform references across all banks.

use anyhow::{Context, Result, bail};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::decode::{self, Pcm};
use super::fev::{self, FevFile, FevObject};
use super::fsb5::{Codec, Subsound};
use super::strings::{self, Guid};
use super::vorbis::VorbisSetups;
use data::game::Progress;

/// Asset packs that carry audio, in the order players meet them, with a display name.
pub const PACKS: &[(&str, &str)] = &[
    ("initial", "Core"),
    ("dawn", "Isle of Dawn"),
    ("prairie", "Daylight Prairie"),
    ("rain", "Hidden Forest"),
    ("sunset", "Valley of Triumph"),
    ("dusk", "Golden Wasteland"),
    ("night", "Vault of Knowledge"),
    ("storm", "Eye of Eden"),
    ("audioExtra", "Seasons & Extras"),
];

/// Display name of an asset pack (`rain` → `Hidden Forest`).
pub fn pack_title(pack: &str) -> &str {
    PACKS.iter().find(|(p, _)| p.eq_ignore_ascii_case(pack)).map(|(_, t)| *t).unwrap_or(pack)
}

fn pack_order(pack: &str) -> usize {
    PACKS.iter().position(|(p, _)| p.eq_ignore_ascii_case(pack)).unwrap_or(PACKS.len())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BankPart {
    Metadata,
    Assets,
    Streams,
    Strings,
}

impl BankPart {
    pub fn from_file_name(name: &str) -> (BankPart, &str) {
        let stem = name.strip_suffix(".bank").unwrap_or(name);
        for (suffix, part) in [(".assets", Self::Assets), (".streams", Self::Streams), (".strings", Self::Strings)] {
            if let Some(base) = stem.strip_suffix(suffix) {
                return (part, base);
            }
        }
        (Self::Metadata, stem)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Metadata => "events",
            Self::Assets => "assets",
            Self::Streams => "streams",
            Self::Strings => "strings",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Category {
    Music,
    Ambience,
    Sfx,
}

impl Category {
    pub const ALL: [Category; 3] = [Self::Music, Self::Ambience, Self::Sfx];

    pub fn label(self) -> &'static str {
        match self {
            Self::Music => "Music",
            Self::Ambience => "Ambience",
            Self::Sfx => "SFX",
        }
    }

    /// Guess from a bank name alone (`Music_Rain` → music).
    pub fn from_bank_name(name: &str) -> Self {
        let l = name.to_ascii_lowercase();
        if l.starts_with("music") || l.contains("_music") || l.contains("skymusic") {
            Self::Music
        } else if has_amb_word(&l) {
            Self::Ambience
        } else {
            Self::Sfx
        }
    }
}

/// "amb" as a word start: `Amb_Wind`, `rain_ambience`, `AmbientLoop` (not `chamber`).
fn has_amb_word(lower: &str) -> bool {
    lower.match_indices("amb").any(|(i, _)| i == 0 || !lower.as_bytes()[i - 1].is_ascii_alphabetic())
}

#[derive(Clone, Debug, PartialEq)]
pub struct BankFile {
    pub part: BankPart,
    pub path: PathBuf,
    pub size: u64,
}

/// The parts of one bank (`Music_Rain.bank`, `.assets.bank`, `.streams.bank`).
#[derive(Clone, Debug, PartialEq)]
pub struct BankGroup {
    /// `Music_Rain`.
    pub name: String,
    /// Asset pack folder: `rain`, `initial`, `audioExtra`, ...
    pub pack: String,
    pub files: Vec<BankFile>,
}

impl BankGroup {
    pub fn realm(&self) -> &str {
        pack_title(&self.pack)
    }

    pub fn category(&self) -> Category {
        Category::from_bank_name(&self.name)
    }

}

/// Every bank under an install's `data/assets` folder, grouped by name, in pack order.
pub fn discover_banks(assets: &Path) -> Vec<BankGroup> {
    let mut groups: Vec<BankGroup> = Vec::new();
    let Ok(packs) = data::files::read_dir(assets) else {
        return groups;
    };
    let mut packs: Vec<PathBuf> = packs.flatten().map(|e| e.path()).filter(|p| data::files::is_dir(&p)).collect();
    packs.sort();
    for pack_dir in packs {
        let pack = pack_dir.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        let fmod = pack_dir.join("Data/Audio/Fmod");
        let mut dirs = vec![fmod.clone()];
        if let Ok(rd) = data::files::read_dir(&fmod) {
            let mut subs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| data::files::is_dir(&p)).collect();
            subs.sort();
            dirs.extend(subs);
        }
        for dir in dirs {
            let Ok(rd) = data::files::read_dir(&dir) else { continue };
            let mut files: Vec<(String, PathBuf, u64)> = rd
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_str()?.to_string();
                    let meta = e.metadata().ok()?;
                    (meta.is_file() && name.to_ascii_lowercase().ends_with(".bank")).then(|| (name, e.path(), meta.len()))
                })
                .collect();
            files.sort();
            for (name, path, size) in files {
                let (part, base) = BankPart::from_file_name(&name);
                let file = BankFile { part, path, size };
                match groups.iter_mut().find(|g| g.pack == pack && g.name == base && g.files[0].path.parent() == Some(&dir)) {
                    Some(g) => g.files.push(file),
                    None => groups.push(BankGroup { name: base.to_string(), pack: pack.clone(), files: vec![file] }),
                }
            }
        }
    }
    for g in &mut groups {
        g.files.sort_by_key(|f| f.part);
    }
    groups.sort_by(|a, b| {
        pack_order(&a.pack).cmp(&pack_order(&b.pack)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    groups
}

/// One playable sound (an FSB5 subsound) and where it lives.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundEntry {
    /// Index into [`AudioIndex::groups`].
    pub group: usize,
    /// Index into that group's `files`.
    pub file: usize,
    pub codec: Codec,
    pub info: Subsound,
    /// Absolute offset of the sound's data in the file (`info.data_size` bytes).
    pub data_offset: u64,
    /// Indices into [`AudioIndex::events`] of the events that play this sound.
    pub events: Vec<u32>,
    pub category: Category,
    /// Why the sound can't be decoded, if it can't.
    pub unsupported: Option<String>,
}

impl SoundEntry {
    pub fn playable(&self) -> bool {
        self.unsupported.is_none()
    }
}

#[derive(Default)]
pub struct AudioIndex {
    pub assets: PathBuf,
    pub groups: Vec<BankGroup>,
    pub sounds: Vec<SoundEntry>,
    /// Event paths (`event:/music/...`), or GUIDs for events the listing doesn't name.
    pub events: Vec<String>,
    /// The GUID of each of [`AudioIndex::events`].
    pub event_ids: Vec<Guid>,
    /// The sound each waveform of the banks plays.
    pub waveforms: HashMap<Guid, usize>,
    pub vorbis: VorbisSetups,
    /// Files or chunks that could not be read.
    pub warnings: Vec<String>,
}

impl AudioIndex {
    /// Indexes every bank under `assets` (an install's `data/assets` folder).
    pub fn build(assets: &Path, progress: &Progress) -> Result<Self> {
        let groups = discover_banks(assets);
        if groups.is_empty() {
            bail!("no FMOD banks found under {}", assets.display());
        }
        let mut index = AudioIndex { assets: assets.to_path_buf(), vorbis: VorbisSetups::find_for_install(assets), ..Default::default() };
        let total_files: usize = groups.iter().map(|g| g.files.len()).sum();
        progress.set_stage("Reading sound banks", total_files);

        let mut names: HashMap<Guid, String> = HashMap::new();
        let mut objects: HashMap<Guid, FevObject> = HashMap::new();
        let mut waveforms: HashMap<Guid, usize> = HashMap::new();
        // Reading is most of the work and each file stands alone; they are put together in order.
        let files: Vec<&BankFile> = groups.iter().flat_map(|g| &g.files).filter(|f| f.part != BankPart::Strings).collect();
        let mut read = data::par::map(&files, |f| {
            progress.step();
            if progress.is_cancelled() { None } else { Some(FevFile::open(&f.path)) }
        })
        .into_iter();
        for (gi, group) in groups.iter().enumerate() {
            for (fi, file) in group.files.iter().enumerate() {
                progress.check_cancelled()?;
                if file.part == BankPart::Strings {
                    match data::files::read(&file.path) {
                        Ok(b) if !b.starts_with(b"RIFF") => names.extend(strings::parse_listing(&b)),
                        Ok(_) => {}
                        Err(e) => index.warnings.push(format!("{}: {e}", file.path.display())),
                    }
                    continue;
                }
                let fev = match read.next().flatten() {
                    Some(Ok(f)) => f,
                    None => bail!("cancelled"),
                    Some(Err(e)) => {
                        index.warnings.push(format!("{}: {e:#}", file.path.display()));
                        continue;
                    }
                };
                for w in &fev.warnings {
                    index.warnings.push(format!("{}: {w}", file.path.display()));
                }
                let mut fsb_first = Vec::new();
                for f in &fev.fsbs {
                    fsb_first.push(index.sounds.len());
                    for sub in &f.fsb.subsounds {
                        let (data_offset, _) = f.data_range(sub);
                        index.sounds.push(SoundEntry {
                            group: gi,
                            file: fi,
                            codec: f.fsb.codec,
                            unsupported: decode::support(f.fsb.codec, sub, Some(&index.vorbis)).err(),
                            info: sub.clone(),
                            data_offset,
                            events: Vec::new(),
                            category: group.category(),
                        });
                    }
                }
                for w in &fev.waveforms {
                    let Some(&start) = fsb_first.get(w.fsb as usize) else { continue };
                    let end = fsb_first.get(w.fsb as usize + 1).copied().unwrap_or(index.sounds.len());
                    let i = start.saturating_add(w.subsound as usize);
                    if i < end {
                        waveforms.insert(w.guid, i);
                    }
                }
                for o in fev.objects {
                    objects.insert(o.guid, o);
                }
            }
        }
        index.groups = groups;
        progress.set_stage("Naming sounds", 1);
        index.link_events(&objects, &waveforms, &names);
        index.waveforms = waveforms;
        index.classify();
        progress.step();
        Ok(index)
    }

    /// Follows every event's references to the waveforms it can play.
    fn link_events(&mut self, objects: &HashMap<Guid, FevObject>, waveforms: &HashMap<Guid, usize>, names: &HashMap<Guid, String>) {
        // GUIDs that can be referenced, with a 24-bit prefix filter so the byte
        // scan below rarely touches the hash map.
        let mut filter = vec![0u64; 1 << 18];
        let key = |b: &[u8]| (usize::from(b[0]) << 16) | (usize::from(b[1]) << 8) | usize::from(b[2]);
        for g in objects.keys().chain(waveforms.keys()) {
            let k = key(&g.0);
            filter[k >> 6] |= 1 << (k & 63);
        }
        let refs = |body: &[u8]| -> Vec<Guid> {
            let mut out = Vec::new();
            for i in 0..body.len().saturating_sub(15) {
                let k = key(&body[i..]);
                if filter[k >> 6] & (1 << (k & 63)) == 0 {
                    continue;
                }
                if let Some(g) = Guid::from_slice(&body[i..])
                    && (objects.contains_key(&g) || waveforms.contains_key(&g))
                    && !out.contains(&g)
                {
                    out.push(g);
                }
            }
            out
        };
        let all: Vec<(&Guid, &FevObject)> = objects.iter().collect();
        let edges: HashMap<Guid, Vec<Guid>> = all.iter().map(|(g, _)| **g).zip(data::par::map(&all, |(_, o)| refs(&o.body))).collect();
        let mut events: Vec<(&Guid, &FevObject)> = objects.iter().filter(|(_, o)| &o.kind == b"EVNT").collect();
        events.sort_by_key(|(g, _)| names.get(g).cloned().unwrap_or_else(|| g.to_string()));
        for (guid, _) in events {
            let mut seen: HashSet<Guid> = HashSet::from([*guid]);
            let mut stack = vec![*guid];
            let mut sounds = Vec::new();
            while let Some(g) = stack.pop() {
                for r in edges.get(&g).map(Vec::as_slice).unwrap_or(&[]) {
                    if let Some(&s) = waveforms.get(r) {
                        sounds.push(s);
                    } else if seen.len() < 4096 && seen.insert(*r) {
                        stack.push(*r);
                    }
                }
            }
            if sounds.is_empty() {
                continue;
            }
            let id = self.events.len() as u32;
            self.events.push(names.get(guid).cloned().unwrap_or_else(|| guid.to_string()));
            self.event_ids.push(*guid);
            sounds.sort_unstable();
            sounds.dedup();
            for s in sounds {
                self.sounds[s].events.push(id);
            }
        }
    }

    fn classify(&mut self) {
        for s in &mut self.sounds {
            let evs: Vec<String> = s.events.iter().filter_map(|&e| self.events.get(e as usize)).map(|e| e.to_ascii_lowercase()).collect();
            let name = s.info.name.to_ascii_lowercase();
            s.category = if evs.iter().any(|e| e.starts_with("event:/music")) {
                Category::Music
            } else if evs.iter().any(|e| e.contains("/environment/") || e.contains("/ambience")) || has_amb_word(&name) {
                Category::Ambience
            } else if !evs.is_empty() {
                Category::Sfx
            } else {
                s.category
            };
        }
    }

    pub fn group_of(&self, sound: usize) -> Option<&BankGroup> {
        self.groups.get(self.sounds.get(sound)?.group)
    }

    pub fn file_of(&self, sound: usize) -> Option<&BankFile> {
        let s = self.sounds.get(sound)?;
        self.groups.get(s.group)?.files.get(s.file)
    }

    /// Event paths that play a sound.
    pub fn event_names(&self, sound: usize) -> Vec<&str> {
        self.sounds
            .get(sound)
            .map(|s| s.events.iter().filter_map(|&e| self.events.get(e as usize)).map(String::as_str).collect())
            .unwrap_or_default()
    }

    /// The sounds that an event plays, by the last part of its path (`stepNew`; case does not
    /// matter). One event usually holds several recordings and the game picks among them.
    pub fn sounds_of_event(&self, name: &str) -> Vec<usize> {
        let ids: std::collections::HashSet<u32> = self
            .events
            .iter()
            .enumerate()
            .filter(|(_, e)| e.rsplit('/').next().is_some_and(|last| last.eq_ignore_ascii_case(name)))
            .map(|(i, _)| i as u32)
            .collect();
        if ids.is_empty() {
            return Vec::new();
        }
        (0..self.sounds.len()).filter(|&i| self.sounds[i].events.iter().any(|e| ids.contains(e))).collect()
    }

    /// The sounds that play for an event, given by its path (`event:/music/...`, case does not
    /// matter), longest first. Music events hold one long track, sometimes with a second take of
    /// it; sounds that cannot be decoded are left out.
    pub fn sounds_of(&self, event: &str) -> Vec<usize> {
        let Some(e) = self.events.iter().position(|p| p.eq_ignore_ascii_case(event)) else { return Vec::new() };
        let mut found: Vec<usize> = (0..self.sounds.len()).filter(|&i| self.sounds[i].playable() && self.sounds[i].events.contains(&(e as u32))).collect();
        found.sort_by(|&a, &b| self.sounds[b].info.duration_secs().total_cmp(&self.sounds[a].info.duration_secs()).then(a.cmp(&b)));
        found
    }

    /// The sound's encoded bytes.
    pub fn read_data(&self, sound: usize) -> Result<Vec<u8>> {
        let s = self.sounds.get(sound).context("no such sound")?;
        let file = self.file_of(sound).context("no such bank file")?;
        fev::read_range(&file.path, s.data_offset, s.info.data_size)
    }

    /// Decodes a sound to PCM.
    pub fn decode(&self, sound: usize) -> Result<Pcm> {
        let s = self.sounds.get(sound).context("no such sound")?;
        if let Some(why) = &s.unsupported {
            bail!("{}: {why}", s.info.name);
        }
        let data = self.read_data(sound)?;
        decode::decode(s.codec, &s.info, &data, Some(&self.vorbis)).with_context(|| format!("decoding {}", s.info.name))
    }

    /// Finds a sound by bank (group name, case-insensitive) and sound (name, or
    /// `#n` for the n-th sound of the bank).
    pub fn find(&self, bank: &str, sound: &str) -> Option<usize> {
        let in_bank: Vec<usize> = (0..self.sounds.len())
            .filter(|&i| self.group_of(i).is_some_and(|g| g.name.eq_ignore_ascii_case(bank)))
            .collect();
        if let Some(n) = sound.strip_prefix('#').and_then(|n| n.parse::<usize>().ok()) {
            return in_bank.get(n).copied();
        }
        in_bank
            .iter()
            .copied()
            .find(|&i| self.sounds[i].info.name == sound)
            .or_else(|| in_bank.iter().copied().find(|&i| self.sounds[i].info.name.eq_ignore_ascii_case(sound)))
            .or_else(|| {
                let l = sound.to_lowercase();
                in_bank.iter().copied().find(|&i| self.sounds[i].info.name.to_lowercase().contains(&l))
            })
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::fev::tests::bank;
    use crate::bank::fsb5::build_test_fsb;

    #[test]
    fn bank_names_and_categories() {
        assert_eq!(BankPart::from_file_name("Music_Rain.streams.bank"), (BankPart::Streams, "Music_Rain"));
        assert_eq!(BankPart::from_file_name("Music_Rain.bank"), (BankPart::Metadata, "Music_Rain"));
        assert_eq!(BankPart::from_file_name("Master.strings.bank").0, BankPart::Strings);
        assert_eq!(Category::from_bank_name("Music_Rain"), Category::Music);
        assert_eq!(Category::from_bank_name("SFX_Amb_Wind"), Category::Ambience);
        assert_eq!(Category::from_bank_name("SFX_Chamber"), Category::Sfx);
        assert_eq!(pack_title("rain"), "Hidden Forest");
        assert_eq!(pack_title("mystery"), "mystery");
    }

    #[test]
    fn indexes_a_synthetic_install_and_names_sounds_from_events() {
        let dir = std::env::temp_dir().join(format!("toybox_audio_index_{}", std::process::id()));
        let fmod = dir.join("rain/Data/Audio/Fmod/desktop");
        std::fs::create_dir_all(&fmod).unwrap();
        // Two FADPCM sounds of silence-ish data; waveform GUID 7s plays subsound 1.
        let frame = crate::bank::fadpcm::tests::frame(0, 6, (0, 0), &[3; 256]);
        let fsb = build_test_fsb(16, &[("quiet", 32000, 1, 256, None, frame.to_vec()), ("loud", 32000, 1, 256, Some((0, 200)), frame.to_vec())]);
        let wav = Guid([7; 16]);
        let event = Guid::parse("8361f495-f918-4793-bb36-efaf14b5d999").unwrap();
        let timeline = Guid([5; 16]);
        std::fs::write(fmod.join("Music_Test.streams.bank"), bank(&fsb, wav, None)).unwrap();
        // Metadata bank: event → timeline (in its body) → waveform GUID.
        let mut ev_body = vec![0u8; 16];
        ev_body.extend_from_slice(&timeline.0);
        let meta = crate::bank::riff::tests::list(
            b"RIFF",
            b"FEV ",
            &[crate::bank::riff::tests::list(
                b"LIST",
                b"PROJ",
                &[
                    crate::bank::riff::tests::list(b"LIST", b"EVNT", &[crate::bank::riff::tests::chunk(b"EVTB", &[event.0.to_vec(), ev_body].concat())]),
                    crate::bank::riff::tests::list(b"LIST", b"TMLN", &[crate::bank::riff::tests::chunk(b"TLNB", &[timeline.0.to_vec(), vec![1, 2], wav.0.to_vec()].concat())]),
                ],
            )],
        );
        std::fs::write(fmod.join("Music_Test.bank"), meta).unwrap();
        std::fs::write(fmod.join("Master.strings.bank"), "x\r\r\nevent:/music/test/rainy, 8361f495-f918-4793-bb36-efaf14b5d999\r\r\n").unwrap();
        std::fs::write(fmod.join("Broken.bank"), b"RIFF\x10\0\0\0FEV junkjunk").unwrap();

        let index = AudioIndex::build(&dir, &Progress::default()).unwrap();
        assert_eq!(index.groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Broken", "Master", "Music_Test"]);
        assert_eq!(index.sounds.len(), 2);
        let loud = index.find("music_test", "loud").unwrap();
        assert_eq!(index.event_names(loud), vec!["event:/music/test/rainy"]);
        assert!(index.event_names(index.find("Music_Test", "#0").unwrap()).is_empty());
        assert_eq!(index.sounds[loud].category, Category::Music);
        assert_eq!(index.sounds[loud].info.loop_points, Some((0, 200)));
        let pcm = index.decode(loud).unwrap();
        assert_eq!((pcm.sample_rate, pcm.channels, pcm.frames()), (32000, 1, 256));
        assert!((pcm.samples[0] - 3.0 * 64.0 / 32768.0).abs() < 1e-6);
        assert!(index.find("nope", "x").is_none());
        assert_eq!(index.sounds_of("Event:/music/test/RAINY"), [loud]);
        assert!(index.sounds_of("event:/music/test/missing").is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
