//! Scheduled events of a level: what the game switches on and off while one runs.
//!
//! A `ScheduledEvent` names a group of nodes (`clump`) that is there while it runs, what it sets off
//! when it begins (`onActive`) and what when it is over (`onInactive`). Setting a node off means
//! switching it on if it is a thing, and doing its work if it is a step: `docs/lighting.md`.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use super::env::EnvZone;
use super::tgcl::{Fields, FieldsExt, Object, Value};

/// What a running event changes, all as indices into the lists of [`super::level::Level`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelEvent {
    /// The event's id, e.g. `global_rainbow` or `bloom_2022_wisteriabloom_1`.
    pub name: String,
    /// Objects shown while the event runs.
    pub show: Vec<usize>,
    /// Objects hidden while the event runs.
    pub hide: Vec<usize>,
    /// Areas that have their light while the event runs, and those that lose it.
    pub light: Vec<usize>,
    pub unlight: Vec<usize>,
}

/// The classes that carry an event further, next to the things it switches.
pub const STEPS: [&str; 7] = ["Clump", "ScheduledEvent", "Enable", "Delay", "IfEnabled", "SetMeshShaderParam", "SetFlame"];

/// What the nodes of a level became in the app.
#[derive(Default)]
pub struct Made {
    /// Node -> objects.
    pub objects: HashMap<usize, Vec<usize>>,
    /// Node -> the flame on it, for flames and candles.
    pub flames: HashMap<usize, usize>,
    /// Node -> area.
    pub areas: HashMap<usize, usize>,
    /// Nodes that start switched off, or on but faded to nothing.
    pub off: HashSet<usize>,
    /// Flames that start unlit.
    pub unlit: HashSet<usize>,
}

/// Nodes a reference field points at (`Ref` or `Refs`).
pub(super) fn refs(f: &Fields, key: &str) -> Vec<usize> {
    match f.get(key) {
        Some(Value::Ref(r)) if *r != u32::MAX => vec![*r as usize],
        Some(Value::Refs(rs)) => rs.iter().filter(|&&r| r != u32::MAX).map(|&r| r as usize).collect(),
        _ => Vec::new(),
    }
}

/// One course of events, from its beginning to when nothing more happens by itself.
struct Course<'a> {
    nodes: &'a [Object],
    made: &'a Made,
    /// Things switched so far.
    things: BTreeMap<usize, bool>,
    flames: BTreeMap<usize, bool>,
    /// Steps taken: a chain can lead back to its beginning.
    taken: HashSet<(usize, bool)>,
}

impl<'a> Course<'a> {
    fn new(nodes: &'a [Object], made: &'a Made) -> Self {
        Self { nodes, made, things: BTreeMap::new(), flames: BTreeMap::new(), taken: HashSet::new() }
    }

    fn all(&mut self, from: usize, field: &str, on: bool) {
        let nodes = self.nodes;
        // A list of its own instead of recursion: some chains are thousands of steps long.
        let Some(f) = nodes.get(from).map(|o| &o.fields) else { return };
        let mut next: Vec<(usize, bool)> = refs(f, field).into_iter().rev().map(|n| (n, on)).collect();
        while let Some((n, on)) = next.pop() {
            let Some(node) = nodes.get(n) else { continue };
            if self.made.objects.contains_key(&n) || self.made.areas.contains_key(&n) {
                self.things.insert(n, on);
                continue;
            }
            if !self.taken.insert((n, on)) {
                continue;
            }
            let f = &node.fields;
            let mut go = |field: &str, on: bool| next.extend(refs(f, field).into_iter().rev().map(|n| (n, on)));
            match node.class.as_str() {
                "Clump" => go("data", on),
                // Switching a step off only keeps it from being taken.
                _ if !on => {}
                "Enable" => go("objects", f.bool("enable").unwrap_or(true)),
                "Delay" => go("events", true),
                "IfEnabled" => {
                    let on = self.enabled(&refs(f, "areTheseObjectsEnabled"));
                    let wanted = !f.bool("triggerOnDisabled").unwrap_or(false);
                    go(if on == wanted { "events" } else { "inverseEvents" }, true);
                }
                "SetMeshShaderParam" => {
                    if let Some(hidden) = fade(f) {
                        for m in self.members(&refs(f, "meshes")) {
                            self.things.insert(m, !hidden);
                        }
                    }
                }
                "SetFlame" => {
                    let lit = f.bool("lit").unwrap_or(true);
                    for m in self.members(&refs(f, "flames")) {
                        self.flames.insert(m, lit);
                    }
                }
                _ => {}
            }
        }
    }

