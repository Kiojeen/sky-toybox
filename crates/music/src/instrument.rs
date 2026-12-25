//! The instruments of an install.
//!
//! An outfit piece is an instrument when its entry says that using it makes the social event
//! `SocialInstrument`. The entry names a family and a number in it, such as `melody` 1; the
//! program knows which sound that is. Everything else, from the recordings to how hard they are
//! bent, is read from the sound bank. See `docs/instruments.md`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use audio::bank::patch::{self, Envelope, Patch};
use audio::bank::AudioIndex;
use data::game::Progress;
use data::world::World;

use crate::pad::{KEYS, Pad, SCALE, TONICS};
use crate::voice::Sample;

/// Where the bank keeps the instruments' events.
const FOLDER: &str = "event:/sound/UI/Persistent/";
/// The instruments' levels leave the game room for music and weather. Here they are alone.
const MAKE_UP: f32 = 2.0;

/// Bytes of samples up to which an instrument gets all its recordings.
const ROOM: u64 = 32 << 20;

/// How a key and the musical key become the bank's `menuPitch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tuning {
    /// The scale's semitone, raised by the musical key.
    Scale,
    /// The same, an octave higher in C, D flat and D, where the voice would get too deep.
    Voice,
    /// One sound a key, whatever the musical key.
    Fixed,
    /// One sound a key, recorded in three musical keys and bent to those between.
    Sets,
}

impl Tuning {
    pub fn pitch(self, key: usize, tonic: usize) -> f32 {
        let tonic = tonic % TONICS.len();
        let scale = || f32::from(SCALE[key.min(SCALE.len() - 1)]) + tonic as f32;
        match self {
            Self::Scale => scale(),
            Self::Voice => scale() + if tonic < 3 { 12.0 } else { 0.0 },
            Self::Fixed => key as f32,
            Self::Sets => key as f32 + [0.0, 0.0, 10.0, 10.0, 10.0, 10.0, 10.0, 20.0, 20.0, 20.0, 20.0, 20.0][tonic],
        }
    }
}

/// What the program knows about a sound.
struct Known {
    /// The event's name without `Local`.
    id: &'static str,
    /// The family and number that outfits call it by.
    family: &'static str,
    number: u32,
    tuning: Tuning,
    /// MIDI note of the lowest key in C, measured from the recordings.
    low: i32,
    /// The closest sound of a General MIDI synthesiser, from 0.
    program: u8,
}

const fn known(family: &'static str, number: u32, id: &'static str, tuning: Tuning, low: i32, program: u8) -> Known {
    Known { id, family, number, tuning, low, program }
}

