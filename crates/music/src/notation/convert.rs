//! From the notes of a sheet to the bars of a score.

use std::collections::BTreeMap;
use std::rc::Rc;

use super::pitch::{self, Clef, Pitch};
use super::rhythm::{Grid, Piece, split};
use super::{Base, DRUMS_4, DRUMS_8, Event, Head, Kind, MOST_BARS, Measure, Part, Score, Staff, Value};
use crate::instrument::{Written, written};
use crate::sheet::{BEAT, Sheet};

/// Middle C, where the right hand ends and the left begins.
const MIDDLE_C: i32 = 60;
/// A layer whose lowest note is this or higher stays in the right hand, one whose highest note is
/// [`LOW_PART`] or lower in the left: A3 and E4.
const HIGH_PART: i32 = 57;
const LOW_PART: i32 = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arrange {
    /// Everything with a pitch on one treble and one bass staff, for two hands.
    #[default]
    Hands,
    /// A staff for every layer, with the clef that suits it.
    Parts,
}

/// A layer to write.
#[derive(Clone, Debug, PartialEq)]
pub struct PartOf {
    pub layer: usize,
    pub name: String,
    /// Holding its key holds the note, so how long it was held is what is written.
    pub sustains: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub arrange: Arrange,
    pub parts: Vec<PartOf>,
}

impl Options {
    /// Every layer of a sheet, going by what is known of its instruments without an install.
    pub fn every(sheet: &Sheet, arrange: Arrange) -> Self {
        let part = |(i, l): (usize, &crate::sheet::Layer)| PartOf { layer: i, name: if l.name.is_empty() { l.instrument.clone() } else { l.name.clone() }, sustains: crate::instrument::holds(&l.instrument) };
        Self { arrange, parts: sheet.layers.iter().enumerate().map(part).collect() }
    }
}

/// What a note is on the page before it has a clef.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Sound {
    Pitch(Pitch),
    Drum { pos: i8, cross: bool },
}

/// Notes that start and end together.
#[derive(Clone, Debug)]
struct Chord {
    /// The layer it is from.
    from: usize,
    start: u32,
    end: u32,
    notes: Vec<Sound>,
}

impl Chord {
    fn height(&self) -> f32 {
        let of = |s: &Sound| match s {
            Sound::Pitch(p) => f32::from(p.midi),
            Sound::Drum { pos, .. } => f32::from(*pos),
        };
        self.notes.iter().map(of).sum::<f32>() / self.notes.len().max(1) as f32
    }
}

struct Layered {
    name: String,
    instrument: String,
    drums: Option<usize>,
    grid: Rc<Grid>,
    sustains: bool,
    /// Starting and ending where the grid puts the keys going down and up.
    chords: Vec<Chord>,
}

