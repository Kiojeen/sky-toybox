//! What each sound is called here and where the game uses it.
//!
//! The game names its sounds for itself: `anim_hairTousleTakeLv2G01`. Sounds are played by
//! events, emote clips and levels name those events, and spirits teach the emotes. Following that
//! gives every sound a readable title and something to search for.

use crate::core::SoundPick;
use sky_audio::bank::{AudioIndex, Category};
use sky_data::world::World;
use sky_film::{ClipRef, SoundSource};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// An emote as the Avatar section plays it.
#[derive(Clone, Debug)]
pub struct Emote {
    pub name: String,
    pub clips: Vec<ClipRef>,
}

#[derive(Clone, Debug, Default)]
pub struct Named {
    pub title: String,
    /// What [`AudioIndex::find`] takes to find exactly this one: its name, or `#n` when others in
    /// the bank share the name.
    pub key: String,
    /// The events behind it, without `event:/`. Found by name where the banks do not link one.
    pub events: Vec<String>,
    /// Indices into [`Names::emotes`].
    pub emotes: Vec<u32>,
    /// Spirits that teach the emote or call it belongs to.
    pub spirits: Vec<String>,
    /// Level folders that play it.
    pub levels: Vec<String>,
    /// The season it was made for, if its name says.
    pub season: Option<String>,
    /// Everything a search looks through, in lower case.
    hay: String,
}

#[derive(Clone, Debug, Default)]
pub struct Bank {
    pub title: String,
    pub realm: &'static str,
    /// Its part of [`AudioIndex::sounds`].
    pub sounds: std::ops::Range<usize>,
}

/// What [`Names::build`] needs, taken while drawing and handed to a worker.
pub struct Plan {
    pub index: Arc<AudioIndex>,
    pub world: Option<Arc<World>>,
    pub emotes: Vec<Emote>,
    pub levels: Vec<String>,
}

#[derive(Default)]
pub struct Names {
    pub sounds: Vec<Named>,
    pub banks: Vec<Bank>,
    pub emotes: Vec<Emote>,
}

impl Named {
    /// Whether every word of `q` (lower case) is in the name or one of its uses.
    pub fn matches(&self, q: &str) -> bool {
        q.split_whitespace().all(|w| self.hay.contains(w))
    }
}

impl Names {
    /// Works for a moment; call it on a worker. Without a world only the names are cleaned up.
    pub fn build(plan: Plan) -> Self {
        let Plan { index, world, emotes, levels } = plan;
        let (index, world) = (&*index, world.as_deref());
        let banks = banks(index, world);
        let uses = Uses::new(world, &emotes, &levels);
        // Banks of one name in two packs count as one for `AudioIndex::find`.
        let mut halves: HashMap<String, u32> = HashMap::new();
        for (b, g) in banks.iter().zip(&index.groups) {
            *halves.entry(g.name.to_lowercase()).or_default() += u32::from(!b.sounds.is_empty());
        }
        let mut twins: HashMap<(usize, &str), u32> = HashMap::new();
        for s in &index.sounds {
            *twins.entry((s.group, &s.info.name)).or_default() += 1;
        }
        let mut sounds = Vec::with_capacity(index.sounds.len());
        let mut counted: HashMap<String, usize> = HashMap::new();
        for (i, s) in index.sounds.iter().enumerate() {
            let group = &index.groups[s.group];
            let bank = group.name.to_lowercase();
            let split = halves[&bank] > 1;
            let n = counted.entry(bank).or_default();
            let key = if split || twins[&(s.group, s.info.name.as_str())] > 1 { format!("#{n}") } else { s.info.name.clone() };
            *n += 1;
            let mut events: Vec<String> = index.event_names(i).iter().filter_map(|e| e.strip_prefix("event:/")).map(str::to_owned).collect();
            let linked = !events.is_empty();
            if !linked && let Some(e) = world.and_then(|w| by_name(w, &s.info.name)) {
                events.push(e);
            }
            let mut named = Named { title: title(&s.info.name, if linked { &events } else { &[] }), key, events, ..Named::default() };
            uses.fill(&mut named);
            named.season = season(&s.info.name).and_then(|n| Some(world?.seasons.iter().find(|s| s.number == Some(n))?.name.clone()));
            named.hay = hay(&named, &s.info.name, &banks[s.group], &group.name, s.category, &emotes);
            sounds.push(named);
        }
        Self { sounds, banks, emotes }
    }

