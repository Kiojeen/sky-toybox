//! The staves of one system: clefs and signatures, the notes of every bar with their stems, beams
//! and ties, and the lines that hold the staves together.

use super::spacing::Bar;
use super::{Align, Item, LINE, Shape, System, bounds};
use super::super::glyph::{self, Glyph};
use super::super::pitch::{self, Clef};
use super::super::{Base, Event, Head, Kind, Measure, Part, Score, Staff};

const STEM: f32 = 0.13;
/// Length of a stem, from the head at its far end.
const STEM_LONG: f32 = 3.5;
const BEAM: f32 = 0.5;
/// From one beam to the next.
const BEAM_STEP: f32 = 0.75;

fn head_width(base: Base) -> f32 {
    if base == Base::Whole { glyph::HEAD_WHOLE.wide() } else { glyph::HEAD_BLACK.wide() }
}

fn y_of(pos: i8) -> f32 {
    f32::from(pos) * -0.5
}

/// What has to be known of a bar before it can be drawn or measured.
pub(super) struct Prepared {
    /// Whether the stem of each event of each voice goes up.
    up: Vec<Vec<bool>>,
    /// The accidental of each head.
    signs: Vec<Vec<Vec<Option<i8>>>>,
    /// How far each event stands to the right of its column, to miss the other voice.
    aside: Vec<Vec<f32>>,
}

impl Prepared {
    pub fn new(measure: &Measure, fifths: i8) -> Self {
        let two = measure.voices.len() > 1;
        let up = measure
            .voices
            .iter()
            .enumerate()
            .map(|(v, events)| {
                let towards = |heads: &mut dyn Iterator<Item = &Head>| {
                    let (low, high) = heads.fold((0i8, 0i8), |(l, h), x| (l.min(x.pos), h.max(x.pos)));
                    // Away from the note that is farthest from the middle line; down on a tie.
                    if two { v == 0 } else { i16::from(high) < -i16::from(low) }
                };
                events.iter().map(|e| if e.beam == 0 { towards(&mut e.heads().iter()) } else { towards(&mut events.iter().filter(|o| o.beam == e.beam).flat_map(Event::heads)) }).collect()
            })
            .collect::<Vec<Vec<bool>>>();

        // An accidental holds for its line or space until the end of the bar.
        let mut signs: Vec<Vec<Vec<Option<i8>>>> = measure.voices.iter().map(|v| v.iter().map(|e| vec![None; e.heads().len()]).collect()).collect();
        let mut order: Vec<(u32, usize, usize)> = measure.voices.iter().enumerate().flat_map(|(v, es)| es.iter().enumerate().map(move |(i, e)| (e.start, v, i))).collect();
        order.sort_unstable();
        let mut held: Vec<(i8, i8)> = Vec::new();
        for (_, v, i) in order {
            for (h, head) in measure.voices[v][i].heads().iter().enumerate() {
                if head.pitch.midi == 0 {
                    continue;
                }
                let now = held.iter().rev().find(|a| a.0 == head.pos).map_or_else(|| pitch::signature(fifths, head.pitch.step), |a| a.1);
                if now != head.pitch.alter && !head.tie_in {
                    signs[v][i][h] = Some(head.pitch.alter);
                    held.push((head.pos, head.pitch.alter));
                }
            }
        }

        let mut aside: Vec<Vec<f32>> = measure.voices.iter().map(|v| vec![0.0; v.len()]).collect();
        if let [first, second] = measure.voices.as_slice() {
            for (j, b) in second.iter().enumerate() {
                let close = first.iter().any(|a| a.start == b.start && a.heads().iter().any(|x| b.heads().iter().any(|y| x.pos.abs_diff(y.pos) < 2 && !(x.pos == y.pos && a.value == b.value))));
                if close {
                    aside[1][j] = head_width(b.value.base) + 0.1;
                }
            }
        }
        Self { up, signs, aside }
    }
}