pub fn convert(sheet: &Sheet, options: &Options) -> Score {
    let beats = sheet.beats_per_bar.clamp(1, 12);
    let bar = BEAT * u32::from(beats);
    let tonic = sheet.tonic % 12;
    let most = bar * MOST_BARS as u32;
    let chosen: Vec<&PartOf> = options.parts.iter().filter(|p| p.layer < sheet.layers.len()).collect();
    let notes_of = |p: &PartOf| sheet.layers[p.layer].notes.iter().filter(move |n| n.start < most);
    // Layers that share a staff share a grid. A drum, or a layer on its own staff, has its own, so
    // that another's triplets do not bend its beats.
    let drums_of = |p: &PartOf| matches!(written(&sheet.layers[p.layer].instrument).0, Written::Drums(_));
    let shared = Rc::new(Grid::read(chosen.iter().filter(|p| !drums_of(p)).flat_map(|p| notes_of(p).map(|n| n.start))));
    let mut cut = chosen.iter().any(|p| sheet.layers[p.layer].notes.iter().any(|n| n.start >= most || p.sustains && n.end() > most));

    let mut layers = Vec::new();
    for part in &chosen {
        let layer = &sheet.layers[part.layer];
        let drums = match written(&layer.instrument).0 {
            Written::Drums(n) => Some(n),
            _ => None,
        };
        let grid = if drums.is_none() && options.arrange == Arrange::Hands { Rc::clone(&shared) } else { Rc::new(Grid::read(notes_of(part).map(|n| n.start))) };
        // Notes that fall on one point of the grid are one chord.
        let mut at: BTreeMap<u32, (u32, Vec<Sound>)> = BTreeMap::new();
        for n in notes_of(part) {
            let sound = match drums {
                Some(keys) => {
                    let key = usize::from(n.key);
                    let pos = if keys == 4 { DRUMS_4.get(key) } else { DRUMS_8.get(key) };
                    let Some(&pos) = pos else { continue };
                    Sound::Drum { pos, cross: layer.instrument == "Cymbals" }
                }
                None => match pitch::sounding(&layer.instrument, usize::from(n.key), tonic) {
                    Some(midi) => Sound::Pitch(pitch::spell(midi, tonic)),
                    None => continue,
                },
            };
            let start = grid.start(n.start).min(most - super::rhythm::FINE);
            let e = at.entry(start).or_insert((start, Vec::new()));
            e.0 = e.0.max(grid.end(n.end().min(most), start));
            if !e.1.contains(&sound) {
                e.1.push(sound);
            }
        }
        let chords: Vec<Chord> = at.into_iter().map(|(start, (held, notes))| Chord { from: part.layer, start, end: held.min(most), notes }).collect();
        layers.push(Layered { name: part.name.clone(), instrument: layer.instrument.clone(), drums, grid, sustains: part.sustains && drums.is_none(), chords });
    }

    // How long each chord is written goes by the next one of the same layer on the same staff, so
    // the hands are shared out first.
    let mut hands_of: Vec<[Vec<Chord>; 2]> = layers
        .iter()
        .map(|l| {
            let (mut upper, mut lower) = (Vec::new(), Vec::new());
            match l.drums {
                None if options.arrange == Arrange::Hands => hands(&l.chords, &mut upper, &mut lower),
                _ => upper = l.chords.clone(),
            }
            [upper, lower].map(|chords| lengths(chords, bar, most, l.sustains))
        })
        .collect();
    if options.arrange == Arrange::Hands {
        balance(&mut hands_of, &layers);
    }
    let last = hands_of.iter().flatten().flatten().map(|c| c.end).max().unwrap_or(0);

    let bars = (last.div_ceil(bar) as usize).clamp(1, MOST_BARS);
    cut |= (last.div_ceil(bar) as usize) > MOST_BARS;
    let write = |clefs: &[Clef], chords: Vec<Chord>, grid: &Grid| staff(clefs, chords, grid, bar, bars, beats);

    let mut parts = Vec::new();
    let mut legend = Vec::new();
    let pitched: Vec<&Layered> = layers.iter().filter(|l| l.drums.is_none()).collect();
    if options.arrange == Arrange::Hands && !pitched.is_empty() {
        let (mut upper, mut lower) = (Vec::new(), Vec::new());
        for (_, [right, left]) in layers.iter().zip(&hands_of).filter(|(l, _)| l.drums.is_none()) {
            upper.extend(right.iter().cloned());
            lower.extend(left.iter().cloned());
        }
        let name = if pitched.len() == 1 { pitched[0].name.clone() } else { "Piano".into() };
        let program = if pitched.len() == 1 { written(&pitched[0].instrument).1 } else { 0 };
        let staves = vec![write(&[Clef::Treble, Clef::TrebleUp, Clef::Bass], upper, &shared), write(&[Clef::Bass, Clef::BassDown, Clef::Treble], lower, &shared)];
        parts.push(Part { name, program, percussion: false, staves });
    }
    for (l, [own, _]) in layers.iter().zip(&hands_of) {
        if l.drums.is_none() && options.arrange == Arrange::Hands {
            continue;
        }
        let clefs: &[Clef] = if l.drums.is_some() { &[Clef::Percussion] } else { &[Clef::Treble, Clef::Bass, Clef::TrebleDown, Clef::TrebleUp, Clef::BassDown] };
        if let Some(n) = l.drums {
            let top = if n == 4 { "B2" } else { "B4" };
            let text = format!("{}: the pad's keys A1 to {top} stand from the bottom of the staff upwards.", l.name);
            if !legend.contains(&text) {
                legend.push(text);
            }
        }
        parts.push(Part { name: l.name.clone(), program: written(&l.instrument).1, percussion: l.drums.is_some(), staves: vec![write(clefs, own.clone(), &l.grid)] });
    }
    if parts.is_empty() {
        let staves = vec![write(&[Clef::Treble], Vec::new(), &shared), write(&[Clef::Bass], Vec::new(), &shared)];
        parts.push(Part { name: "Piano".into(), program: 0, percussion: false, staves });
    }

    let credits: Vec<String> = [("Music by", &sheet.author), ("arranged by", &sheet.arranger), ("sheet by", &sheet.transcriber)].into_iter().filter(|p| !p.1.trim().is_empty()).map(|(w, n)| format!("{w} {}", n.trim())).collect();
    Score {
        title: sheet.name.clone(),
        credits: credits.join(", "),
        bpm: sheet.bpm,
        fifths: pitch::fifths(tonic),
        beats,
        bars,
        parts,
        legend: (!legend.is_empty()).then(|| legend.join(" ")),
        cut,
    }
}

