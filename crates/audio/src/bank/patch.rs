//! What an instrument's event does with a note.
//!
//! Each instrument of the game is one event with a parameter `menuPitch`. The parameter's layout
//! says which sound covers which range, a stepped curve on it bends the pitch for the notes in
//! between, and another makes ranges louder or softer. `PlayCount` fades a note that is struck
//! again, `musickey` retunes the few instruments that are recorded in three keys, and an
//! envelope on the event's main bus says how a note starts and how it ends when it is let go.
//! `docs/instruments.md` has the byte layout and how it was found.

use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::io::Cursor;

use super::index::{AudioIndex, BankPart};
use super::riff::{self, Chunk};
use super::strings::Guid;
use super::le;

/// The banks with events are a few megabytes; more than this is not one of the game's.
const MAX_BANK: u64 = 256 << 20;
/// Most entries taken from one list.
const MAX_LIST: usize = 4096;
/// One step of FMOD's pitch automation is this many semitones.
const PITCH_SPAN: f32 = 24.0;

/// A curve of straight pieces, constant beyond its ends. Two points can share an x: a step.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curve(pub Vec<[f32; 2]>);

impl Curve {
    pub fn at(&self, x: f32) -> f32 {
        let Some(first) = self.0.first() else { return 0.0 };
        if x < first[0] {
            return first[1];
        }
        // The last point at or before x, so that a step takes its new value at once.
        let i = self.0.iter().rposition(|p| p[0] <= x).unwrap_or(0);
        let a = self.0[i];
        let Some(b) = self.0.get(i + 1) else { return a[1] };
        let t = (x - a[0]) / (b[0] - a[0]).max(1e-9);
        a[1] + (b[1] - a[1]) * t.clamp(0.0, 1.0)
    }
}

/// How a note starts and ends. Seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Envelope {
    pub attack: f32,
    pub release: f32,
    /// -1 to 1: below 0 most of the release happens early.
    pub bend: f32,
}

/// One of the recordings a zone chooses from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Take {
    /// Index into [`AudioIndex::sounds`].
    pub sound: usize,
    pub gain_db: f32,
}

/// A range of `menuPitch` and what sounds in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub from: f32,
    pub to: f32,
    /// The game picks one at random when there are several.
    pub takes: Vec<Take>,
    /// The zone's own gain with that of its track and of the event's main bus.
    pub gain_db: f32,
    /// Semitones.
    pub tune: f32,
    /// Goes round for as long as the note is held.
    pub looped: bool,
    track: Guid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Of {
    Pitch,
    Key,
    Count,
}

#[derive(Clone, Debug, PartialEq)]
struct Control {
    of: Of,
    /// Bends the pitch instead of the volume.
    tunes: bool,
    /// Only for this track; `None` for the whole event.
    track: Option<Guid>,
    curve: Curve,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Patch {
    pub zones: Vec<Zone>,
    pub envelope: Envelope,
    controls: Vec<Control>,
}

/// One sound of a note, ready to be played.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit<'a> {
    pub takes: &'a [Take],
    pub gain_db: f32,
    pub semitones: f32,
    pub looped: bool,
}

impl Patch {
    /// What sounds for `pitch` (the game's `menuPitch`) in a musical key (0 is C). Usually one
    /// sound; the light guitar adds its plucking noise as a second.
    pub fn hits(&self, pitch: f32, key: f32) -> impl Iterator<Item = Hit<'_>> {
        self.zones.iter().filter(move |z| pitch >= z.from && pitch < z.to).map(move |z| {
            let sum = |tunes: bool| -> f32 {
                let mine = |c: &&Control| c.tunes == tunes && c.track.is_none_or(|t| t == z.track);
                self.controls.iter().filter(mine).map(|c| match c.of {
                    Of::Pitch => c.curve.at(pitch),
                    Of::Key => c.curve.at(key),
                    Of::Count => 0.0,
                }).sum()
            };
            Hit { takes: &z.takes, gain_db: z.gain_db + sum(false), semitones: z.tune + sum(true) * PITCH_SPAN, looped: z.looped }
        })
    }

    /// Gain in dB of a note after it was struck again, `count` 1 for the newest.
    pub fn fade(&self, count: f32) -> f32 {
        self.controls.iter().filter(|c| c.of == Of::Count && !c.tunes).map(|c| c.curve.at(count)).fold(0.0, f32::min)
    }

    /// The highest `menuPitch` with a sound.
    pub fn top(&self) -> f32 {
        self.zones.iter().map(|z| z.to).fold(0.0, f32::max)
    }
}

