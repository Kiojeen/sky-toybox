//! Edits of chosen notes. Each returns where the notes are afterwards, so they stay chosen.

use std::collections::BTreeSet;

use super::{BEAT, LONGEST, Layer, MOST_LAYERS, Note, Sheet};

/// Which note: no two share a layer, a tick and a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    pub layer: usize,
    pub start: u32,
    pub key: u8,
}

impl Place {
    pub fn of(layer: usize, n: &Note) -> Self {
        Self { layer, start: n.start, key: n.key }
    }
}

pub type Picked = BTreeSet<Place>;

/// Notes taken from a sheet, to put down elsewhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    /// Layer and note, with starts counted from the first one's beat.
    notes: Vec<(usize, Note)>,
    /// From that beat to the end of the last one's, for putting copies one after another.
    pub span: u32,
}

impl Clip {
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    pub fn len(&self) -> usize {
        self.notes.len()
    }
}

/// A division of time that notes are drawn and pulled to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Grid {
    Bar,
    Beat,
    Half,
    Triplet,
    #[default]
    Quarter,
    Sextuplet,
    Eighth,
    /// Any tick.
    Free,
}

impl Grid {
    pub const ALL: [Self; 8] = [Self::Bar, Self::Beat, Self::Half, Self::Triplet, Self::Quarter, Self::Sextuplet, Self::Eighth, Self::Free];

    pub fn ticks(self, bar: u32) -> u32 {
        match self {
            Self::Bar => bar.max(1),
            Self::Beat => BEAT,
            Self::Half => BEAT / 2,
            Self::Triplet => BEAT / 3,
            Self::Quarter => BEAT / 4,
            Self::Sextuplet => BEAT / 6,
            Self::Eighth => BEAT / 8,
            Self::Free => 1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bar => "Bar",
            Self::Beat => "Beat",
            Self::Half => "1/2 beat",
            Self::Triplet => "1/3 beat",
            Self::Quarter => "1/4 beat",
            Self::Sextuplet => "1/6 beat",
            Self::Eighth => "1/8 beat",
            Self::Free => "Off",
        }
    }
}

/// The closest multiple of `step`.
pub fn round_to(tick: u32, step: u32) -> u32 {
    let step = u64::from(step.max(1));
    ((u64::from(tick) + step / 2) / step * step).min(u64::from(LONGEST)) as u32
}

impl Sheet {
    pub fn note(&self, p: Place) -> Option<&Note> {
        let notes = &self.layers.get(p.layer)?.notes;
        notes.binary_search_by_key(&(p.start, p.key), |n| (n.start, n.key)).ok().map(|i| &notes[i])
    }

    /// Puts a note in, in place of one of the same key and tick.
    pub fn put(&mut self, layer: usize, note: Note) -> Option<Place> {
        let l = self.layers.get_mut(layer)?;
        l.notes.push(note);
        l.settle();
        Some(Place::of(layer, &note))
    }

    pub fn remove(&mut self, picked: &Picked) {
        for (i, l) in self.layers.iter_mut().enumerate() {
            l.notes.retain(|n| !picked.contains(&Place::of(i, n)));
        }
    }

    /// Takes the chosen notes out, changes them and puts them back over what is there.
    fn rework(&mut self, picked: &Picked, mut f: impl FnMut(usize, Note) -> (usize, Note)) -> Picked {
        let mut out: Vec<(usize, Note)> = Vec::new();
        for (i, l) in self.layers.iter_mut().enumerate() {
            l.notes.retain(|n| {
                let chosen = picked.contains(&Place::of(i, n));
                if chosen {
                    out.push((i, *n));
                }
                !chosen
            });
        }
        let mut now = Picked::new();
        for (layer, note) in out.into_iter().map(|(l, n)| f(l, n)) {
            if let Some(l) = self.layers.get_mut(layer) {
                now.insert(Place::of(layer, &note));
                l.notes.push(note);
            }
        }
        self.layers.iter_mut().for_each(Layer::settle);
        now
    }

    /// Moves the notes together, as far as all of them can go. `keys` is how many keys each
    /// layer's pad has.
    pub fn shift(&mut self, picked: &Picked, ticks: i64, by_keys: i32, keys: impl Fn(usize) -> usize) -> Picked {
        let (mut first, mut low, mut room) = (u32::MAX, u8::MAX, i32::MAX);
        for p in picked {
            first = first.min(p.start);
            low = low.min(p.key);
            room = room.min(keys(p.layer) as i32 - 1 - i32::from(p.key));
        }
        if picked.is_empty() {
            return Picked::new();
        }
        let ticks = ticks.max(-i64::from(first));
        let by = by_keys.clamp(-i32::from(low), room.max(0));
        self.rework(picked, |l, n| {
            let start = (i64::from(n.start) + ticks).clamp(0, i64::from(LONGEST)) as u32;
            (l, Note { start, key: (i32::from(n.key) + by) as u8, ..n })
        })
    }