/// For each head, how far it stands from the column: of two that are a step apart one is on the
/// other side of the stem.
fn sides(heads: &[Head], up: bool, wide: f32) -> Vec<f32> {
    let mut out = vec![0.0; heads.len()];
    let order: Vec<usize> = if up { (0..heads.len()).collect() } else { (0..heads.len()).rev().collect() };
    let mut before: Option<(i8, bool)> = None;
    for i in order {
        let moved = before.is_some_and(|(pos, moved)| !moved && heads[i].pos.abs_diff(pos) < 2);
        if moved {
            out[i] = if up { wide - STEM } else { STEM - wide };
        }
        before = Some((heads[i].pos, moved));
    }
    out
}

fn sign(alter: i8) -> &'static Glyph {
    match alter {
        1.. => &glyph::SHARP,
        0 => &glyph::NATURAL,
        _ => &glyph::FLAT,
    }
}

/// The columns of accidentals to the left of a chord: for each head with one, how far left.
fn sign_places(heads: &[Head], signs: &[Option<i8>]) -> Vec<(usize, f32)> {
    let mut lowest: Vec<i8> = Vec::new();
    let mut out = Vec::new();
    // From the top; each goes into the nearest column that is free at its height.
    for i in (0..heads.len()).rev() {
        if signs.get(i).copied().flatten().is_none() {
            continue;
        }
        let column = lowest.iter().position(|&l| i16::from(l) - i16::from(heads[i].pos) >= 6).unwrap_or(lowest.len());
        if column == lowest.len() {
            lowest.push(heads[i].pos);
        } else {
            lowest[column] = heads[i].pos;
        }
        out.push((i, (column as f32 + 1.0) * 1.2));
    }
    out
}

/// What each event of a bar takes to the left and right of its column.
pub(super) fn extents(measure: &Measure, prepared: &Prepared) -> Vec<(u32, f32, f32)> {
    let mut out = Vec::new();
    for (v, events) in measure.voices.iter().enumerate() {
        for (i, e) in events.iter().enumerate() {
            let up = prepared.up[v][i];
            let wide = head_width(e.value.base);
            let (mut left, mut right) = match &e.kind {
                Kind::Notes(heads) => {
                    let sides = sides(heads, up, wide);
                    let left = -sides.iter().copied().fold(0.0, f32::min);
                    let signs = sign_places(heads, &prepared.signs[v][i]).iter().map(|s| s.1).fold(0.0, f32::max);
                    let mut right = wide + sides.iter().copied().fold(0.0, f32::max);
                    if e.beam == 0 && e.value.base.flags() > 0 && up {
                        right += 0.9;
                    }
                    (left + signs, right)
                }
                Kind::Rest => (0.0, 1.2),
                Kind::BarRest | Kind::Space => continue,
            };
            right += f32::from(e.value.dots) * 0.7 + prepared.aside[v][i];
            left = left.max(if e.heads().iter().any(|h| h.pos.abs() > 5) { 0.35 } else { 0.0 });
            out.push((e.start, left, right));
        }
    }
    out
}

/// Where the key signature's signs stand in a treble clef, sharps then flats.
const SHARPS: [i8; 7] = [4, 1, 5, 2, -1, 3, 0];
const FLATS: [i8; 7] = [0, 3, -1, 2, -2, 1, -3];

fn names_width(score: &Score) -> f32 {
    if score.parts.len() < 2 {
        return 0.0;
    }
    let most = score.parts.iter().map(|p| p.name.chars().count().min(16)).max().unwrap_or(0);
    most as f32 * 1.3 * 0.62 + 1.2
}

fn brace_width(score: &Score) -> f32 {
    if score.parts.iter().any(|p| p.staves.len() > 1) { 1.4 } else { 0.0 }
}

/// What stands before the first bar of a system.
pub(super) fn header_width(score: &Score, first: bool) -> f32 {
    let names = if first { names_width(score) } else { 0.0 };
    let pitched = score.parts.iter().any(|p| !p.percussion);
    let key = if pitched && score.fifths != 0 { f32::from(score.fifths.unsigned_abs()) * 1.05 + 0.6 } else { 0.0 };
    let time = if first { 3.0 } else { 0.0 };
    names + brace_width(score) + 0.5 + 2.8 + key + time
}

struct Drawing {
    items: Vec<Item>,
}