/// Reads the named events. One that is missing, or has no pitches, is left out.
pub fn read(index: &AudioIndex, events: &[String]) -> Result<HashMap<String, Patch>> {
    let mut out = HashMap::new();
    let mut by_bank: HashMap<usize, Vec<(String, Guid)>> = HashMap::new();
    for name in events {
        let Some(i) = index.events.iter().position(|e| e.eq_ignore_ascii_case(name)) else { continue };
        let Some(id) = index.event_ids.get(i) else { continue };
        // An event lives in the bank of the sounds it plays.
        let mut banks: Vec<usize> = index.sounds.iter().filter(|s| s.events.contains(&(i as u32))).map(|s| s.group).collect();
        banks.sort_unstable();
        banks.dedup();
        for b in banks {
            by_bank.entry(b).or_default().push((name.clone(), *id));
        }
    }
    for (group, wanted) in by_bank {
        let Some(file) = index.groups.get(group).and_then(|g| g.files.iter().find(|f| f.part == BankPart::Metadata)) else { continue };
        if file.size > MAX_BANK {
            bail!("{} is too large", file.path.display());
        }
        let bytes = data::files::read(&file.path).with_context(|| format!("opening {}", file.path.display()))?;
        let bank = Objects::read(&bytes)?;
        for (name, id) in wanted {
            if let Some(p) = bank.patch(id, &index.waveforms)
                && !p.zones.is_empty()
            {
                out.insert(name, p);
            }
        }
    }
    Ok(out)
}

/// An object of a bank: its list's form and its leaves by id.
struct Object<'a> {
    form: [u8; 4],
    leaves: Vec<([u8; 4], &'a [u8])>,
}

impl<'a> Object<'a> {
    fn leaf(&self, id: &[u8; 4]) -> Option<&'a [u8]> {
        self.leaves.iter().find(|(i, _)| i == id).map(|(_, b)| *b)
    }
}

/// The objects an instrument's event is made of.
struct Objects<'a> {
    all: HashMap<Guid, Object<'a>>,
    curves: HashMap<Guid, &'a [u8]>,
    /// (owner, bytes after the owner) of every modulator.
    modulators: Vec<(Guid, &'a [u8])>,
}

/// FMOD's lists: the count doubled plus one, then the size of an element unless it is empty.
/// Returns the elements and where the list ends.
fn list(b: &[u8], at: usize) -> Option<(Vec<&[u8]>, usize)> {
    let n = usize::from(le::u16(b, at)?) >> 1;
    if n == 0 {
        return Some((Vec::new(), at + 2));
    }
    let size = usize::from(le::u16(b, at + 2)?);
    let end = at + 4 + n.checked_mul(size)?;
    let body = b.get(at + 4..end)?;
    if size == 0 || n > MAX_LIST {
        return None;
    }
    Some((body.chunks_exact(size).collect(), end))
}

fn guids(b: &[u8], at: usize) -> Option<Vec<Guid>> {
    Some(list(b, at)?.0.into_iter().filter_map(Guid::from_slice).collect())
}

/// A finite number, or 0.
fn num(b: &[u8], at: usize) -> f32 {
    le::u32(b, at).map(f32::from_bits).filter(|v| v.is_finite()).unwrap_or(0.0)
}