/// Ends the chords of one layer on one staff as they are written.
fn lengths(mut chords: Vec<Chord>, bar: u32, most: u32, sustains: bool) -> Vec<Chord> {
    for i in 0..chords.len() {
        let next = chords.get(i + 1).map(|c| c.start);
        let c = &mut chords[i];
        c.end = length(c.end, next, (c.start / bar + 1) * bar, sustains).min(most);
    }
    chords
}

/// Where a chord ends on paper.
fn length(held: u32, next: Option<u32>, bar_end: u32, sustains: bool) -> u32 {
    let next = next.unwrap_or(u32::MAX);
    if sustains {
        // A small gap or overlap is how legato is played, not a rest or a second voice.
        if next != u32::MAX && held.abs_diff(next) <= BEAT / 4 { next } else { held }
    } else {
        // A plucked or struck note rings until the next one, however briefly the key was down. It
        // is written up to the next note or the end of its bar, further only if it was held on.
        let reach = if held > bar_end { held.div_ceil(BEAT) * BEAT } else { bar_end };
        next.min(reach)
    }
}

/// Where every layer fell to one hand, the lowest of them goes to the other, rather than leaving
/// its staff empty. That staff can take the other clef.
fn balance(hands_of: &mut [[Vec<Chord>; 2]], layers: &[Layered]) {
    let pitched: Vec<usize> = (0..layers.len()).filter(|&i| layers[i].drums.is_none() && hands_of[i].iter().any(|h| !h.is_empty())).collect();
    for (full, empty) in [(0, 1), (1, 0)] {
        if pitched.len() < 2 || pitched.iter().any(|&i| !hands_of[i][empty].is_empty()) {
            continue;
        }
        let height = |i: usize| hands_of[i][full].iter().map(Chord::height).sum::<f32>() / hands_of[i][full].len().max(1) as f32;
        let mut by_height = pitched.clone();
        by_height.sort_by(|&a, &b| height(a).total_cmp(&height(b)));
        let (low, high) = (by_height[0], by_height[by_height.len() - 1]);
        // Layers in the same register stay together.
        if height(high) - height(low) >= 5.0 {
            let moved = if full == 0 { low } else { high };
            hands_of[moved].swap(full, empty);
        }
    }
}

/// Shares a layer between the hands.
fn hands(chords: &[Chord], upper: &mut Vec<Chord>, lower: &mut Vec<Chord>) {
    let midis = || chords.iter().flat_map(|c| &c.notes).filter_map(|s| if let Sound::Pitch(p) = s { Some(i32::from(p.midi)) } else { None });
    let (Some(low), Some(high)) = (midis().min(), midis().max()) else { return };
    let whole = if low >= HIGH_PART { Some(true) } else if high <= LOW_PART { Some(false) } else { None };
    for c in chords {
        let right = |s: &Sound| whole.unwrap_or_else(|| matches!(s, Sound::Pitch(p) if i32::from(p.midi) >= MIDDLE_C));
        for (to, side) in [(&mut *upper, true), (&mut *lower, false)] {
            let notes: Vec<Sound> = c.notes.iter().copied().filter(|s| right(s) == side).collect();
            if !notes.is_empty() {
                to.push(Chord { notes, ..*c });
            }
        }
    }
}