/// The program's table from family and number to a sound. `low` of the drums is only for MIDI
/// files: they have no scale.
const TABLE: [Known; 39] = [
    known("melody", 0, "Harp", Tuning::Scale, 48, 46),
    known("melody", 1, "Piano", Tuning::Scale, 60, 0),
    known("melody", 2, "APPiano", Tuning::Scale, 72, 10),
    known("melody", 3, "Guitar", Tuning::Scale, 48, 24),
    known("melody", 4, "Ukulele", Tuning::Scale, 48, 24),
    known("melody", 5, "Glock", Tuning::Scale, 72, 13),
    known("melody", 6, "LightGuitar", Tuning::Scale, 48, 27),
    known("melody", 7, "Pipa", Tuning::Scale, 48, 106),
    known("melody", 8, "Kalimba", Tuning::Scale, 60, 108),
    known("melody", 9, "MicAurora", Tuning::Voice, 48, 53),
    known("melody", 10, "ArpeggiatorBell", Tuning::Scale, 60, 14),
    known("melody", 11, "Violin", Tuning::Scale, 60, 40),
    known("melody", 12, "4thAnnivLead", Tuning::Scale, 72, 80),
    known("melody", 13, "GoldPiano", Tuning::Scale, 60, 0),
    known("melody", 14, "Pipa", Tuning::Scale, 48, 106),
    known("bass", 0, "Contrabass", Tuning::Scale, 24, 32),
    known("bass", 1, "4thAnnivBass", Tuning::Scale, 36, 38),
    known("bass", 2, "Cello", Tuning::Scale, 36, 42),
    known("wind", 0, "Horn", Tuning::Scale, 36, 60),
    known("wind", 1, "Flute", Tuning::Scale, 60, 73),
    known("wind", 2, "Quena", Tuning::Scale, 60, 75),
    known("wind", 3, "Bugle", Tuning::Scale, 60, 56),
    known("wind", 4, "Ocarina", Tuning::Scale, 60, 79),
    known("wind", 5, "GoldBugle", Tuning::Scale, 60, 56),
    known("wind", 6, "AP18Ocarina", Tuning::Scale, 60, 79),
    known("wind", 7, "Saxophone", Tuning::Scale, 48, 65),
    known("wind", 8, "4thAnnivArp", Tuning::Scale, 72, 81),
    known("wind", 9, "Harmonica", Tuning::Scale, 60, 22),
    known("wind", 10, "AP29Piccolo", Tuning::Scale, 60, 72),
    known("drums", 0, "Percussion", Tuning::Fixed, 60, 116),
    known("drums", 4, "Dundun", Tuning::Fixed, 60, 117),
    known("drums", 6, "GoldDundun", Tuning::Fixed, 60, 117),
    known("drums", 7, "TR909", Tuning::Fixed, 60, 118),
    known("drums", 1, "APBell1", Tuning::Sets, 60, 112),
    known("drums", 2, "APBell2", Tuning::Sets, 60, 112),
    known("drums", 3, "Handpan", Tuning::Sets, 60, 114),
    known("drums", 5, "GoldHandpan", Tuning::Sets, 60, 114),
    known("drums4", 0, "FortuneDrum", Tuning::Fixed, 60, 116),
    known("drums4", 1, "Cymbals", Tuning::Fixed, 60, 49),
];

/// The instrument that an event of the bank belongs to, with or without `event:/` before its name.
pub fn of_event(event: &str) -> Option<&'static str> {
    let folder = FOLDER.trim_start_matches("event:/");
    let name = event.trim_start_matches("event:/").strip_prefix(folder)?;
    let name = ["Local", "Remote"].iter().find_map(|s| name.strip_suffix(s)).unwrap_or(name);
    TABLE.iter().find(|k| k.id == name).map(|k| k.id)
}

/// MIDI notes of the keys of the bells and handpans in C, measured.
const BELLS: [i32; 8] = [72, 74, 79, 81, 84, 86, 91, 93];
const HANDPANS: [i32; 8] = [50, 57, 60, 62, 65, 67, 69, 72];

/// How an instrument is written in a MIDI file. Needs no install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// MIDI note of the lowest key in C.
    Scale(i32),
    /// Notes of the eight keys in C.
    Notes(&'static [i32; 8]),
    /// No pitch, with this many keys.
    Drums(usize),
}

/// How a sound is written, and its General MIDI program. A sound that is not known counts as a
/// piano.
pub fn written(id: &str) -> (Written, u8) {
    let Some(k) = TABLE.iter().find(|k| k.id == id) else { return (Written::Scale(60), 0) };
    let how = match (k.tuning, k.family) {
        (Tuning::Sets, _) if k.id.contains("Bell") => Written::Notes(&BELLS),
        (Tuning::Sets, _) => Written::Notes(&HANDPANS),
        (Tuning::Fixed, "drums4") => Written::Drums(Pad::Four.keys()),
        (Tuning::Fixed, _) => Written::Drums(Pad::Eight.keys()),
        _ => Written::Scale(k.low),
    };
    (how, k.program)
}

/// How a sound of the program's table is tuned.
pub fn tuning(id: &str) -> Option<Tuning> {
    TABLE.iter().find(|k| k.id == id).map(|k| k.tuning)
}

/// Whether holding a key holds the note, for those who have no install to ask: what blows, bows
/// or sings does.
pub fn holds(id: &str) -> bool {
    TABLE.iter().any(|k| k.id == id && (matches!(k.family, "wind" | "bass") || matches!(k.id, "Violin" | "MicAurora")))
}

