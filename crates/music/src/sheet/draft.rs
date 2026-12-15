//! A sheet that is being worked on, with the way back.

use std::sync::Arc;

use super::Sheet;

/// Steps that can be undone.
const STEPS: usize = 300;

struct Step {
    /// The sheet on the other side of the step.
    sheet: Arc<Sheet>,
    label: &'static str,
}

/// The sheet is shared, not copied, so the engine and the window can hold on to what they have
/// while it changes.
pub struct Draft {
    now: Arc<Sheet>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The gesture the last step belongs to; more edits of it stay one step.
    gesture: Option<u64>,
    /// Counts every change, undo and redo included.
    pub generation: u64,
}

impl Draft {
    pub fn new(sheet: Sheet) -> Self {
        let mut sheet = sheet;
        sheet.settle();
        Self { now: Arc::new(sheet), undo: Vec::new(), redo: Vec::new(), gesture: None, generation: 0 }
    }

    pub fn sheet(&self) -> &Arc<Sheet> {
        &self.now
    }

    /// One step. An edit that changes nothing leaves no trace.
    pub fn edit<R>(&mut self, label: &'static str, f: impl FnOnce(&mut Sheet) -> R) -> R {
        self.gesture = None;
        self.change(label, None, f)
    }

    /// An edit that goes on over many frames, such as a drag: all with the same number are one
    /// step, and each starts from the sheet before the first.
    pub fn drag<R>(&mut self, gesture: u64, label: &'static str, f: impl FnOnce(&mut Sheet) -> R) -> R {
        let again = self.gesture == Some(gesture);
        if again && let Some(s) = self.undo.pop() {
            self.now = s.sheet;
        }
        self.change(label, Some(gesture), f)
    }

    /// The same for something that is set to a value again and again, such as a slider: each
    /// starts from what the last one left.
    pub fn slide<R>(&mut self, gesture: u64, label: &'static str, f: impl FnOnce(&mut Sheet) -> R) -> R {
        let before = (self.gesture == Some(gesture)).then(|| self.undo.pop()).flatten();
        let mut next = (*self.now).clone();
        let r = f(&mut next);
        let before = before.map_or_else(|| Arc::clone(&self.now), |s| s.sheet);
        self.keep(label, Some(gesture), before, next);
        r
    }

    fn change<R>(&mut self, label: &'static str, gesture: Option<u64>, f: impl FnOnce(&mut Sheet) -> R) -> R {
        let mut next = (*self.now).clone();
        let r = f(&mut next);
        self.keep(label, gesture, Arc::clone(&self.now), next);
        r
    }

    fn keep(&mut self, label: &'static str, gesture: Option<u64>, before: Arc<Sheet>, next: Sheet) {
        let moved = next != *self.now;
        if next == *before {
            // Back where it began: no step, and later edits of the gesture start a new one.
            self.now = before;
            self.gesture = None;
            self.generation += u64::from(moved);
            return;
        }
        self.redo.clear();
        self.undo.push(Step { sheet: before, label });
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.gesture = gesture;
        self.now = Arc::new(next);
        self.generation += 1;
    }

    /// What undo and redo would do.
    pub fn steps(&self) -> [Option<&'static str>; 2] {
        [self.undo.last().map(|s| s.label), self.redo.last().map(|s| s.label)]
    }

    pub fn step(&mut self, redo: bool) -> Option<&'static str> {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let s = from.pop()?;
        to.push(Step { sheet: std::mem::replace(&mut self.now, s.sheet), label: s.label });
        self.gesture = None;
        self.generation += 1;
        Some(s.label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_there_and_back() {
        let mut d = Draft::new(Sheet::default());
        d.edit("Nothing", |_| ());
        assert_eq!(d.steps(), [None, None]);
        d.edit("Set tempo", |s| s.bpm = 90.0);
        d.edit("Set key", |s| s.tonic = 3);
        assert_eq!(d.step(false), Some("Set key"));
        assert_eq!((d.sheet().bpm, d.sheet().tonic, d.steps()), (90.0, 0, [Some("Set tempo"), Some("Set key")]));
        assert_eq!(d.step(true), Some("Set key"));
        assert_eq!((d.sheet().tonic, d.step(true)), (3, None));
        d.step(false);
        d.edit("Set key", |s| s.tonic = 5);
        assert_eq!(d.steps(), [Some("Set key"), None], "a new edit drops what was undone");
    }

    #[test]
    fn a_drag_is_one_step_from_where_it_began() {
        let mut d = Draft::new(Sheet::default());
        for by in 1..=5u8 {
            d.drag(7, "Move", |s| s.tonic += by);
        }
        assert_eq!(d.sheet().tonic, 5, "not 1 + 2 + 3 + 4 + 5");
        d.drag(8, "Move", |s| s.tonic += 1);
        d.step(false);
        assert_eq!((d.sheet().tonic, d.steps()), (5, [Some("Move"), Some("Move")]));
        // Dragged out and back again: as if it had not been.
        d.drag(9, "Move", |s| s.tonic += 1);
        d.drag(9, "Move", |_| ());
        assert_eq!((d.sheet().tonic, d.steps()[0]), (5, Some("Move")));
        d.step(false);
        assert_eq!(d.sheet().tonic, 0);
    }

    #[test]
    fn a_slider_is_one_step_too() {
        let mut d = Draft::new(Sheet::default());
        for bpm in [100.0, 110.0, 130.0] {
            d.slide(1, "Set tempo", |s| s.bpm = bpm);
        }
        assert_eq!((d.sheet().bpm, d.step(false), d.sheet().bpm), (130.0, Some("Set tempo"), 120.0));
        assert_eq!(d.steps()[0], None);
    }

    #[test]
    fn old_steps_are_let_go() {
        let mut d = Draft::new(Sheet::default());
        for n in 0..STEPS + 50 {
            d.edit("Rename", |s| s.name = n.to_string());
        }
        assert_eq!(d.undo.len(), STEPS);
    }
}