    /// Makes the notes longer or shorter, `least` at the shortest.
    pub fn stretch(&mut self, picked: &Picked, ticks: i64, least: u32) -> Picked {
        self.rework(picked, |l, n| (l, Note { len: (i64::from(n.len) + ticks).clamp(i64::from(least.max(1)), i64::from(LONGEST)) as u32, ..n }))
    }

    /// Pulls starts to the grid, and ends too when asked. `strength` 1 puts them on it, less
    /// leaves some of the playing.
    pub fn quantise(&mut self, picked: &Picked, step: u32, strength: f32, ends: bool) -> Picked {
        let pull = |t: u32| {
            let to = f64::from(round_to(t, step)) - f64::from(t);
            (f64::from(t) + to * f64::from(strength.clamp(0.0, 1.0))).round().max(0.0) as u32
        };
        self.rework(picked, |l, n| {
            let start = pull(n.start);
            let len = if ends { pull(n.end()).saturating_sub(start).max(step.max(1)) } else { n.len };
            (l, Note { start, len, ..n })
        })
    }

    pub fn set_loudness(&mut self, picked: &Picked, loud: u8) -> Picked {
        self.rework(picked, |l, n| (l, Note { loud: loud.clamp(1, super::FULL), ..n }))
    }

    /// Gives the notes to another layer. Keys its pad does not have wrap round to those it has.
    pub fn to_layer(&mut self, picked: &Picked, layer: usize, keys: usize) -> Picked {
        self.rework(picked, |_, n| (layer, Note { key: n.key % keys.max(1) as u8, ..n }))
    }

    pub fn copy(&self, picked: &Picked) -> Clip {
        let notes: Vec<(usize, Note)> = picked.iter().filter_map(|p| Some((p.layer, *self.note(*p)?))).collect();
        let Some(first) = notes.iter().map(|(_, n)| n.start).min() else { return Clip::default() };
        let from = first / BEAT * BEAT;
        let end = notes.iter().map(|(_, n)| n.end()).max().unwrap_or(first);
        let notes = notes.into_iter().map(|(l, n)| (l, Note { start: n.start - from, ..n })).collect();
        Clip { notes, span: (end - from).div_ceil(BEAT) * BEAT }
    }

    /// Puts a copy down, its first beat at `at`. Notes of one layer go to `layer`; those of
    /// several go back to their own.
    pub fn paste(&mut self, clip: &Clip, at: u32, layer: usize, keys: impl Fn(usize) -> usize) -> Picked {
        let one = clip.notes.iter().all(|(l, _)| *l == clip.notes[0].0);
        let mut now = Picked::new();
        for (from, n) in &clip.notes {
            let to = if one { layer } else { *from };
            let room = keys(to).max(1) as u8;
            let Some(l) = self.layers.get_mut(to) else { continue };
            let note = Note { start: n.start.saturating_add(at).min(LONGEST), key: n.key % room, ..*n };
            l.notes.push(note);
            now.insert(Place::of(to, &note));
        }
        self.layers.iter_mut().for_each(Layer::settle);
        now
    }

    /// Every note that starts in a range of ticks and has one of the keys, in the given layers.
    pub fn pick(&self, layers: impl Iterator<Item = usize>, ticks: std::ops::Range<u32>, keys: std::ops::RangeInclusive<u8>) -> Picked {
        layers
            .filter_map(|i| Some((i, self.layers.get(i)?)))
            .flat_map(|(i, l)| l.within(ticks.start, ticks.end).iter().map(move |n| Place::of(i, n)))
            .filter(|p| keys.contains(&p.key))
            .collect()
    }

    /// Adds `ticks` of silence at a place, or takes as much out, notes in it included.
    pub fn insert_time(&mut self, at: u32, ticks: i64) {
        for l in &mut self.layers {
            if ticks < 0 {
                let to = at.saturating_add(ticks.unsigned_abs().min(u64::from(LONGEST)) as u32);
                l.notes.retain(|n| !(at..to).contains(&n.start));
            }
            for n in l.notes.iter_mut().filter(|n| n.start >= at) {
                n.start = (i64::from(n.start) + ticks).clamp(i64::from(at), i64::from(LONGEST)) as u32;
            }
            l.settle();
        }
    }