/// The sound among `ids` that is closest to a General MIDI program.
pub fn closest<'a>(program: u8, ids: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    // Families of eight programs; strings and solo strings belong together, as do brass and reeds.
    let far = |p: u8| if p == program { 0 } else if p / 8 == program / 8 { 8 + i32::from(p.abs_diff(program)) } else { 100 + i32::from((p / 8).abs_diff(program / 8)) * 8 };
    let melodic = |id: &str| matches!(written(id).0, Written::Scale(_));
    ids.filter(|id| melodic(id)).min_by_key(|id| far(written(id).1))
}

/// An outfit piece that plays an instrument. Several can share one sound.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// Its name in the outfit list, such as `CharSkyKid_Prop_AP04Guitar`.
    pub outfit: String,
    /// For the reader.
    pub name: String,
    pub icon: String,
    /// The season or event it came with, for the reader; empty for those of the realms.
    pub season: String,
    sustain: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instrument {
    /// The sound's name in the bank without `Local`, such as `Piano`. Sheets keep this.
    pub id: String,
    pub name: String,
    /// The name with what tells it from others of the same name, such as `Guitar (Performance)`.
    pub title: String,
    /// Empty for a sound that is in the bank although nothing in the game plays it.
    pub looks: Vec<Look>,
    pub pad: Pad,
    pub tuning: Tuning,
    /// Holding a key holds the note, and letting go ends it. The others ring out by themselves.
    pub sustain: bool,
    /// MIDI note of the lowest key in C.
    pub low: i32,
    /// General MIDI program, from 0.
    pub program: u8,
    pub event: String,
}

impl Instrument {
    /// The pitch of a key as a MIDI note, for instruments that have pitches.
    pub fn note(&self, key: usize, tonic: usize) -> Option<i32> {
        match self.tuning {
            Tuning::Scale | Tuning::Voice => Some(self.low + self.tuning.pitch(key, tonic) as i32),
            Tuning::Fixed | Tuning::Sets => None,
        }
    }
}

/// The instruments of one install and what their events say.
pub struct Instruments {
    pub list: Vec<Instrument>,
    patches: HashMap<String, Patch>,
    index: Arc<AudioIndex>,
}

impl Instruments {
    /// Reads them. `world` has the game's own names for some of them; the others get one made from
    /// what the files call them.
    pub fn read(root: &Path, index: Arc<AudioIndex>, world: Option<&World>) -> Result<Self> {
        let file = data::game::install::assets_dir(root).join("initial/Data/Resources/OutfitDefs.json");
        let text = data::files::read(&file).with_context(|| format!("opening {}", file.display()))?;
        let rows: serde_json::Value = serde_json::from_slice(&text).with_context(|| format!("reading {}", file.display()))?;
        Self::put_together(&rows, index, world)
    }