/// Gives every chord one of two voices.
///
/// Where several layers share a staff, the highest layer is one voice and the others together are
/// the other, so that each voice is a line that can be followed; a note ends where its voice goes
/// on. A single layer gets two voices only where a note is held while others start.
fn voices(mut chords: Vec<Chord>) -> [Vec<Chord>; 2] {
    chords.sort_by_key(|c| (c.start, c.from, c.end));
    let mut heights: BTreeMap<usize, (f32, u32)> = BTreeMap::new();
    for c in &chords {
        let h = heights.entry(c.from).or_default();
        *h = (h.0 + c.height(), h.1 + 1);
    }
    if heights.len() > 1 {
        let mean = |h: &(f32, u32)| h.0 / h.1 as f32;
        let top = heights.iter().max_by(|a, b| mean(a.1).total_cmp(&mean(b.1))).map(|a| *a.0);
        let mut out: [Vec<Chord>; 2] = [Vec::new(), Vec::new()];
        for c in chords {
            let v = &mut out[usize::from(Some(c.from) != top)];
            match v.last_mut() {
                Some(last) if last.start == c.start => join(last, c),
                last => {
                    if let Some(last) = last {
                        last.end = last.end.min(c.start);
                    }
                    v.push(c);
                }
            }
        }
        return out;
    }

    let starts: Vec<u32> = {
        let mut s: Vec<u32> = chords.iter().map(|c| c.start).collect();
        s.dedup();
        s
    };
    let mut out: [Vec<Chord>; 2] = [Vec::new(), Vec::new()];
    let mut i = 0;
    for (n, &start) in starts.iter().enumerate() {
        let next = starts.get(n + 1).copied().unwrap_or(u32::MAX);
        // Those over before anything else happens belong together, as do those held past it.
        let mut short: Option<Chord> = None;
        let mut long: Option<Chord> = None;
        while i < chords.len() && chords[i].start == start {
            let c = chords[i].clone();
            i += 1;
            let into = if c.end > next { &mut long } else { &mut short };
            match into {
                Some(o) => join(o, c),
                None => *into = Some(c),
            }
        }
        for c in [long, short].into_iter().flatten() {
            let free = |v: &Vec<Chord>| v.last().is_none_or(|l| l.end <= c.start);
            if let Some(v) = out.iter_mut().find(|v| free(v)) {
                v.push(c);
                continue;
            }
            // Both are busy: the one that would be done soonest gives way.
            let v = if out[0].last().map_or(0, |l| l.end) <= out[1].last().map_or(0, |l| l.end) { &mut out[0] } else { &mut out[1] };
            if let Some(last) = v.last_mut() {
                if last.start < c.start {
                    last.end = c.start;
                    v.push(c);
                } else {
                    join(last, c);
                }
            }
        }
    }
    out
}

/// Makes one chord of two that start together, as long as the longer.
fn join(to: &mut Chord, c: Chord) {
    to.end = to.end.max(c.end);
    for s in c.notes {
        if !to.notes.contains(&s) {
            to.notes.push(s);
        }
    }
}

fn staff(clefs: &[Clef], chords: Vec<Chord>, grid: &Grid, bar: u32, bars: usize, beats: u8) -> Staff {
    let pitches: Vec<Pitch> = chords.iter().flat_map(|c| &c.notes).filter_map(|s| if let Sound::Pitch(p) = s { Some(*p) } else { None }).collect();
    let clef = Clef::best(clefs, &pitches);
    let voices = voices(chords);
    let mut measures = Vec::with_capacity(bars);
    let mut from = [0usize; 2];
    for n in 0..bars {
        let at = n as u32 * bar;
        let mut here: Vec<(f32, Vec<&Chord>)> = Vec::new();
        for (v, chords) in voices.iter().enumerate() {
            while chords.get(from[v]).is_some_and(|c| c.end <= at) {
                from[v] += 1;
            }
            let inside: Vec<&Chord> = chords[from[v]..].iter().take_while(|c| c.start < at + bar).collect();
            if !inside.is_empty() {
                let height = inside.iter().map(|c| c.height()).sum::<f32>() / inside.len() as f32;
                here.push((height, inside));
            }
        }
        // Two that move as one are written as one.
        let together: Vec<Chord>;
        if let [(_, a), (_, b)] = here.as_slice()
            && a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| (a.start, a.end) == (b.start, b.end))
        {
            together = a
                .iter()
                .zip(b)
                .map(|(a, b)| {
                    let mut c = (*a).clone();
                    join(&mut c, (*b).clone());
                    c
                })
                .collect();
            here = vec![(0.0, together.iter().collect())];
        }
        // The higher of two is the first.
        here.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out: Vec<Vec<Event>> = here.iter().enumerate().map(|(v, h)| fill(&h.1, clef, grid, at, bar, beats, v == 0)).collect();
        if out.is_empty() {
            out.push(vec![Event { start: 0, len: bar, value: Value { base: Base::Whole, dots: 0, triplet: false }, kind: Kind::BarRest, beam: 0 }]);
        }
        for v in &mut out {
            beam(v, beats);
        }
        measures.push(Measure { voices: out });
    }
    Staff { clef, measures }
}