    /// Adds a layer and returns its number; `None` when there is no room for more.
    pub fn add_layer(&mut self, layer: Layer) -> Option<usize> {
        (self.layers.len() < MOST_LAYERS).then(|| {
            self.layers.push(layer);
            self.layers.len() - 1
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet() -> Sheet {
        let notes = vec![Note::new(0, 0, 240), Note::new(480, 3, 240), Note::new(960, 14, 240)];
        Sheet { layers: vec![Layer { notes, ..Layer::default() }, Layer::of("Percussion")], ..Sheet::default() }
    }

    fn all(s: &Sheet) -> Picked {
        s.pick(0..s.layers.len(), 0..u32::MAX, 0..=255)
    }

    const PADS: fn(usize) -> usize = |l| if l == 0 { 15 } else { 8 };

    #[test]
    fn groups_move_together_and_stop_at_the_edges() {
        let mut s = sheet();
        let p = s.shift(&all(&s), -100, 5, PADS);
        assert_eq!(s, sheet(), "the first note is at the start and the last on the highest key");
        assert_eq!(p, all(&s));
        let two = s.pick(0..1, 400..2_000, 0..=255);
        let now = s.shift(&two, -240, -2, PADS);
        assert_eq!(now.iter().map(|p| (p.start, p.key)).collect::<Vec<_>>(), [(240, 1), (720, 12)]);
        assert_eq!(s.layers[0].notes[0], Note::new(0, 0, 240), "the rest stays");
        assert!(s.shift(&Picked::new(), 10, 1, PADS).is_empty());
    }

    #[test]
    fn a_moved_note_takes_the_place_it_lands_on() {
        let mut s = sheet();
        s.layers[0].notes[0].loud = 40;
        let first: Picked = [Place { layer: 0, start: 0, key: 0 }].into();
        s.shift(&first, 480, 3, PADS);
        assert_eq!(s.layers[0].notes.iter().map(|n| (n.start, n.key, n.loud)).collect::<Vec<_>>(), [(480, 3, 40), (960, 14, 100)]);
    }

    #[test]
    fn copies_keep_their_beat() {
        let mut s = sheet();
        let off_beat = s.pick(0..1, 480..481, 0..=255);
        let clip = s.copy(&off_beat);
        assert_eq!((clip.len(), clip.span), (1, 960));
        let now = s.paste(&clip, 3 * BEAT, 0, PADS);
        assert_eq!(now, [Place { layer: 0, start: 3 * BEAT + 480, key: 3 }].into());
        // To a pad with fewer keys, and several layers back to their own.
        let clip = s.copy(&all(&s));
        let now = s.paste(&clip, 0, 1, PADS);
        assert_eq!(now.iter().map(|p| (p.layer, p.key)).collect::<Vec<_>>(), [(1, 0), (1, 3), (1, 6), (1, 3)]);
        let clip = s.copy(&all(&s));
        let now = s.paste(&clip, 10 * BEAT, 0, PADS);
        assert_eq!(now.iter().filter(|p| p.layer == 1).count(), 4);
        assert!(s.copy(&Picked::new()).is_empty());
        assert!(s.paste(&Clip::default(), 0, 0, PADS).is_empty());
    }

    #[test]
    fn quantising_pulls_to_the_grid() {
        let mut s = Sheet::default();
        s.layers[0].notes = vec![Note::new(130, 1, 300), Note::new(1_000, 2, 10)];
        let p = s.quantise(&all(&s), 240, 1.0, true);
        assert_eq!(s.layers[0].notes, [Note::new(240, 1, 240), Note::new(960, 2, 240)]);
        assert_eq!(p.len(), 2);
        s.layers[0].notes = vec![Note::new(100, 1, 300)];
        s.quantise(&all(&s), 240, 0.5, false);
        assert_eq!(s.layers[0].notes, [Note::new(50, 1, 300)]);
        assert_eq!((round_to(u32::MAX, 7), round_to(5, 0)), (LONGEST, 5));
    }

    #[test]
    fn lengths_layers_and_gaps() {
        let mut s = sheet();
        s.stretch(&all(&s), -10_000, 120);
        assert!(s.layers[0].notes.iter().all(|n| n.len == 120));
        s.insert_time(480, 960);
        assert_eq!(s.layers[0].notes.iter().map(|n| n.start).collect::<Vec<_>>(), [0, 1_440, 1_920]);
        s.insert_time(0, -1_440);
        assert_eq!(s.layers[0].notes.iter().map(|n| n.start).collect::<Vec<_>>(), [0, 480]);
        let moved = s.to_layer(&all(&s), 1, 8);
        assert_eq!((s.layers[0].notes.len(), s.layers[1].notes.len(), moved.len()), (0, 2, 2));
        while s.add_layer(Layer::default()).is_some() {}
        assert_eq!(s.layers.len(), MOST_LAYERS);
        s.set_loudness(&moved, 0);
        assert!(s.layers[1].notes.iter().all(|n| n.loud == 1));
    }
}
