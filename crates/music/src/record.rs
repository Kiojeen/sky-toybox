//! Takes down what is played by hand.

use crate::sheet::{BEAT, LONGEST, Layer, Note, Place, Picked, Sheet, round_to};

/// Presses this far before the start were meant for it.
const EARLY: f64 = BEAT as f64 / 4.0;
/// The shortest note, so that it can be seen and caught with the mouse.
const SHORTEST: u32 = BEAT / 16;

/// A recording that is running. Times are ticks of the sheet, as [`crate::Band::position_at`]
/// gives them for the moment of a press.
#[derive(Clone, Debug, Default)]
pub struct Take {
    from: f64,
    /// Where playing goes back to `from`, when it goes round.
    round: Option<f64>,
    /// Keys that are down: key, start, loudness.
    open: Vec<(u8, f64, u8)>,
    notes: Vec<Note>,
    /// The furthest it got.
    until: f64,
}

/// What becomes of a take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finish {
    /// Pull starts to this many ticks; 1 leaves them.
    pub step: u32,
    /// Take out what the layer had in that stretch.
    pub replace: bool,
}

impl Take {
    pub fn new(from: f64, round: Option<f64>) -> Self {
        Self { from, round: round.filter(|r| *r > from), until: from, ..Self::default() }
    }

    pub fn press(&mut self, key: u8, loud: u8, at: f64) {
        // In the count-in.
        if at < self.from - EARLY {
            return;
        }
        self.release(key, at);
        self.open.push((key, at.max(self.from), loud));
    }

    pub fn release(&mut self, key: u8, at: f64) {
        while let Some(i) = self.open.iter().position(|o| o.0 == key) {
            let (key, start, loud) = self.open.swap_remove(i);
            self.notes.push(close(key, start, loud, at, self.round));
        }
    }

    /// Keeps up with the sheet. When playing has gone round, keys that are still down end there.
    pub fn heard(&mut self, at: f64) {
        if at < self.until - f64::from(BEAT) / 2.0 && self.round.is_some() {
            let round = self.round;
            self.notes.extend(self.open.drain(..).map(|(key, start, loud)| close(key, start, loud, at, round)));
            self.until = self.round.unwrap_or(self.until);
        } else {
            self.until = self.until.max(at);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.open.is_empty()
    }

    /// What there is up to now, those still held as long as they are so far.
    pub fn notes(&self, at: f64) -> impl Iterator<Item = Note> {
        self.notes.iter().copied().chain(self.open.iter().map(move |o| close(o.0, o.1, o.2, at, self.round)))
    }

    /// Puts the take into a layer. Returns its notes' places.
    pub fn put(self, at: f64, sheet: &mut Sheet, layer: usize, how: Finish) -> Picked {
        let notes: Vec<Note> = self.notes(at).collect();
        let Some(l) = sheet.layers.get_mut(layer) else { return Picked::new() };
        if how.replace {
            let (from, to) = (self.from.max(0.0) as u32, self.until.max(at).ceil() as u32);
            l.notes.retain(|n| !(from..to).contains(&n.start));
        }
        let mut out = Picked::new();
        for mut n in notes {
            n.start = round_to(n.start, how.step);
            out.insert(Place::of(layer, &n));
            l.notes.push(n);
        }
        Layer::settle(l);
        out
    }
}

fn close(key: u8, start: f64, loud: u8, at: f64, round: Option<f64>) -> Note {
    // Let go after playing went round.
    let end = if at < start { round.unwrap_or(start) } else { at };
    let start = start.round().clamp(0.0, f64::from(LONGEST)) as u32;
    let len = (end.round().clamp(0.0, f64::from(LONGEST)) as u32).saturating_sub(start);
    Note { loud, ..Note::new(start, key, len.max(SHORTEST)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AS_PLAYED: Finish = Finish { step: 1, replace: false };

    #[test]
    fn presses_become_notes() {
        let mut t = Take::new(960.0, None);
        t.press(1, 100, 100.0);
        t.release(1, 300.0);
        t.press(2, 100, 900.0);
        t.press(3, 60, 1_930.4);
        t.release(2, 1_440.0);
        t.release(9, 1_500.0);
        // Again without letting go.
        t.press(3, 80, 2_900.0);
        assert_eq!(t.notes(3_000.0).count(), 3);
        let mut s = Sheet::default();
        s.layers[0].notes = vec![Note::new(0, 0, 10), Note::new(1_000, 5, 10), Note::new(9_000, 5, 10)];
        let mut other = s.clone();
        let places = t.clone().put(3_860.0, &mut s, 0, AS_PLAYED);
        assert_eq!((places.len(), s.count()), (3, 6));
        let new: Vec<Note> = places.iter().map(|p| *s.note(*p).unwrap()).collect();
        assert_eq!(new, [Note::new(960, 2, 480), Note { loud: 60, ..Note::new(1_930, 3, 970) }, Note { loud: 80, ..Note::new(2_900, 3, 960) }]);
        t.put(3_860.0, &mut other, 0, Finish { step: 480, replace: true });
        assert_eq!(other.layers[0].notes.iter().map(|n| n.start).collect::<Vec<_>>(), [0, 960, 1_920, 2_880, 9_000]);
    }

    #[test]
    fn keys_held_over_the_end_of_a_round_stop_there() {
        let mut t = Take::new(0.0, Some(3_840.0));
        t.press(4, 100, 3_000.0);
        t.heard(3_800.0);
        t.heard(20.0);
        t.release(4, 30.0);
        t.press(5, 100, 100.0);
        t.release(5, 200.0);
        let mut s = Sheet::default();
        t.put(300.0, &mut s, 0, AS_PLAYED);
        assert_eq!(s.layers[0].notes, [Note::new(100, 5, 100), Note::new(3_000, 4, 840)]);
    }
}