/// One voice of one bar: its chords cut into values, with rests between.
fn fill(chords: &[&Chord], clef: Clef, grid: &Grid, at: u32, bar: u32, beats: u8, first: bool) -> Vec<Event> {
    let mut out = Vec::new();
    let mut done = 0;
    let rest = |out: &mut Vec<Event>, from: u32, to: u32| {
        for Piece { start, len, value } in split(grid, at, from, to - from, beats, true) {
            out.push(Event { start, len, value, kind: if first { Kind::Rest } else { Kind::Space }, beam: 0 });
        }
    };
    for c in chords {
        let from = c.start.max(at) - at;
        let to = c.end.min(at + bar) - at;
        if to <= from || from < done {
            continue;
        }
        if from > done {
            rest(&mut out, done, from);
        }
        // A drum is struck once and not held: what would be tied to the stroke is rest.
        let drum = c.notes.iter().all(|s| matches!(s, Sound::Drum { .. }));
        if drum && c.start < at {
            rest(&mut out, done, to);
            done = to;
            continue;
        }
        let pieces = split(grid, at, from, to - from, beats, false);
        let count = pieces.len();
        let struck = if drum { 1 } else { count };
        for (i, Piece { start, len, value }) in pieces.into_iter().take(struck).enumerate() {
            let tie_in = i > 0 || c.start < at;
            let tie_out = i + 1 < count || c.end > at + bar;
            let mut heads: Vec<Head> = c
                .notes
                .iter()
                .map(|s| match *s {
                    Sound::Pitch(p) => Head { pos: clef.position(p).clamp(-60, 60) as i8, pitch: p, cross: false, tie_in, tie_out },
                    Sound::Drum { pos, cross } => Head { pos, pitch: Pitch::default(), cross, tie_in: false, tie_out: false },
                })
                .collect();
            heads.sort_by_key(|h| (h.pos, h.pitch.midi));
            out.push(Event { start, len, value, kind: Kind::Notes(heads), beam: 0 });
        }
        if drum && count > 1 {
            done = from + out.last().map_or(0, |e| e.len);
            rest(&mut out, done, to);
        }
        done = to;
    }
    if done < bar {
        rest(&mut out, done, bar);
    }
    out
}

/// Joins the flags of notes that fall in one beat; four plain eighths that fill a half of a bar of
/// two or four beats are joined too.
fn beam(voice: &mut [Event], beats: u8) {
    let flagged = |e: &Event| e.value.base.flags() > 0 && !e.heads().is_empty();
    let plain_half = |from: u32| {
        let inside: Vec<&Event> = voice.iter().filter(|e| e.start >= from && e.start < from + BEAT * 2).collect();
        inside.len() == 4 && inside.iter().all(|e| flagged(e) && e.value == Value { base: Base::Eighth, dots: 0, triplet: false })
    };
    let halves: Vec<u32> = if beats == 4 || beats == 2 { (0..u32::from(beats) / 2).map(|h| h * BEAT * 2).filter(|&h| plain_half(h)).collect() } else { Vec::new() };
    let group = |e: &Event| halves.iter().find(|&&h| e.start >= h && e.start < h + BEAT * 2).map_or(e.start / BEAT * BEAT, |&h| h);
    let keys: Vec<Option<u32>> = voice.iter().map(|e| flagged(e).then(|| group(e))).collect();
    let mut number = 0;
    let mut i = 0;
    while i < voice.len() {
        let mut j = i + 1;
        while keys[i].is_some() && j < voice.len() && keys[j] == keys[i] {
            j += 1;
        }
        if j - i > 1 {
            number += 1;
            for e in &mut voice[i..j] {
                e.beam = number;
            }
        }
        i = j;
    }
}