    /// What is in these nodes once groups are opened.
    fn members(&self, of: &[usize]) -> Vec<usize> {
        let (mut open, mut seen, mut out) = (of.to_vec(), HashSet::new(), Vec::new());
        while let Some(n) = open.pop() {
            match self.nodes.get(n) {
                Some(o) if !seen.insert(n) || o.class.is_empty() => {}
                Some(o) if o.class == "Clump" => open.extend(refs(&o.fields, "data")),
                Some(_) => out.push(n),
                None => {}
            }
        }
        out
    }

    fn enabled(&self, of: &[usize]) -> bool {
        let there = |n: &usize| match self.things.get(n) {
            Some(on) => *on,
            None => !self.made.off.contains(n) && self.nodes[*n].fields.bool("enabled").unwrap_or(true),
        };
        self.members(of).iter().all(there)
    }
}

/// Whether the step fades its meshes out (true) or in; `None` when it does something else to them.
pub(super) fn fade(f: &Fields) -> Option<bool> {
    let is = |key: &str| f.str(key).is_some_and(|n| n.trim_start_matches("u_") == "alphaFade");
    let value = |key: &str| match f.get(key) {
        Some(Value::Raw(b)) => b.first_chunk::<4>().map(|b| f32::from_le_bytes(*b)),
        _ => None,
    };
    if is("uniformName") {
        return value("valFloat").map(|v| v >= 0.99);
    }
    (2..=8).find(|i| is(&format!("uniformName_{i}")) && f.bool(&format!("setUniform_{i}")) == Some(true)).and_then(|i| value(&format!("valFloat_{i}"))).map(|v| v >= 0.99)
}

/// What each event changes about the level as it starts, by name; those that share one are merged,
/// and those that change nothing to be seen are left out.
pub fn resolve(nodes: &[Object], made: &Made) -> Vec<LevelEvent> {
    let mut events: BTreeMap<&str, LevelEvent> = BTreeMap::new();
    for (n, node) in nodes.iter().enumerate().filter(|(_, o)| o.class == "ScheduledEvent") {
        let Some(name) = node.fields.str("name").filter(|n| !n.is_empty()) else { continue };
        let mut during = Course::new(nodes, made);
        during.all(n, "clump", true);
        during.all(n, "onActive", true);
        let mut after = Course::new(nodes, made);
        after.all(n, "onInactive", true);
        let event = events.entry(name).or_insert_with(|| LevelEvent { name: name.to_owned(), ..Default::default() });
        // What comes back when the event is over is away while it runs.
        let gone = after.things.iter().filter(|(n, on)| **on && !during.things.contains_key(n)).map(|(n, _)| (*n, false));
        for (n, on) in during.things.iter().map(|(n, on)| (*n, *on)).chain(gone) {
            let flame = made.flames.get(&n);
            let dark = flame.is_some() && !during.flames.get(&n).copied().unwrap_or(!made.unlit.contains(&n));
            let things = made.objects.get(&n).into_iter().flatten().filter(|o| !(dark && Some(*o) == flame));
            if on { &mut event.show } else { &mut event.hide }.extend(things);
            if on { &mut event.light } else { &mut event.unlight }.extend(made.areas.get(&n));
        }
        for (n, lit) in &during.flames {
            let there = during.things.get(n).copied().unwrap_or(!made.off.contains(n));
            if let Some(flame) = made.flames.get(n).filter(|_| there || !lit) {
                if *lit { &mut event.show } else { &mut event.hide }.push(*flame);
            }
        }
    }
    let mut out: Vec<LevelEvent> = events.into_values().collect();
    for e in &mut out {
        for list in [&mut e.show, &mut e.hide, &mut e.light, &mut e.unlight] {
            list.sort_unstable();
            list.dedup();
        }
        // What an event both shows and hides ends up shown.
        e.hide.retain(|h| e.show.binary_search(h).is_err());
        e.unlight.retain(|h| e.light.binary_search(h).is_err());
    }
    out.retain(|e| !(e.show.is_empty() && e.hide.is_empty() && e.light.is_empty() && e.unlight.is_empty()));
    out
}

/// The areas of a level with the light the running events give and take.
pub fn areas<'a>(all: &'a [EnvZone], events: &[LevelEvent], running: impl Fn(&str) -> bool) -> Cow<'a, [EnvZone]> {
    let mut out = Cow::Borrowed(all);
    let on: Vec<&LevelEvent> = events.iter().filter(|e| running(&e.name)).collect();
    let changes = on.iter().flat_map(|e| &e.unlight).map(|a| (*a, false)).chain(on.iter().flat_map(|e| &e.light).map(|a| (*a, true)));
    for (area, lit) in changes {
        if out.get(area).is_some_and(|z| z.enabled != lit) {
            out.to_mut()[area].enabled = lit;
        }
    }
    out
}