    fn put_together(rows: &serde_json::Value, index: Arc<AudioIndex>, world: Option<&World>) -> Result<Self> {
        let events: HashMap<String, String> = index
            .events
            .iter()
            .filter_map(|e| {
                let short = e.get(..FOLDER.len()).filter(|f| f.eq_ignore_ascii_case(FOLDER)).map(|_| &e[FOLDER.len()..])?;
                (!short.contains('/')).then(|| (short.to_ascii_lowercase(), e.clone()))
            })
            .collect();
        // The player's own copy of a sound; the other is heard from a distance.
        let event = |id: &str| ["local", "", "remote"].iter().find_map(|end| events.get(&format!("{}{end}", id.to_ascii_lowercase())));
        let all: Vec<String> = events.values().cloned().collect();
        let mut patches = patch::read(&index, &all)?;
        patches.retain(|_, p| p.top() > 1.0);

        let icons: Vec<&str> = rows.as_array().into_iter().flatten().filter_map(|r| r["icon"].as_str()).collect();
        let mut looks: HashMap<&str, Vec<Look>> = HashMap::new();
        for row in rows.as_array().into_iter().flatten() {
            let text = |k: &str| row[k].as_str().unwrap_or_default().to_owned();
            let used = row["abilities"].as_array().into_iter().flatten().find(|a| a["event"] == "SocialInstrument");
            let Some(a) = used else { continue };
            let number = a["sub_type"].as_u64().unwrap_or(0);
            let Some(k) = TABLE.iter().find(|k| a["type"] == k.family && u64::from(k.number) == number) else { continue };
            let outfit = text("name");
            let icon = text("icon");
            let sold = world.and_then(|w| shop_name(w, &icon, &icons).or_else(|| w.strings.item_name(&outfit)));
            let name = sold.unwrap_or_else(|| plain_name(&outfit));
            let season = world.and_then(|w| w.season(&text("season"))).map(|s| s.name.clone()).unwrap_or_default();
            let sustain = a["supports_sustain"].as_bool().unwrap_or(false);
            looks.entry(k.id).or_default().push(Look { name, icon, season, outfit, sustain });
        }
        let mut list = Vec::new();
        let mut taken = Vec::new();
        for k in &TABLE {
            let Some(e) = event(k.id).filter(|e| patches.contains_key(*e)) else { continue };
            if taken.contains(e) {
                continue;
            }
            taken.push(e.clone());
            let looks = looks.remove(k.id).unwrap_or_default();
            let pad = match k.family {
                "drums4" => Pad::Four,
                "drums" => Pad::Eight,
                _ => Pad::Fifteen,
            };
            list.push(Instrument {
                id: k.id.to_owned(),
                name: looks.first().map_or_else(|| plain_name(k.id), |l| l.name.clone()),
                title: String::new(),
                sustain: looks.iter().any(|l| l.sustain),
                looks,
                pad,
                tuning: k.tuning,
                low: k.low,
                program: k.program,
                event: e.clone(),
            });
        }
        // Sounds laid out like an instrument that the program has no number for.
        let mut more: Vec<&String> = patches.keys().filter(|e| !taken.contains(e)).collect();
        more.sort();
        for e in more {
            let short = &e[FOLDER.len()..];
            let id = short.strip_suffix("Local").unwrap_or(short);
            let twin = short.strip_suffix("Remote").is_some_and(|id| event(id).is_some_and(|l| l != e));
            let top = patches[e].top();
            // The breath that goes with the piccolo: the same noise on every key.
            if twin || top < 12.0 || id.ends_with("Burst") {
                continue;
            }
            let sustain = patches[e].hits(0.0, 0.0).any(|h| h.looped);
            list.push(Instrument {
                id: id.to_owned(),
                name: plain_name(id),
                title: String::new(),
                looks: Vec::new(),
                pad: Pad::Fifteen,
                tuning: Tuning::Scale,
                sustain,
                low: if id.contains("Guitar") { 48 } else { 60 },
                program: 0,
                event: e.clone(),
            });
        }
        if list.is_empty() {
            bail!("The sound banks hold no instruments");
        }
        // As the game's own first: those something plays, in the table's order.
        list.sort_by_key(|i| i.looks.is_empty());
        give_titles(&mut list);
        Ok(Self { list, patches, index })
    }

    pub fn get(&self, id: &str) -> Option<&Instrument> {
        self.list.iter().find(|i| i.id == id)
    }

    /// The recordings of an instrument, as indices into [`AudioIndex::sounds`], lowest first.
    pub fn sounds(&self, id: &str) -> Vec<usize> {
        let Some(p) = self.get(id).and_then(|i| self.patches.get(&i.event)) else { return Vec::new() };
        let mut out: Vec<usize> = Vec::new();
        for s in p.zones.iter().flat_map(|z| &z.takes).map(|t| t.sound) {
            if !out.contains(&s) {
                out.push(s);
            }
        }
        out
    }

    /// The instrument that plays a recording, and the key it is heard on in C when it has one.
    pub fn playing(&self, sound: usize) -> Option<(&Instrument, Option<usize>)> {
        self.list.iter().find_map(|i| {
            let p = self.patches.get(&i.event)?;
            p.zones.iter().any(|z| z.takes.iter().any(|t| t.sound == sound)).then(|| {
                let has = |k: &usize| p.hits(i.tuning.pitch(*k, 0), 0.0).any(|h| h.takes.iter().any(|t| t.sound == sound));
                (i, (0..i.pad.keys()).find(has))
            })
        })
    }