    /// How a sound is remembered as a favourite.
    pub fn favourite(&self, index: &AudioIndex, i: usize) -> String {
        format!("{}/{}", index.groups[index.sounds[i].group].name, self.sounds[i].key)
    }

    /// The whole sound without effects, for the film.
    pub fn pick(&self, index: &AudioIndex, i: usize) -> SoundPick {
        let s = &index.sounds[i];
        SoundPick {
            source: SoundSource::Game { bank: index.groups[s.group].name.clone(), name: self.sounds[i].key.clone() },
            label: self.sounds[i].title.clone(),
            trim: 0.0,
            secs: s.info.duration_secs() as f32,
            looping: false,
            effects: None,
        }
    }
}

fn hay(n: &Named, raw: &str, bank: &Bank, group: &str, category: Category, emotes: &[Emote]) -> String {
    let mut h = [raw, &n.title, &bank.title, bank.realm, group, category_name(category)].join("\n");
    for t in n.events.iter().chain(&n.spirits).chain(&n.levels).chain(&n.season) {
        h.push('\n');
        h.push_str(t);
    }
    for &e in &n.emotes {
        h.push('\n');
        h.push_str(&emotes[e as usize].name);
    }
    h.to_lowercase()
}

pub fn category_name(c: Category) -> &'static str {
    match c {
        Category::Music => "Music",
        Category::Ambience => "Ambience",
        Category::Sfx => "Effects",
    }
}

fn realm(pack: &str) -> &'static str {
    match pack {
        "initial" => "Everywhere",
        "dawn" => "Isle of Dawn",
        "prairie" => "Daylight Prairie",
        "rain" => "Hidden Forest",
        "sunset" => "Valley of Triumph",
        "dusk" => "Golden Wasteland",
        "night" => "Vault of Knowledge",
        "storm" => "Eye of Eden",
        _ => "Seasons and extras",
    }
}

fn banks(index: &AudioIndex, world: Option<&World>) -> Vec<Bank> {
    let mut out: Vec<Bank> = index.groups.iter().map(|g| Bank { title: bank_title(&g.name, world), realm: realm(&g.pack), sounds: 0..0 }).collect();
    for (i, s) in index.sounds.iter().enumerate() {
        let r = &mut out[s.group].sounds;
        // Banks are read one after the other, so each is one run of sounds.
        *r = if r.start == r.end { i..i + 1 } else { r.start..i + 1 };
    }
    out
}

fn bank_title(name: &str, world: Option<&World>) -> String {
    let known = match name {
        "Boot" => "Start-up",
        "Common" => "Common music",
        "Music_Sheets" => "Sheet music",
        "Music_CollectQuest" => "Collecting and quests",
        "SFX_AvatarAnim" | "SFX_AvatarAnim_Initial" => "Kid movements",
        "SFX_CandleSpace" | "SFX_CandleSpace_Initial" => "Constellations",
        "SFX_Common" | "SFX_Common_Initial" | "SFX_Common_Initial21k" => "Common effects",
        "SFX_Emote" | "SFX_Emote_Initial" => "Emotes",
        "SFX_Instrument" => "Instruments",
        "SFX_LightCrature" | "SFX_LightCrature_Initial" => "Light creatures",
        "SFX_DarkCreature" => "Dark creatures",
        "SFX_MainStreet" => "Aviary Village effects",
        "Music_Aviary" => "Aviary Village music",
        "SFX_Shout" => "Calls",
        "SFX_SpiritAnim" => "Spirit movements",
        "SFX_Aurora" => "Aurora effects",
        _ => "",
    };
    if !known.is_empty() {
        let part = if name.ends_with("21k") {
            ", low quality"
        } else if name.ends_with("_Initial") {
            ", first download"
        } else {
            ""
        };
        return format!("{known}{part}");
    }
    let (kind, rest) = match name.split_once('_') {
        Some(("Music", r)) => ("music", r),
        Some(("SFX", r)) => ("effects", r),
        _ => ("", name),
    };
    let season = rest.strip_prefix("AP").and_then(|n| n.parse::<u32>().ok());
    if let Some(s) = season.and_then(|n| world?.seasons.iter().find(|s| s.number == Some(n))) {
        return s.name.clone();
    }
    if let Some(n) = season {
        return format!("Season {n}");
    }
    let place = match rest {
        "Dawn_Extra" => "More Dawn".into(),
        "RainCave" => "Rain caves".into(),
        "GO" => return "Game objects".into(),
        r if kind.is_empty() => return format!("Test, {}", lower_first(&readable(r.rsplit("tempVince_").next().unwrap_or(r)))),
        r => readable(r),
    };
    format!("{place} {kind}")
}