impl Drawing {
    fn glyph(&mut self, glyph: &'static Glyph, x: f32, y: f32) {
        self.items.push(Shape::Glyph { glyph, x, y, sx: 1.0, sy: 1.0 }.into());
    }

    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.items.push(Shape::Rect { x0, y0: y0.min(y1), x1, y1: y0.max(y1) }.into());
    }

    fn text(&mut self, x: f32, y: f32, text: impl Into<String>, size: f32, align: Align) {
        self.items.push(Shape::Text { x, y, text: text.into(), size, bold: false, align }.into());
    }
}

/// A head that waits for the one it is tied to.
struct Open {
    pos: i8,
    midi: i16,
    x: f32,
    up: bool,
}

/// What one staff is drawn with.
struct Run<'a> {
    score: &'a Score,
    bars: &'a [Bar],
    from: usize,
    widths: &'a [f32],
    stretch: f32,
    /// Where the first bar begins.
    start: f32,
    end: f32,
}

fn staff(run: &Run, staff: &Staff, part: &Part, clef_at: f32) -> Drawing {
    let mut d = Drawing { items: Vec::new() };
    let score = run.score;
    for line in -2..=2 {
        let y = line as f32;
        d.rect(clef_at, y - LINE * 0.5, run.end, y + LINE * 0.5);
    }
    let (clef, line) = match staff.clef {
        Clef::Treble => (&glyph::TREBLE_CLEF, 1.0),
        Clef::TrebleUp => (&glyph::TREBLE_CLEF_8VA, 1.0),
        Clef::TrebleDown => (&glyph::TREBLE_CLEF_8VB, 1.0),
        Clef::Bass => (&glyph::BASS_CLEF, -1.0),
        Clef::BassDown => (&glyph::BASS_CLEF_8VB, -1.0),
        Clef::Percussion => (&glyph::PERCUSSION_CLEF, 0.0),
    };
    let mut x = clef_at + 0.5;
    d.glyph(clef, x, line);
    x += 3.0;
    let fifths = if part.percussion { 0 } else { score.fifths };
    let signs = if fifths < 0 { &FLATS } else { &SHARPS };
    for &pos in &signs[..usize::from(fifths.unsigned_abs().min(7))] {
        let pos = if staff.clef.is_bass() { pos - 2 } else { pos };
        d.glyph(sign(fifths.signum()), x, y_of(pos));
        x += 1.05;
    }
    if run.from == 0 {
        // The signs of a pitched staff above or below take room that a drum staff leaves free.
        let x = run.start - 2.3;
        for (number, y) in [(score.beats, -1.0), (4, 1.0)] {
            let digits: Vec<u8> = if number > 9 { vec![number / 10, number % 10] } else { vec![number] };
            let wide: f32 = digits.iter().map(|&n| glyph::digit(n).wide()).sum();
            let mut at = x + 0.85 - wide * 0.5;
            for n in digits {
                d.glyph(glyph::digit(n), at, y);
                at += glyph::digit(n).wide();
            }
        }
    }

    let ticks = super::bar_ticks(score);
    let mut open: Vec<Open> = Vec::new();
    let mut left = run.start;
    for (k, (bar, &wide)) in run.bars.iter().zip(run.widths).enumerate() {
        let n = run.from + k;
        let at = n as u32 * ticks;
        if let Some(m) = staff.measures.get(n) {
            let places = bar.places(run.stretch);
            measure(&mut d, m, &Place { fifths: score.fifths, left, wide, places: &places, at, carry: run.start - 1.0 }, &mut open);
        }
        left += wide;
    }
    for t in open {
        d.items.push(Shape::Tie { x0: t.x, x1: run.end + 0.1, y: y_of(t.pos) + if t.up { -0.45 } else { 0.45 }, up: t.up }.into());
    }
    d
}

struct Place<'a> {
    fifths: i8,
    left: f32,
    wide: f32,
    places: &'a [(u32, f32)],
    /// Ticks at which the bar starts.
    at: u32,
    /// Where a tie from the system before comes in.
    carry: f32,
}

/// Where the stem of a chord begins and ends.
struct Stem {
    event: usize,
    x: f32,
    from: f32,
    to: f32,
}