/// A readable name for an event's id.
pub fn event_title(id: &str) -> String {
    const NAMES: &[(&str, &str)] = &[
        ("rainbow", "Days of Rainbow"),
        ("bloom", "Days of Bloom"),
        ("daysoffortune", "Days of Fortune"),
        ("daysoflove", "Days of Love"),
        ("daysofloveblizz", "Days of Love"),
        ("halloween", "Days of Mischief"),
        ("feast", "Days of Feast"),
        ("summer", "Days of Sunlight"),
        ("moonlight", "Days of Moonlight"),
        ("nature", "Days of Nature"),
        ("fashion", "Days of Style"),
        ("treasure", "Days of Treasure"),
        ("skyfest", "Sky Fest"),
        ("aurora", "AURORA"),
        ("music", "Music"),
        ("season", "Season"),
        ("quest", "Quest"),
        ("farmers", "Farmers' market"),
        ("spiritshopitem", "Spirit shop"),
        ("awardshow", "Award show"),
    ];
    let rest = id.strip_prefix("global_").unwrap_or(id);
    let mut words = rest.split('_').filter(|w| !w.is_empty());
    let Some(first) = words.next() else {
        return id.to_string();
    };
    let tail: Vec<&str> = words.collect();
    let head = match NAMES.iter().find(|(k, _)| *k == first) {
        Some((_, name)) => name.to_string(),
        None => {
            let mut c = first.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    };
    match (first, tail.as_slice()) {
        ("season", [n, more @ ..]) if n.chars().all(|c| c.is_ascii_digit()) => {
            let mut t = format!("Season {}", n.trim_start_matches('0'));
            if !more.is_empty() {
                t += &format!(": {}", more.join(" "));
            }
            t
        }
        (_, []) => head,
        _ => format!("{head}: {}", tail.join(" ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(class: &str, fields: &[(&str, Value)]) -> Object {
        Object { class: class.into(), fields: fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
    }

    /// An event that lights an area, brings one thing after a while, and takes another away.
    #[test]
    fn a_chain_is_followed_to_its_end() {
        let to = |n: u32| Value::Ref(n);
        let flag = |b: bool| Value::Raw(vec![b as u8]);
        let nodes = [
            node("ScheduledEvent", &[("name", Value::Str("feast".into())), ("onActive", to(1)), ("onInactive", to(7))]),
            node("Clump", &[("data", Value::Refs(vec![2, 3, 5]))]),
            node("EnvNode", &[]),
            node("Delay", &[("events", to(4))]),
            // Back to the beginning as well, which must not go on for ever.
            node("Clump", &[("data", Value::Refs(vec![6, 1]))]),
            node("Enable", &[("enable", flag(false)), ("objects", to(8))]),
            node("LevelMesh", &[("enabled", flag(false))]),
            node("LevelMesh", &[]),
            node("LevelMesh", &[]),
        ];
        let made = Made {
            objects: [(6, vec![0]), (7, vec![1]), (8, vec![2])].into(),
            areas: [(2, 0)].into(),
            off: [6].into(),
            ..Default::default()
        };
        let want = LevelEvent { name: "feast".into(), show: vec![0], hide: vec![1, 2], light: vec![0], unlight: vec![] };
        assert_eq!(resolve(&nodes, &made), [want]);
    }

    #[test]
    fn event_titles() {
        assert_eq!(event_title("global_rainbow"), "Days of Rainbow");
        assert_eq!(event_title("bloom_2022_wisteriafall_1"), "Days of Bloom: 2022 wisteriafall 1");
        assert_eq!(event_title("season_06_ever_started"), "Season 6: ever started");
        assert_eq!(event_title("sunset_village_fishing"), "Sunset: village fishing");
    }

    #[test]
    fn events_of_the_game_bring_their_things() {
        let Some(root) = crate::testing::game_root("events_of_the_game_bring_their_things") else { return };
        let install = crate::game::install::GameInstall::open(&root).expect("install opens");
        // Event maps come and go with the game's updates, so this asks for what they have in common.
        let (mut shown, mut lit) = (0, 0);
        for info in install.levels.iter().step_by(3) {
            let level = crate::game::level::Level::load(info).expect("loads");
            for e in &level.events {
                shown += e.show.iter().filter(|o| !level.objects[**o].enabled).count();
                lit += e.light.iter().filter(|a| !level.env_zones[**a].enabled).count();
            }
        }
        assert!(shown > 500 && lit > 5, "{shown} things and {lit} lights");
    }
}