    /// The recording heard for a key.
    pub fn sound(&self, id: &str, key: usize, tonic: usize) -> Option<usize> {
        let i = self.get(id)?;
        self.patches.get(&i.event)?.hits(i.tuning.pitch(key, tonic), tonic as f32).next().map(|h| h.takes[0].sound)
    }

    pub fn index(&self) -> &Arc<AudioIndex> {
        &self.index
    }

    /// Decodes an instrument. Takes up to half a second: call it on a worker.
    pub fn load(&self, id: &str, progress: &Progress) -> Result<Arc<Loaded>> {
        let i = self.get(id).with_context(|| format!("There is no instrument called {id} in this install"))?;
        let p = self.patches.get(&i.event).context("its event is missing")?;
        // The microphone has three recordings of each note, twelve seconds long. One is enough there.
        let all = |takes: usize| {
            let mut v: Vec<(usize, bool)> = p.zones.iter().flat_map(|z| z.takes.iter().take(takes).map(|t| (t.sound, z.looped))).collect();
            v.sort_unstable();
            v.dedup_by_key(|s| s.0);
            v
        };
        let size = |v: &[(usize, bool)]| -> u64 {
            v.iter().filter_map(|(s, _)| self.index.sounds.get(*s)).map(|s| u64::from(s.info.samples) * u64::from(s.info.channels) * 2).sum()
        };
        let sounds = Some(all(usize::MAX)).filter(|v| size(v) <= ROOM).unwrap_or_else(|| all(1));
        progress.set_stage(&format!("Loading {}", i.name), sounds.len());
        let samples = data::par::map(&sounds, |&(s, looped)| {
            progress.step();
            if progress.is_cancelled() { None } else { self.index.decode(s).ok().map(|p| Sample::new(&p, looped)) }
        });
        progress.check_cancelled()?;
        // A recording that cannot be read leaves its notes silent, not the whole instrument.
        let place: HashMap<usize, usize> = sounds.iter().zip(&samples).filter(|(_, s)| s.is_some()).enumerate().map(|(n, ((s, _), _))| (*s, n)).collect();
        let samples: Vec<Sample> = samples.into_iter().flatten().collect();
        if samples.is_empty() {
            bail!("None of the sounds of {} can be read", i.name);
        }
        let mut notes = Vec::with_capacity(TONICS.len() * KEYS);
        for tonic in 0..TONICS.len() {
            for key in 0..KEYS {
                let mut strikes = Vec::new();
                if key < i.pad.keys() {
                    let want = i.tuning.pitch(key, tonic);
                    // A few unused sounds stop short of the highest notes: bend the last one.
                    let pitch = want.min((p.top() - 0.5).floor());
                    for h in p.hits(pitch, tonic as f32) {
                        let takes: Vec<(usize, f32)> =
                            h.takes.iter().filter_map(|t| Some((*place.get(&t.sound)?, db(h.gain_db + t.gain_db) * MAKE_UP))).collect();
                        if !takes.is_empty() {
                            strikes.push(Strike { takes, semitones: h.semitones + (want - pitch) });
                        }
                    }
                }
                notes.push(strikes);
            }
        }
        let fades = [1.0, 2.0, 3.0, 4.0, 5.0].map(|n| db(p.fade(n)));
        let fades = if fades[4] == 1.0 { USUAL_FADES } else { fades };
        Ok(Arc::new(Loaded { id: i.id.clone(), sustain: i.sustain, envelope: p.envelope, samples, notes, fades }))
    }
}