fn measure(d: &mut Drawing, m: &Measure, place: &Place, open: &mut Vec<Open>) {
    let prepared = Prepared::new(m, place.fifths);
    let two = m.voices.len() > 1;
    let x_of = |tick: u32| place.left + place.places.iter().rev().find(|p| p.0 <= tick).map_or(0.0, |p| p.1);
    // Ties are matched in the order of time, whichever voice the notes are in.
    let mut order: Vec<(u32, usize, usize)> = m.voices.iter().enumerate().flat_map(|(v, es)| es.iter().enumerate().map(move |(i, e)| (e.start, v, i))).collect();
    order.sort_unstable();
    let mut stems: Vec<Vec<Stem>> = m.voices.iter().map(|_| Vec::new()).collect();

    for &(_, v, i) in &order {
        let e = &m.voices[v][i];
        let up = prepared.up[v][i];
        let base = e.value.base;
        let x = x_of(e.start) + prepared.aside[v][i];
        let heads = match &e.kind {
            Kind::Space => continue,
            Kind::BarRest => {
                d.glyph(&glyph::REST_WHOLE, place.left + (place.wide - glyph::REST_WHOLE.wide()) * 0.5, -1.0);
                continue;
            }
            Kind::Rest => {
                let (rest, line) = match base {
                    Base::Whole => (&glyph::REST_WHOLE, -1.0),
                    Base::Half => (&glyph::REST_HALF, 0.0),
                    Base::Quarter => (&glyph::REST_QUARTER, 0.0),
                    Base::Eighth => (&glyph::REST_8, 0.0),
                    Base::Sixteenth => (&glyph::REST_16, 0.0),
                    Base::ThirtySecond => (&glyph::REST_32, 0.0),
                };
                // In a bar of two voices the rests of the first stand clear of the second's notes.
                let y = if two {
                    let under = m.voices[1].iter().filter(|o| o.start < e.start + e.len && e.start < o.start + o.len);
                    let top = under.flat_map(Event::heads).map(|h| y_of(h.pos)).fold(0.0f32, f32::min);
                    line + (top - 2.0).floor().min(-2.0)
                } else {
                    line
                };
                d.glyph(rest, x, y);
                if e.value.dots > 0 {
                    d.glyph(&glyph::DOT, x + 1.4, y - 0.5);
                }
                continue;
            }
            Kind::Notes(h) => h,
        };
        let wide = head_width(base);
        let sides = sides(heads, up, wide);
        let when = Some((place.at + e.start, place.at + e.start + e.len));
        for (h, head) in heads.iter().enumerate() {
            let shape = match base {
                Base::Whole => &glyph::HEAD_WHOLE,
                Base::Half => &glyph::HEAD_HALF,
                _ if head.cross => &glyph::HEAD_CROSS,
                _ => &glyph::HEAD_BLACK,
            };
            d.items.push(Item { shape: Shape::Glyph { glyph: shape, x: x + sides[h], y: y_of(head.pos), sx: 1.0, sy: 1.0 }, when });
        }
        // Ledger lines, as far as the farthest head on each side.
        let from = x + sides.iter().copied().fold(0.0, f32::min) - 0.35;
        let to = x + sides.iter().copied().fold(0.0, f32::max) + wide + 0.35;
        let (low, high) = (heads.first().map_or(0, |h| h.pos), heads.last().map_or(0, |h| h.pos));
        let above = (6..=i32::from(high)).step_by(2);
        let below = (6..=-i32::from(low)).step_by(2).map(|p| -p);
        for pos in above.chain(below) {
            let y = pos as f32 * -0.5;
            d.rect(from, y - 0.08, to, y + 0.08);
        }
        for (h, back) in sign_places(heads, &prepared.signs[v][i]) {
            if let Some(alter) = prepared.signs[v][i][h] {
                d.glyph(sign(alter), x + sides.iter().copied().fold(0.0, f32::min) - back, y_of(heads[h].pos));
            }
        }
        if e.value.dots > 0 {
            let after = x + sides.iter().copied().fold(0.0, f32::max) + wide + 0.3;
            let mut used: Vec<i8> = Vec::new();
            for head in heads.iter().rev() {
                // A dot stands in a space: that of the note, or the one next to its line.
                let pos = if head.pos % 2 != 0 { head.pos } else if two && !up { head.pos - 1 } else { head.pos + 1 };
                if !used.contains(&pos) {
                    used.push(pos);
                    d.glyph(&glyph::DOT, after, y_of(pos));
                }
            }
        }
        for (h, head) in heads.iter().enumerate() {
            // Of a chord's ties the upper half curve up; a single one goes away from the stem.
            let tie_up = if two { v == 0 } else if heads.len() > 1 { h * 2 >= heads.len() } else { !up };
            if head.tie_in {
                let found = open.iter().position(|o| o.pos == head.pos && o.midi == head.pitch.midi);
                let (x0, tie_up) = found.map_or((place.carry, tie_up), |f| {
                    let o = open.swap_remove(f);
                    (o.x, o.up)
                });
                let y = y_of(head.pos) + if tie_up { -0.45 } else { 0.45 };
                d.items.push(Shape::Tie { x0, x1: x + sides[h] - 0.05, y, up: tie_up }.into());
            }
            if head.tie_out {
                open.push(Open { pos: head.pos, midi: head.pitch.midi, x: x + sides[h] + wide + 0.05, up: tie_up });
            }
        }
        if base != Base::Whole {
            let long = STEM_LONG + if base == Base::ThirtySecond { 0.5 } else { 0.0 };
            let (stem_x, from, to) = if up {
                // As far as the middle line at least, for notes far below the staff.
                (x + glyph::HEAD_BLACK.wide() - STEM, y_of(low) - 0.17, (y_of(high) - long).min(0.0))
            } else {
                (x, y_of(high) + 0.17, (y_of(low) + long).max(0.0))
            };
            stems[v].push(Stem { event: i, x: stem_x, from, to });
        }
    }

    for (v, events) in m.voices.iter().enumerate() {
        beams_and_stems(d, events, &prepared.up[v], &mut stems[v]);
        triplets(d, events, &prepared.up[v], &stems[v], &x_of);
    }
}