impl<'a> Objects<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self> {
        let root = riff::read_tree(&mut Cursor::new(bytes), Some(b"FEV "))?;
        let mut out = Self { all: HashMap::new(), curves: HashMap::new(), modulators: Vec::new() };
        out.collect(&root, bytes);
        Ok(out)
    }

    fn collect(&mut self, c: &Chunk, bytes: &'a [u8]) {
        let of = |c: &Chunk| bytes.get(c.offset as usize..c.end() as usize).unwrap_or(&[]);
        match &c.kind() {
            b"CURV" => {
                if let Some(g) = Guid::from_slice(of(c)) {
                    self.curves.insert(g, of(c));
                }
                return;
            }
            b"MODU" => {
                if let Some(b) = c.leaves().first().map(|l| of(l))
                    && let Some(owner) = b.get(18..).and_then(Guid::from_slice)
                {
                    self.modulators.push((owner, &b[34..]));
                }
                return;
            }
            f @ (b"EVNT" | b"PMLO" | b"PARM" | b"WAIT" | b"MUIT" | b"SLNI" | b"GBUS" | b"MBUS") => {
                let leaves: Vec<([u8; 4], &[u8])> = c.leaves().iter().map(|l| (l.id, of(l))).collect();
                if let Some(g) = leaves.first().and_then(|(_, b)| Guid::from_slice(b)) {
                    self.all.insert(g, Object { form: *f, leaves });
                }
                return;
            }
            _ => {}
        }
        for child in &c.children {
            self.collect(child, bytes);
        }
    }

    fn get(&self, g: Guid, form: &[u8; 4]) -> Option<&Object<'a>> {
        self.all.get(&g).filter(|o| &o.form == form)
    }

    /// The fader of a bus, in dB. A fader that is moved by curves stands where they say: what
    /// is stored for it is only where it stood when the sound was last edited.
    fn fader(&self, bus: Guid) -> f32 {
        if self.moved(bus).iter().any(|(_, tunes)| !tunes) {
            return 0.0;
        }
        let Some(b) = self.all.get(&bus).and_then(|o| o.leaf(b"BUS ")) else { return 0.0 };
        // The effects before and after the fader come first.
        let end = list(b, 8).and_then(|(_, end)| Some(list(b, end)?.1));
        end.map_or(0.0, |e| num(b, e + 2))
    }

    /// What a bus lets a curve move: (the curve, whether it is the pitch).
    fn moved(&self, bus: Guid) -> Vec<(Guid, bool)> {
        let Some(o) = self.all.get(&bus) else { return Vec::new() };
        let mut out: Vec<(Guid, bool)> = Vec::new();
        for (_, p) in o.leaves.iter().filter(|(id, _)| id == b"PROP") {
            let tunes = match le::u32(p, 0) {
                Some(0) => false,
                Some(1) => true,
                _ => continue,
            };
            out.extend(guids(p, 24).unwrap_or_default().into_iter().map(|g| (g, tunes)));
        }
        out
    }

    fn patch(&self, event: Guid, waveforms: &HashMap<Guid, usize>) -> Option<Patch> {
        let e = self.get(event, b"EVNT")?.leaf(b"EVTB")?;
        let main = Guid::from_slice(e.get(64..)?)?;
        let mut out = Patch { envelope: self.envelope(main), ..Patch::default() };
        // The event names its parameters and tracks in lists after a few settings. Their place
        // depends on those, so they are known by what they point at.
        let refs = |form: &[u8; 4]| -> Vec<Guid> {
            let mut v = Vec::new();
            for at in 80..e.len().saturating_sub(15) {
                if let Some(g) = Guid::from_slice(&e[at..])
                    && self.get(g, form).is_some()
                    && !v.contains(&g)
                {
                    v.push(g);
                }
            }
            v
        };
        let mut moved: HashMap<Guid, (Option<Guid>, bool)> = self.moved(main).into_iter().map(|(g, t)| (g, (None, t))).collect();
        for track in refs(b"GBUS") {
            moved.extend(self.moved(track).into_iter().map(|(g, t)| (g, (Some(track), t))));
        }
        for layout in refs(b"PMLO") {
            let Some(o) = self.get(layout, b"PMLO") else { continue };
            let Some(b) = o.leaf(b"PMLB") else { continue };
            let name = b.get(16..).and_then(Guid::from_slice).and_then(|g| self.name(g)).unwrap_or_default();
            let of = match name.to_ascii_lowercase().as_str() {
                "menupitch" => Of::Pitch,
                "musickey" => Of::Key,
                "playcount" => Of::Count,
                _ => continue,
            };
            for g in o.leaf(b"CTRO").and_then(|c| guids(c, 0)).unwrap_or_default() {
                if let (Some(&(track, tunes)), Some(curve)) = (moved.get(&g), self.curve(g)) {
                    out.controls.push(Control { of, tunes, track, curve });
                }
            }
            if of == Of::Pitch {
                out.zones = guids(b, 32)?.into_iter().filter_map(|g| self.zone(g, main, waveforms)).collect();
            }
        }
        out.zones.sort_by(|a, b| a.from.total_cmp(&b.from));
        Some(out)
    }

    fn name(&self, parameter: Guid) -> Option<String> {
        let b = self.get(parameter, b"PARM")?.leaf(b"PRMB")?;
        let n = usize::from(le::u16(b, 24)?);
        Some(String::from_utf8_lossy(b.get(26..26 + n)?).into_owned())
    }

    fn curve(&self, g: Guid) -> Option<Curve> {
        let (points, _) = list(self.curves.get(&g)?, 32)?;
        Some(Curve(points.iter().map(|p| [num(p, 0), num(p, 4)]).collect()))
    }

    fn envelope(&self, bus: Guid) -> Envelope {
        // Property 0 is the volume, modulator kind 0 the envelope.
        let m = self.modulators.iter().find(|(o, b)| *o == bus && le::u32(b, 0) == Some(0) && le::u32(b, 4) == Some(0) && b.len() >= 52);
        let Some((_, b)) = m else { return Envelope::default() };
        // Milliseconds; nothing in the game's instruments is longer than half a minute.
        let secs = |at: usize| (num(b, at) / 1000.0).clamp(0.0, 30.0);
        Envelope { attack: secs(24), release: secs(36), bend: num(b, 48).clamp(-1.0, 1.0) }
    }

    fn zone(&self, g: Guid, main: Guid, waveforms: &HashMap<Guid, usize>) -> Option<Zone> {
        let o = self.all.get(&g)?;
        let inst = o.leaf(b"INST")?;
        let mut takes = Vec::new();
        match &o.form {
            b"WAIT" => takes.extend(self.take(o, 0.0, waveforms)),
            b"MUIT" => {
                let (mut quiet, mut all) = (0.0, 0.0);
                for e in list(o.leaf(b"PLST")?, 8)?.0 {
                    let weight = num(e, 16);
                    all += weight;
                    match self.all.get(&Guid::from_slice(e)?) {
                        Some(c) if &c.form == b"WAIT" => takes.extend(self.take(c, num(c.leaf(b"INST")?, 16), waveforms)),
                        _ => quiet += weight,
                    }
                }
                // The guitar's fret noise: silence nine times in ten. A sheet should sound the
                // same each time, so such extras are left off.
                if quiet > all * 0.5 {
                    return None;
                }
            }
            _ => return None,
        }
        let track = Guid::from_slice(inst.get(86..)?)?;
        let end = inst.len();
        (!takes.is_empty() && end >= 110).then(|| Zone {
            from: num(inst, end - 8),
            to: num(inst, end - 4),
            takes,
            gain_db: num(inst, 16) + self.fader(track) + self.fader(main),
            tune: num(inst, 20),
            looped: le::u32(inst, 24) == Some(u32::MAX),
            track,
        })
    }

    fn take(&self, o: &Object, gain_db: f32, waveforms: &HashMap<Guid, usize>) -> Option<Take> {
        let wave = Guid::from_slice(o.leaf(b"WAIB")?.get(16..)?)?;
        Some(Take { sound: *waveforms.get(&wave)?, gain_db })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::riff::tests::{chunk, list as form};

    fn g(n: u8) -> Vec<u8> {
        vec![n; 16]
    }

    fn many(items: &[Vec<u8>]) -> Vec<u8> {
        let mut b = ((items.len() as u16) << 1 | 1).to_le_bytes().to_vec();
        if let Some(first) = items.first() {
            b.extend((first.len() as u16).to_le_bytes());
            b.extend(items.concat());
        }
        b
    }

    fn f(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    /// A bank with one event: two zones, a stepped pitch curve, a fade and an envelope.
    fn bank() -> Vec<u8> {
        let inst = |track: u8, gain: f32, looped: bool, from: f32, to: f32| {
            let mut b = [g(0), f(&[gain, 0.0]), if looped { vec![255; 4] } else { vec![0; 4] }].concat();
            b.resize(86, 0);
            b.extend(g(track));
            b.resize(154, 0);
            b.extend(f(&[from, to]));
            b
        };
        let wait = |id: u8, wave: u8, i: Vec<u8>| form(b"LIST", b"WAIT", &[chunk(b"WAIB", &[g(id), g(wave)].concat()), chunk(b"INST", &i)]);
        let bus = |kind: &[u8; 4], leaf: &[u8; 4], id: u8, db: f32, props: &[Vec<u8>]| {
            let body = [vec![0; 8], many(&[]), many(&[g(99)]), vec![8, 0], f(&[db, 0.0])].concat();
            let mut kids = vec![chunk(leaf, &[g(id), vec![0; 26]].concat()), chunk(b"BUS ", &body)];
            kids.push(form(b"LIST", b"PRPS", &props.iter().map(|p| chunk(b"PROP", p)).collect::<Vec<_>>()));
            form(b"LIST", kind, &kids)
        };
        let prop = |index: u32, curve: u8| [index.to_le_bytes().to_vec(), vec![0; 20], many(&[g(curve)]), many(&[])].concat();
        let curve = |id: u8, pts: &[[f32; 2]]| {
            let pts: Vec<Vec<u8>> = pts.iter().map(|p| f(&[p[0], p[1], 0.0, 0.0])).collect();
            form(b"LIST", b"CRVS", &[chunk(b"CURV", &[g(id), g(id), many(&pts)].concat())])
        };
        let parameter = |id: u8, name: &str| {
            let b = [g(id), vec![0; 8], (name.len() as u16).to_le_bytes().to_vec(), name.as_bytes().to_vec(), f(&[0.0, 60.0])].concat();
            form(b"LIST", b"PARM", &[chunk(b"PRMB", &b)])
        };
        let layout = |id: u8, par: u8, zones: &[Vec<u8>], ctl: &[Vec<u8>]| form(b"LIST", b"PMLO", &[chunk(b"PMLB", &[g(id), g(par), many(zones)].concat()), chunk(b"CTRO", &many(ctl))]);
        let env = [vec![44, 0], g(70), g(3), vec![0; 8], 1u32.to_le_bytes().to_vec(), f(&[-80.0, 0.0, 0.0, 15.0, 0.0, 0.0, 2000.0, 0.0, 0.0, -0.3, -80.0])].concat();
        let event = [g(1), g(0), g(2), vec![0; 16], g(3), vec![0; 13], many(&[g(20), g(21)]), many(&[g(4)])].concat();
        form(b"RIFF", b"FEV ", &[form(b"LIST", b"PROJ", &[
            form(b"LIST", b"EVNT", &[chunk(b"EVTB", &event)]),
            layout(20, 30, &[g(10), g(11)], &[g(40)]),
            layout(21, 31, &[], &[g(41)]),
            parameter(30, "menuPitch"),
            parameter(31, "PlayCount"),
            wait(10, 50, inst(4, -1.0, false, 0.0, 1.9)),
            wait(11, 51, inst(4, 2.0, true, 1.9, 3.9)),
            bus(b"MBUS", b"MBSB", 3, -3.0, &[prop(1, 40)]),
            bus(b"GBUS", b"GBSB", 4, -4.0, &[prop(0, 41)]),
            curve(40, &[[0.9, 0.0], [0.9, 1.0 / 24.0], [1.9, 1.0 / 24.0], [1.9, 0.0]]),
            curve(41, &[[1.0, 0.0], [2.0, -6.0]]),
            form(b"LIST", b"MODU", &[chunk(b"MODB", &env)]),
        ])])
    }

    #[test]
    fn an_event_becomes_a_patch() {
        let bytes = bank();
        let waves = HashMap::from([(Guid([50; 16]), 7), (Guid([51; 16]), 8)]);
        let p = Objects::read(&bytes).unwrap().patch(Guid([1; 16]), &waves).unwrap();
        let hit = |x: f32| p.hits(x, 0.0).map(|h| (h.takes[0].sound, h.gain_db, h.semitones.round(), h.looped)).collect::<Vec<_>>();
        assert_eq!(hit(0.0), [(7, -4.0, 0.0, false)], "zone and main bus add up; the track's fader is driven by its curve");
        assert_eq!(hit(1.0), [(7, -4.0, 1.0, false)], "bent a semitone up");
        assert_eq!(hit(2.0), [(8, -1.0, 0.0, true)]);
        assert!(hit(5.0).is_empty());
        assert_eq!((p.fade(1.0), p.fade(1.5), p.fade(9.0)), (0.0, -3.0, -6.0));
        assert_eq!(p.envelope, Envelope { attack: 0.015, release: 2.0, bend: -0.3 });
    }

    #[test]
    fn damaged_banks_do_not_panic() {
        let good = bank();
        let waves = HashMap::from([(Guid([50; 16]), 7), (Guid([51; 16]), 8)]);
        let mut seed = 7u32;
        for n in 0..3000 {
            let mut d = good.clone();
            for _ in 0..1 + n % 5 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = (seed as usize >> 4) % d.len();
                d[i] = (seed >> 24) as u8;
            }
            if n % 40 == 0 {
                d.truncate((seed as usize >> 8) % d.len());
            }
            if let Ok(o) = Objects::read(&d)
                && let Some(p) = o.patch(Guid([1; 16]), &waves)
            {
                let _ = p.hits(1.0, 3.0).count();
            }
        }
    }

    #[test]
    fn curves_step_and_slope() {
        let c = Curve(vec![[1.0, 0.0], [1.0, 2.0], [3.0, 4.0]]);
        assert_eq!([0.0, 1.0, 2.0, 3.0, 9.0].map(|x| c.at(x)), [0.0, 2.0, 3.0, 4.0, 4.0]);
        assert_eq!(Curve::default().at(1.0), 0.0);
    }
}