/// The shop's name for a later version of an instrument, such as `Triumph Horn`. Its key has the
/// word that the icon's name ends in. `icons` has the icons of all outfits: an instrument that
/// exists in both versions gives the shop's name to the later one.
fn shop_name(world: &World, icon: &str, icons: &[&str]) -> Option<String> {
    let tail = icon.strip_prefix("UiOutfitProp")?;
    let word = match tail.strip_prefix("Reskin") {
        Some(w) => w,
        None if icons.contains(&format!("UiOutfitPropReskin{tail}").as_str()) => return None,
        None => tail,
    };
    let name = |w: &str| world.strings.plain(&format!("commerce_item_name_musicshop_{w}"));
    let word = word.to_ascii_lowercase();
    name(&word).or_else(|| name(&format!("{word}upright")))
}

/// Tells instruments of the same name apart by their season, or by a number where they share that.
fn give_titles(list: &mut [Instrument]) {
    let season = |i: &Instrument| i.looks.first().map(|l| l.season.clone()).unwrap_or_default();
    let all: Vec<(String, String)> = list.iter().map(|i| (i.name.clone(), season(i))).collect();
    for (n, i) in list.iter_mut().enumerate() {
        let twins = all.iter().filter(|a| **a == all[n]).count();
        if twins > 1 {
            i.name = format!("{} {}", i.name, all[..=n].iter().filter(|a| **a == all[n]).count());
        }
        let named_so = all.iter().filter(|a| a.0 == all[n].0).count();
        let short = all[n].1.strip_prefix("Season of ").unwrap_or(&all[n].1);
        let short = short.strip_prefix("the ").unwrap_or(short);
        i.title = if named_so > twins && !short.is_empty() { format!("{} ({short})", i.name) } else { i.name.clone() };
    }
}

/// What most instruments do with the older sounds of a key that is struck again; used for those
/// that have no such curve, so that a drum roll does not pile up without end.
const USUAL_FADES: [f32; 5] = [1.0, 0.83, 0.65, 0.5, 0.0];

/// A level in dB as a factor. The bank's lowest, about -80, is silence.
fn db(v: f32) -> f32 {
    if v <= -40.0 { 0.0 } else { 10f32.powf(v / 20.0) }
}

/// One of the sounds that make up a note.
pub struct Strike {
    /// Sample and level of the recordings to take in turn.
    pub(crate) takes: Vec<(usize, f32)>,
    pub(crate) semitones: f32,
}

/// An instrument that is ready to be played.
pub struct Loaded {
    pub id: String,
    pub(crate) sustain: bool,
    pub(crate) envelope: Envelope,
    pub(crate) samples: Vec<Sample>,
    /// For each musical key its [`KEYS`] keys.
    notes: Vec<Vec<Strike>>,
    /// Level of the sounds of one key, the newest first.
    pub(crate) fades: [f32; 5],
}

impl Loaded {
    pub(crate) fn strikes(&self, key: usize, tonic: usize) -> &[Strike] {
        if key >= KEYS { &[] } else { self.notes.get(tonic % TONICS.len() * KEYS + key).map_or(&[], Vec::as_slice) }
    }

    /// Memory taken by the recordings.
    pub fn bytes(&self) -> usize {
        self.samples.iter().map(Sample::bytes).sum()
    }

    /// The longest its notes can sound after they are struck or let go, in seconds.
    pub fn tail(&self) -> f64 {
        let ring = self.samples.iter().map(Sample::secs).fold(0.0, f64::max);
        if self.sustain { f64::from(self.envelope.release) } else { ring * 1.2 }
    }
}

/// `CharSkyKid_Prop_AP03PanFlute_01` as `Pan Flute`.
fn plain_name(outfit: &str) -> String {
    let s = outfit.rsplit_once("Prop_").map_or(outfit, |(_, n)| n);
    // The season's number in front, as in AP03 or 4thAnniv.
    let s = s.strip_prefix("AP").map_or(s, |r| r.trim_start_matches(|c: char| c.is_ascii_digit()));
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).map(|b| chars[b]);
        let starts = c.is_uppercase() && before.is_some_and(|b| b.is_lowercase()) || c == '_';
        if starts && !out.ends_with(' ') {
            out.push(' ');
        }
        if c != '_' {
            out.push(c);
        }
    }
    tidy(&out)
}