fn beams_and_stems(d: &mut Drawing, events: &[Event], up: &[bool], stems: &mut [Stem]) {
    let mut i = 0;
    while i < stems.len() {
        let beam = events[stems[i].event].beam;
        let mut j = i + 1;
        while beam != 0 && j < stems.len() && events[stems[j].event].beam == beam {
            j += 1;
        }
        let up = up[stems[i].event];
        if j - i == 1 {
            let s = &stems[i];
            d.rect(s.x, s.from, s.x + STEM, s.to);
            let flag = match (events[s.event].value.base, up) {
                (Base::Eighth, true) => Some(&glyph::FLAG_8_UP),
                (Base::Eighth, false) => Some(&glyph::FLAG_8_DOWN),
                (Base::Sixteenth, true) => Some(&glyph::FLAG_16_UP),
                (Base::Sixteenth, false) => Some(&glyph::FLAG_16_DOWN),
                (Base::ThirtySecond, true) => Some(&glyph::FLAG_32_UP),
                (Base::ThirtySecond, false) => Some(&glyph::FLAG_32_DOWN),
                _ => None,
            };
            if let Some(flag) = flag {
                d.glyph(flag, s.x, s.to);
            }
        } else {
            let group = &mut stems[i..j];
            let (x0, x1) = (group[0].x, group[group.len() - 1].x);
            // The beam leans as the notes go, but not steeply.
            let rise = (group[group.len() - 1].to - group[0].to).clamp(-1.0, 1.0);
            let slope = rise / (x1 - x0).max(1.0);
            let at = group.iter().map(|s| s.to - slope * (s.x - x0));
            // Far enough out for the note that reaches farthest.
            let y0 = if up { at.fold(f32::MAX, f32::min) } else { at.fold(f32::MIN, f32::max) };
            let line = |x: f32| y0 + slope * (x - x0);
            for s in group.iter_mut() {
                s.to = line(s.x);
                d.rect(s.x, s.from, s.x + STEM, s.to);
            }
            let inward = if up { 1.0 } else { -1.0 };
            let quad = |d: &mut Drawing, a: f32, b: f32, level: u8| {
                let off = inward * f32::from(level) * BEAM_STEP;
                let (ya, yb) = (line(a) + off, line(b - STEM) + off);
                d.items.push(Shape::Quad([(a, ya), (b, yb), (b, yb + inward * BEAM), (a, ya + inward * BEAM)]).into());
            };
            quad(d, x0, x1 + STEM, 0);
            let flags: Vec<u8> = group.iter().map(|s| events[s.event].value.base.flags()).collect();
            for level in 1..3u8 {
                let mut a = 0;
                while a < group.len() {
                    if flags[a] <= level {
                        a += 1;
                        continue;
                    }
                    let mut b = a + 1;
                    while b < group.len() && flags[b] > level {
                        b += 1;
                    }
                    if b - a > 1 {
                        quad(d, group[a].x, group[b - 1].x + STEM, level);
                    } else if a == 0 {
                        quad(d, group[a].x, group[a].x + 1.1, level);
                    } else {
                        quad(d, group[a].x - 1.0, group[a].x + STEM, level);
                    }
                    a = b;
                }
            }
        }
        i = j;
    }
}