/// Which emotes, spirits and levels an event belongs to, by lower-case event name.
struct Uses {
    emotes: HashMap<String, BTreeSet<u32>>,
    levels: HashMap<String, Vec<String>>,
    calls: HashMap<String, String>,
    teachers: HashMap<u32, Vec<String>>,
}

impl Uses {
    fn new(world: Option<&World>, emotes: &[Emote], levels: &[String]) -> Self {
        let mut u = Self { emotes: HashMap::new(), levels: world.map(|w| in_levels(w, levels)).unwrap_or_default(), calls: HashMap::new(), teachers: HashMap::new() };
        let Some(w) = world else { return u };
        for (i, e) in emotes.iter().enumerate() {
            for c in &e.clips {
                for event in w.sounds.in_clip(&c.name) {
                    u.emotes.entry(event.to_lowercase()).or_default().insert(i as u32);
                }
            }
            let teach = w.spirits.iter().filter(|s| s.named && s.teaches.as_ref().is_some_and(|l| e.clips.iter().any(|c| l.uses_clip(&c.name))));
            let names: BTreeSet<&str> = teach.map(|s| s.name.as_str()).collect();
            if !names.is_empty() {
                u.teachers.insert(i as u32, names.into_iter().map(str::to_owned).collect());
            }
        }
        for s in w.spirits.iter().filter(|s| s.named) {
            if let Some(e) = s.teaches.as_ref().and_then(|l| l.call_event()) {
                u.calls.insert(e.to_lowercase(), s.name.clone());
            }
        }
        u
    }

    fn fill(&self, n: &mut Named) {
        let (mut emotes, mut spirits, mut levels) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        for leaf in n.events.iter().map(|e| leaf(e).to_lowercase()) {
            emotes.extend(self.emotes.get(&leaf).into_iter().flatten().copied());
            spirits.extend(self.calls.get(&leaf).cloned());
            levels.extend(self.levels.get(&leaf).into_iter().flatten().cloned());
        }
        // A sound half the emotes share (a footstep) says nothing about its teachers.
        if emotes.len() <= 4 {
            spirits.extend(emotes.iter().filter_map(|e| self.teachers.get(e)).flatten().cloned());
        }
        n.emotes = emotes.into_iter().collect();
        n.spirits = spirits.into_iter().collect();
        n.levels = levels.into_iter().collect();
    }
}

pub fn leaf(event: &str) -> &str {
    event.rsplit('/').next().unwrap_or(event)
}

/// The event a sound belongs to going by its name, where the banks have no link: `clap03-2` is a
/// take of `clap`.
fn by_name(w: &World, raw: &str) -> Option<String> {
    stems(raw).into_iter().find_map(|s| w.sounds.find(s)).map(|s| s.path.trim_start_matches("event:/").to_owned())
}