/// Leaves out what means nothing to a reader: numbers of variants and words of the file names.
fn tidy(name: &str) -> String {
    let mut words: Vec<&str> = name.split_whitespace().filter(|w| !matches!(*w, "AP" | "Basic" | "Fancy" | "Anims")).collect();
    while words.len() > 1 && words.last().is_some_and(|w| w.chars().all(|c| c.is_ascii_digit())) {
        words.pop();
    }
    match words.join(" ").as_str() {
        // What the files call the horn, after what it was before the game came out.
        "Voice" => "Horn".into(),
        "Bass" => "Contrabass".into(),
        "Hand Pan" => "Handpan".into(),
        "4th Anniv Lead" => "Anniversary Lead".into(),
        "4th Anniv Bass" => "Anniversary Bass".into(),
        "4th Anniv Arp" => "Anniversary Arpeggio".into(),
        "TR909" => "Drum Machine".into(),
        other => other.into(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use audio::bank::Pcm;

    /// An instrument whose keys all play the given sounds in turn, at their own pitch raised by
    /// the scale. Its release is 100 ms.
    pub fn kit(sounds: &[Pcm], looped: bool, sustain: bool) -> Arc<Loaded> {
        let samples: Vec<Sample> = sounds.iter().map(|p| Sample::new(p, looped)).collect();
        let takes: Vec<(usize, f32)> = (0..samples.len()).map(|n| (n, 1.0)).collect();
        let notes = (0..TONICS.len() * KEYS)
            .map(|n| vec![Strike { takes: takes.clone(), semitones: Tuning::Scale.pitch(n % KEYS, n / KEYS) }])
            .collect();
        let envelope = Envelope { attack: 0.0, release: 0.1, bend: 0.0 };
        Arc::new(Loaded { id: "Test".into(), sustain, envelope, samples, notes, fades: USUAL_FADES })
    }

    #[test]
    fn names_are_for_readers() {
        let name = |s| plain_name(s);
        assert_eq!(name("CharSkyKid_Prop_AP03PanFlute_01"), "Pan Flute");
        assert_eq!(name("CharSkyKid_Prop_Voice"), "Horn");
        assert_eq!(name("CharSkyKid_Prop_AP23CelloBasic"), "Cello");
        assert_eq!(name("CharSkyKid_Prop_AP23PianoAnims"), "Piano");
        assert_eq!(name("4thAnnivLead"), "Anniversary Lead");
        assert_eq!(tidy("Hand Pan 02"), "Handpan");
        assert_eq!(tidy("AP Piano 01"), "Piano");
        assert_eq!(tidy("12"), "12");
    }

    #[test]
    fn keys_become_pitches() {
        assert_eq!((0..15).map(|k| Tuning::Scale.pitch(k, 2) as u8 - 2).collect::<Vec<_>>(), SCALE);
        assert_eq!((Tuning::Voice.pitch(0, 2), Tuning::Voice.pitch(0, 3)), (14.0, 3.0));
        assert_eq!((Tuning::Sets.pitch(3, 1), Tuning::Sets.pitch(3, 2), Tuning::Sets.pitch(3, 7)), (3.0, 13.0, 23.0));
        assert_eq!(Tuning::Fixed.pitch(5, 9), 5.0);
    }

    #[test]
    fn events_lead_to_instruments() {
        assert_eq!(of_event("event:/sound/UI/Persistent/HarpLocal"), Some("Harp"));
        assert_eq!(of_event("sound/UI/Persistent/HarpRemote"), Some("Harp"));
        assert_eq!((of_event("sound/UI/Persistent/Wind"), of_event("sound/UI/HarpLocal")), (None, None));
    }

    #[test]
    fn the_table_has_no_number_twice() {
        let all: Vec<_> = TABLE.iter().map(|k| (k.family, k.number)).collect();
        assert!(all.iter().enumerate().all(|(i, k)| !all[..i].contains(k)));
        // Fifteen melodies, three basses, eleven winds, eight drums and two of four keys.
        let count = |f: &str| all.iter().filter(|k| k.0 == f).count();
        assert_eq!(["melody", "bass", "wind", "drums", "drums4"].map(count), [15, 3, 11, 8, 2]);
    }

    /// The installed game's instruments, read once for all tests.
    pub fn installed(test: &str) -> Option<&'static Instruments> {
        static ALL: std::sync::OnceLock<Option<Instruments>> = std::sync::OnceLock::new();
        ALL.get_or_init(|| {
            let root = data::testing::game_root(test)?;
            let index = AudioIndex::build(&data::game::install::assets_dir(&root), &Progress::default()).unwrap();
            Some(Instruments::read(&root, Arc::new(index), Some(&World::load(&root))).unwrap())
        })
        .as_ref()
    }

    /// Pitch of a sound as a MIDI note with its fraction, by how well it matches itself shifted.
    pub fn heard_pitch(x: &[f32], rate: f32, near: f32) -> f32 {
        if near >= 70.0 {
            // A period is only a few frames, and bells and bars have more than one: look for the
            // strongest tone instead.
            let power = |midi: f32| {
                let w = std::f32::consts::TAU * 440.0 * ((midi - 69.0) / 12.0).exp2() / rate;
                let n = x.len() as f32;
                let (mut a, mut b) = (0.0f32, 0.0f32);
                for (i, v) in x.iter().enumerate() {
                    let window = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
                    a += v * window * (w * i as f32).cos();
                    b += v * window * (w * i as f32).sin();
                }
                a * a + b * b
            };
            let all = (-75..=75).map(|c| near + c as f32 * 0.02);
            return all.max_by(|a, b| power(*a).total_cmp(&power(*b))).unwrap();
        }
        let period = |midi: f32| rate / (440.0 * ((midi - 69.0) / 12.0).exp2());
        let (lo, hi) = (period(near + 1.5) as usize, period(near - 1.5) as usize + 2);
        let like = |lag: usize| {
            let (a, b) = (&x[..x.len() - lag], &x[lag..]);
            let dot = |p: &[f32], q: &[f32]| p.iter().zip(q).map(|(x, y)| f64::from(x * y)).sum::<f64>();
            dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1e-12)
        };
        // Many periods together are more exact than one.
        let many = ((x.len() / 2) / hi).clamp(1, 12);
        let one = (lo..=hi).max_by(|a, b| like(*a).total_cmp(&like(*b))).unwrap();
        let best = (one * many - many..=one * many + many).max_by(|a, b| like(*a).total_cmp(&like(*b))).unwrap();
        69.0 + 12.0 * (rate / (best as f32 / many as f32) / 440.0).log2()
    }

    #[test]
    fn the_install_has_its_instruments() {
        let Some(all) = installed("the_install_has_its_instruments") else { return };
        for i in &all.list {
            println!("{:16} {:32} {:?} {:?} sustain {} {} looks, {} sounds", i.id, i.title, i.pad, i.tuning, i.sustain, i.looks.len(), all.sounds(&i.id).len());
        }
        let played = all.list.iter().filter(|i| !i.looks.is_empty()).count();
        assert!(played >= 30, "{played}");
        for (n, i) in all.list.iter().enumerate() {
            assert!(all.list[..n].iter().all(|o| o.title != i.title && o.id != i.id), "{} twice", i.title);
            // Every key has a sound in every musical key.
            for (tonic, letter) in TONICS.iter().enumerate() {
                for key in 0..i.pad.keys() {
                    let p = &all.patches[&i.event];
                    let pitch = i.tuning.pitch(key, tonic);
                    let inside = i.looks.is_empty() || p.hits(pitch, tonic as f32).count() > 0;
                    assert!(inside, "{} has no sound for key {key} in {letter}", i.id);
                }
            }
        }
        assert!(all.get("Piano").unwrap().note(0, 0) == Some(60) && all.get("Cymbals").unwrap().pad == Pad::Four);
        let s = all.sound("Piano", 14, 3).unwrap();
        let (i, _) = all.playing(s).unwrap();
        assert_eq!(i.id, "Piano");
    }
}