/// A figure 3 over the triplets of each beat, with a bracket where no beam says which they are.
fn triplets(d: &mut Drawing, events: &[Event], up: &[bool], stems: &[Stem], x_of: &dyn Fn(u32) -> f32) {
    let beat = |e: &Event| e.start / crate::sheet::BEAT;
    let mut i = 0;
    while i < events.len() {
        if !events[i].value.triplet {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < events.len() && events[j].value.triplet && beat(&events[j]) == beat(&events[i]) {
            j += 1;
        }
        let group = &events[i..j];
        let above = group.iter().enumerate().find(|g| !g.1.heads().is_empty()).is_none_or(|g| up[i + g.0]);
        let inside: Vec<&Stem> = stems.iter().filter(|s| (i..j).contains(&s.event)).collect();
        let tips = inside.iter().map(|s| s.to).chain(group.iter().flat_map(|e| e.heads()).map(|h| y_of(h.pos)));
        let edge = if above { tips.fold(-2.0, f32::min) - 1.0 } else { tips.fold(2.0, f32::max) + 1.9 };
        let (a, b) = (x_of(group[0].start), x_of(group[group.len() - 1].start) + 1.2);
        let beamed = group[0].beam != 0 && group.iter().all(|e| e.beam == group[0].beam) && events.iter().filter(|e| e.beam == group[0].beam).count() == group.len();
        let (middle, edge) = match (beamed, inside.first(), inside.last()) {
            (true, Some(first), Some(last)) => ((first.x + last.x) * 0.5, (first.to + last.to) * 0.5 + if above { -0.7 } else { 2.2 }),
            _ => {
                let hook = if above { 0.6 } else { -0.6 };
                let y = edge - 0.2;
                let middle = (a + b) * 0.5;
                for (from, to, end) in [(a, middle - 0.6, a), (middle + 0.6, b, b - 0.1)] {
                    d.rect(from, y - 0.05, to.max(from), y + 0.05);
                    d.rect(end, y, end + 0.1, y + hook);
                }
                (middle, y + 0.45)
            }
        };
        d.glyph(&glyph::TUPLET_3, middle - glyph::TUPLET_3.wide() * 0.5, edge);
        i = j;
    }
}

pub(super) fn system(score: &Score, bars: &[Bar], from: usize, widths: &[f32], stretch: f32, header: f32) -> System {
    let end = header + widths.iter().sum::<f32>();
    let first = from == 0;
    let names = if first { names_width(score) } else { 0.0 };
    let clef_at = names + brace_width(score);
    let run = Run { score, bars, from, widths, stretch, start: header, end };
    let drawn: Vec<(usize, Drawing)> = score.parts.iter().enumerate().flat_map(|(p, part)| part.staves.iter().map(move |s| (p, s, part))).map(|(p, s, part)| (p, staff(&run, s, part, clef_at))).collect();

    // Staves under each other, as close as what sticks out of them allows.
    let mut middles: Vec<f32> = Vec::new();
    let mut extent: Vec<(f32, f32)> = Vec::new();
    for (n, (part, d)) in drawn.iter().enumerate() {
        let (top, bottom) = d.items.iter().map(|i| bounds(&i.shape)).fold((-2.0f32, 2.0f32), |a, b| (a.0.min(b[1]), a.1.max(b[3])));
        // A bar number needs room over the first staff.
        let top = if n == 0 { top.min(if from > 0 { -4.6 } else { -2.6 }) } else { top };
        let middle = if n == 0 {
            -top
        } else {
            let least = if drawn[n - 1].0 == *part { 8.0 } else { 9.5 };
            middles[n - 1] + (extent[n - 1].1 - top + 0.6).max(least)
        };
        middles.push(middle);
        extent.push((top, bottom));
    }

    let mut out = Drawing { items: Vec::new() };
    let height = middles.last().copied().unwrap_or(0.0) + extent.last().map_or(0.0, |e| e.1) + 1.0;
    let top = middles.first().copied().unwrap_or(2.0) - 2.0;
    let bottom = middles.last().copied().unwrap_or(2.0) + 2.0;
    for ((_, d), &middle) in drawn.into_iter().zip(&middles) {
        out.items.extend(d.items.into_iter().map(|i| down(i, middle)));
    }

    let many = middles.len() > 1;
    if many {
        out.rect(clef_at - LINE * 0.5, top, clef_at + LINE * 0.5, bottom);
    }
    let mut staff_at = 0;
    for part in &score.parts {
        let last = staff_at + part.staves.len().max(1) - 1;
        let (a, b) = (middles.get(staff_at).copied().unwrap_or(2.0) - 2.0, middles.get(last).copied().unwrap_or(2.0) + 2.0);
        if part.staves.len() > 1 {
            // The brace is drawn four spaces high and stretched to its staves.
            let tall = b - a;
            out.items.push(Shape::Glyph { glyph: &glyph::BRACE, x: clef_at - 1.2, y: b, sx: 2.4, sy: tall / 4.0 }.into());
        }
        if names > 0.0 {
            let name: String = if part.name.chars().count() > 16 { part.name.chars().take(15).chain(['\u{2026}']).collect() } else { part.name.clone() };
            out.text(clef_at - brace_width(score) - 0.8, (a + b) * 0.5 + 0.45, name, 1.3, Align::Right);
        }
        // Barlines go through the staves of a part.
        let mut x = header;
        for (k, w) in widths.iter().enumerate() {
            x += w;
            if from + k + 1 == score.bars {
                out.rect(x - 1.0, a, x - 1.0 + LINE, b);
                out.rect(x - 0.5, a, x, b);
            } else {
                out.rect(x - LINE, a, x, b);
            }
        }
        staff_at = last + 1;
    }
    if from > 0 {
        out.text(clef_at + 0.2, top - 2.9, (from + 1).to_string(), 1.2, Align::Left);
    }

    let ticks = super::bar_ticks(score);
    let mut anchors = Vec::new();
    let mut x = header;
    for (k, (bar, w)) in bars.iter().zip(widths).enumerate() {
        let at = (from + k) as u32 * ticks;
        let places = bar.places(stretch);
        if places.first().is_none_or(|p| p.0 > 0) {
            anchors.push((at, x + 0.9));
        }
        anchors.extend(places.iter().map(|p| (at + p.0, x + p.1)));
        x += w;
    }
    anchors.push(((from + bars.len()) as u32 * ticks, x - 0.3));

    System { items: out.items, height, scale: 1.0, bars: (from, from + bars.len()), anchors, top, bottom }
}

fn down(mut item: Item, by: f32) -> Item {
    match &mut item.shape {
        Shape::Glyph { y, .. } | Shape::Text { y, .. } | Shape::Tie { y, .. } => *y += by,
        Shape::Rect { y0, y1, .. } => {
            *y0 += by;
            *y1 += by;
        }
        Shape::Quad(p) => p.iter_mut().for_each(|p| p.1 += by),
    }
    item
}