/// `name` and what is left after taking off the numbers and notes that tell takes apart, longest
/// first.
fn stems(name: &str) -> Vec<&str> {
    let mut out = vec![name];
    let mut s = name;
    loop {
        let t = s.trim_end_matches(|c: char| c.is_ascii_digit() || "-_ .+".contains(c));
        // A note, as in `harpG4` or `shout_A`: one capital after a small letter or a gap.
        let mut back = t.chars().rev();
        let note = t.len() > 4 && back.next().is_some_and(|c| ('A'..='G').contains(&c)) && back.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_');
        let next = if note && t.len() != s.len() { &t[..t.len() - 1] } else { t };
        if next.len() == s.len() || next.len() < 4 {
            return out;
        }
        s = next;
        out.push(s);
    }
}

/// A readable title. `events` are the ones the banks link to it.
fn title(raw: &str, events: &[String]) -> String {
    let lower = raw.to_ascii_lowercase();
    // Working titles of the music say who wrote it when; the event says where it plays.
    let working = raw.starts_with(|c: char| c.is_ascii_digit()) || ["tgc_", "s_music", "musicz"].iter().any(|p| lower.starts_with(p));
    if working && let Some(e) = events.first() {
        const PLAIN: [&str; 9] = ["parameterized", "cinematics", "sheets", "quests", "collect", "stingers", "persistent", "spatialized", "music"];
        let season = |p: &str| p.len() < 4 && p.starts_with(['s', 'S']);
        let place = e.split('/').rev().nth(1).filter(|p| !PLAIN.contains(&p.to_ascii_lowercase().as_str()) && !season(p));
        let name = readable(leaf(e));
        return match place.map(readable) {
            Some(p) if !name.to_lowercase().contains(&p.to_lowercase()) => format!("{p}, {}", lower_first(&name)),
            _ => name,
        };
    }
    if let Some(step) = footstep(&lower) {
        return step;
    }
    let mut s = raw;
    for p in ["anim_", "Anim_", "sfx_", "SFX_", "mus_"] {
        s = s.strip_prefix(p).unwrap_or(s);
    }
    let t = match s.strip_prefix("Shout").and_then(|r| r.split_once("Collectible")) {
        Some((who, take)) => readable(&format!("{who} call {take}")),
        None => readable(s),
    };
    if t.is_empty() { raw.to_owned() } else { t }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    let first = c.next();
    // Leave `S31` alone.
    if c.clone().next().is_some_and(|n| n.is_uppercase() || n.is_ascii_digit()) {
        return s.to_owned();
    }
    first.into_iter().flat_map(char::to_lowercase).chain(c).collect()
}

/// `fs_sd_wk_wet02-4`: footsteps by ground, gait and take. Parts nobody can be sure of stay as
/// they are.
fn footstep(lower: &str) -> Option<String> {
    let rest = lower.strip_prefix("fs_")?;
    let (words, number) = rest.split_at(rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len()));
    let mut words = words.split('_').filter(|w| !w.is_empty());
    let mut out = match words.next()? {
        "sd" => "Footstep on sand".to_owned(),
        "gr" => "Footstep on grass".to_owned(),
        "rk" => "Footstep on rock".to_owned(),
        "st" => "Footstep on stone".to_owned(),
        "wd" => "Footstep on wood".to_owned(),
        "mt" => "Footstep on metal".to_owned(),
        "sn" => "Footstep on snow".to_owned(),
        "cl" => "Footstep on cloth".to_owned(),
        "wt" => "Footstep in water".to_owned(),
        "mud" => "Footstep in mud".to_owned(),
        g @ ("canvas" | "paint" | "tree") => format!("Footstep on {g}"),
        g => format!("Footstep, {g}"),
    };
    for w in words {
        out.push_str(", ");
        out.push_str(match w {
            "wk" => "walking",
            "rn" => "running",
            "ld" => "landing",
            w => w,
        });
    }
    if !number.is_empty() {
        out.push(' ');
        out.push_str(&take(number));
    }
    Some(out)
}

/// `02-4` is take 2-4.
fn take(number: &str) -> String {
    let parts: Vec<&str> = number.split(|c: char| !c.is_ascii_alphanumeric()).filter(|p| !p.is_empty()).collect();
    let short = |p: &str| if p.len() < 4 && p.trim_start_matches('0').is_empty() { "0".to_owned() } else { p.trim_start_matches('0').to_owned() };
    parts.into_iter().map(short).collect::<Vec<_>>().join("-")
}

/// An id cut into words and numbers: `hopLv2As01-3` is `hop Lv 2 As 01-3`.
fn pieces(id: &str) -> Vec<String> {
    let c: Vec<char> = id.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut fresh = true;
    for (i, &ch) in c.iter().enumerate() {
        if "_ .,()&".contains(ch) {
            fresh = true;
            continue;
        }
        let prev = i.checked_sub(1).map_or(' ', |p| c[p]);
        let next = c.get(i + 1).copied().unwrap_or(' ');
        // A dash joins numbers; between words it is a gap. `+` belongs to the note before it.
        if ch == '-' && !(prev.is_ascii_digit() && next.is_ascii_digit()) {
            fresh = true;
            continue;
        }
        let digit = |c: char| c.is_ascii_digit() || c == '-';
        let cut = fresh
            || (ch != '+' && digit(ch) != digit(prev))
            || (prev == '+' && ch != '+')
            || (ch.is_uppercase() && (prev.is_lowercase() || (prev.is_uppercase() && next.is_lowercase() && next != 's')));
        if cut {
            out.push(String::new());
        }
        fresh = false;
        out.last_mut().expect("a piece was just started").push(ch);
    }
    out
}

/// A name of the game's as a phrase: `AP27_amb_Bricks_A_01` is "S27 ambience bricks A 1".
pub fn readable(id: &str) -> String {
    let p = pieces(id);
    let number = |i: usize| p.get(i).filter(|w| w.starts_with(|c: char| c.is_ascii_digit())).map(|w| take(w));
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < p.len() {
        let w = p[i].as_str();
        let l = w.to_ascii_lowercase();
        let next = number(i + 1);
        let (word, used) = match (l.as_str(), next) {
            ("do", _) if i == 0 && p.get(1).is_some_and(|n| n.starts_with(char::is_uppercase)) => {
                (format!("Days of {}", if p[1] == "M" { "Mischief" } else { &p[1] }), 2)
            }
            ("ap", Some(n)) => (format!("S{n}"), 2),
            ("s", Some(n)) if i == 0 && n.len() == 2 => (format!("S{n}"), 2),
            ("lv" | "lvl", Some(n)) => (format!("level {n}"), 2),
            ("fq", Some(n)) => (format!("quest {n}"), 2),
            ("lp", _) => ("loop".into(), 1),
            ("amb" | "ambi", _) => ("ambience".into(), 1),
            _ if w.starts_with(|c: char| c.is_ascii_digit()) => (take(w), 1),
            _ if i > 0 && note(w) && (i + 1 == p.len() || number(i + 1).is_some() || p[i + 1].to_ascii_lowercase().starts_with("lv")) => {
                (w.replacen('s', "#", 1), 1)
            }
            _ if w.len() > 1 && w.chars().all(char::is_uppercase) => (w.to_owned(), 1),
            _ => (l, 1),
        };
        out.push(word);
        i += used;
    }
    let s = out.join(" ");
    let mut c = s.chars();
    c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect()
}

/// `G`, `As` (A sharp), `Bb`, `E+` (an octave up).
fn note(w: &str) -> bool {
    let w = w.trim_end_matches('+');
    let mut c = w.chars();
    c.next().is_some_and(|n| ('A'..='G').contains(&n)) && matches!(c.as_str(), "" | "s" | "b")
}

/// The season a name belongs to, from `AP27...` or `S27...`.
fn season(raw: &str) -> Option<u32> {
    let starts = [raw.find("AP"), raw.starts_with(['s', 'S']).then_some(0), raw.find("_s").map(|i| i + 1)];
    starts.into_iter().flatten().find_map(|at| {
        let digits = raw[at..].trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
        (raw.len() - digits.len() - at <= 2 && (1..=2).contains(&end)).then(|| digits[..end].parse().ok())?
    })
}

/// Every level that plays each event, by lower-case event name.
fn in_levels(world: &World, levels: &[String]) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for l in levels {
        for s in world.sounds.in_level(l) {
            let used = out.entry(s.event.to_lowercase()).or_default();
            if used.last() != Some(l) {
                used.push(l.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_as_phrases() {
        for (raw, want) in [
            ("anim_hairTousleTakeLv2G01", "Hair tousle take level 2 G 1"),
            ("anim_Frustrated_Lv2_As_03", "Frustrated level 2 A# 3"),
            ("AP27_amb_bricks_A_01", "S27 ambience bricks A 1"),
            ("ShoutCrabCollectibleE++01", "Crab call E++ 1"),
            ("fs_sd_wk_wet02-4", "Footstep on sand, walking, wet 2-4"),
            ("DoM2021_CauldronLP01", "Days of Mischief 2021 cauldron loop 1"),
            ("GoldPiano_0", "Gold piano 0"),
            ("3-7", "3-7"),
            ("", ""),
        ] {
            assert_eq!(title(raw, &[]), want, "{raw}");
        }
        assert_eq!(title("20170807_s_musics", &["music/parameterized/Rain/darkfield".into()]), "Rain, darkfield");
        assert_eq!(title("TGC_210520_Sheet22_b", &["music/sheets/sheet25quad".into()]), "Sheet 25 quad");
        // Nothing here may trip over odd names.
        for raw in ["\u{1F}", "--", "é_à-ü+", "APAPAP", "S", "_s", "Do", "fs_", "fs_9", "Shout Collectible", "日本語99"] {
            title(raw, &[]);
            season(raw);
            stems(raw);
        }
    }

    #[test]
    fn takes_lead_back_to_their_event() {
        assert!(stems("anim_hiFiveD01").contains(&"anim_hiFive"));
        assert!(stems("JellyDanceLoop_G-001").contains(&"JellyDanceLoop"));
        assert!(!stems("crabHappy").contains(&"crab"));
        assert_eq!((season("AP27HammerDrop"), season("s26_hubpiano"), season("Sky_s19_Catwalk")), (Some(27), Some(26), Some(19)));
        assert_eq!((season("Snowball3"), season("CrabStep")), (None, None));
    }

    #[test]
    fn every_key_finds_its_sound() {
        let Some(root) = sky_data::testing::sky_root("every_key_finds_its_sound") else { return };
        let assets = sky_data::game::install::assets_dir(&root);
        let index = Arc::new(AudioIndex::build(&assets, &Default::default()).unwrap());
        let world = Arc::new(World::load(&root));
        let clips = vec![ClipRef { pack: String::new(), name: "crawlWeakPose".into() }];
        let emotes = vec![Emote { name: "Crawl, weak".into(), clips }];
        let n = Names::build(Plan { index: index.clone(), world: Some(world), emotes, levels: Vec::new() });
        assert_eq!(n.sounds.len(), index.sounds.len());
        // `find` walks the whole list, so a sample has to do; every namesake is in it.
        for i in (0..n.sounds.len()).filter(|&i| i % 97 == 0 || n.sounds[i].key.starts_with('#') && i % 5 == 0) {
            let bank = &index.groups[index.sounds[i].group].name;
            assert_eq!(index.find(bank, &n.sounds[i].key), Some(i), "{bank} {}", n.sounds[i].key);
        }
        let with = |f: &dyn Fn(&Named) -> bool| n.sounds.iter().filter(|s| f(s)).count();
        assert!(with(&|s| s.title.is_empty()) == 0);
        assert!(with(&|s| !s.events.is_empty()) > n.sounds.len() / 2);
        assert!(with(&|s| !s.spirits.is_empty()) > 100 && with(&|s| !s.emotes.is_empty()) > 0);
        assert!(n.sounds.iter().any(|s| s.matches("weak crawl")));
    }
}
