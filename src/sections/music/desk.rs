//! The sheet that is open: its edits, what is selected in it, and where it is kept.

use music::sheet::{Clip, Draft, Layer, Picked, Place, Sheet};
use std::path::PathBuf;
use std::sync::Arc;

/// Where the open sheet is kept.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Home {
    /// Nowhere yet. It gets a file of its own once there is something in it.
    #[default]
    New,
    /// A file among the user's sheets.
    Own(PathBuf),
    /// In the open project, by its number there.
    Project(u64),
}

pub struct Desk {
    draft: Draft,
    pub home: Home,
    /// The layer that the pad plays and the timeline edits.
    pub layer: usize,
    pub picked: Picked,
    pub clip: Clip,
    /// What was put on the system's clipboard with `clip`, to tell them apart.
    pub clip_text: String,
    /// Draft generation that was last put where it is kept.
    pub kept: u64,
    /// Counts drags, so that each is one step.
    gesture: u64,
    /// Counts sheets that were opened.
    pub opened: u64,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            draft: Draft::new(Sheet::default()),
            home: Home::New,
            layer: 0,
            picked: Picked::new(),
            clip: Clip::default(),
            clip_text: String::new(),
            kept: 0,
            gesture: 0,
            opened: 0,
        }
    }
}

impl Desk {
    pub fn open(&mut self, sheet: Sheet, home: Home) {
        self.draft = Draft::new(sheet);
        self.home = home;
        self.kept = 0;
        self.layer = 0;
        self.picked.clear();
        self.opened += 1;
    }

    /// Takes over a sheet that changed elsewhere, as after an undo of the project.
    pub fn replace(&mut self, sheet: Sheet) {
        self.draft = Draft::new(sheet);
        self.kept = 0;
        self.settle();
    }

    pub fn sheet(&self) -> &Arc<Sheet> {
        self.draft.sheet()
    }

    /// A number that changes with every edit and every sheet that is opened.
    pub fn version(&self) -> (u64, u64) {
        (self.opened, self.draft.generation)
    }

    pub fn is_changed(&self) -> bool {
        self.draft.generation != self.kept
    }

    pub fn set_kept(&mut self) {
        self.kept = self.draft.generation;
    }

    pub fn now(&self) -> &Layer {
        let s = self.sheet();
        &s.layers[self.layer.min(s.layers.len() - 1)]
    }

    pub fn edit<R>(&mut self, label: &'static str, f: impl FnOnce(&mut Sheet) -> R) -> R {
        let r = self.draft.edit(label, f);
        self.settle();
        r
    }

    /// Begins a drag and returns its number.
    pub fn grab(&mut self) -> u64 {
        self.gesture += 1;
        self.gesture
    }

    /// An edit of a drag, from the sheet as it was before it.
    pub fn drag<R>(&mut self, gesture: u64, label: &'static str, f: impl FnOnce(&mut Sheet) -> R) -> R {
        let r = self.draft.drag(gesture, label, f);
        self.settle();
        r
    }

    /// An edit through a field or a slider: all changes until it is let go are one step.
    /// `r` is the control, and `slot` tells the sheet's controls apart.
    pub fn slide(&mut self, r: &egui::Response, label: &'static str, f: impl FnOnce(&mut Sheet)) {
        let (pressed, down) = r.ctx.input(|i| (i.pointer.any_pressed(), i.pointer.any_down()));
        let held = r.is_pointer_button_down_on() || r.dragged() || r.has_focus();
        if pressed || r.gained_focus() && !down || !held {
            self.grab();
        }
        self.draft.slide(self.gesture, label, f);
        self.settle();
    }

    pub fn steps(&self) -> [Option<&'static str>; 2] {
        self.draft.steps()
    }

    pub fn step(&mut self, redo: bool) -> Option<&'static str> {
        let what = self.draft.step(redo);
        self.settle();
        what
    }

    /// Drops what a change left pointing nowhere.
    fn settle(&mut self) {
        let sheet = Arc::clone(self.draft.sheet());
        self.layer = self.layer.min(sheet.layers.len() - 1);
        self.picked.retain(|p| sheet.note(*p).is_some());
    }

    /// Every note of the layer that is being edited.
    pub fn all_of_layer(&self) -> Picked {
        self.now().notes.iter().map(|n| Place::of(self.layer, n)).collect()
    }

    /// What an edit of "these notes" means: the selected ones, or all of the layer.
    pub fn target(&self) -> Picked {
        if self.picked.is_empty() { self.all_of_layer() } else { self.picked.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use music::sheet::Note;

    #[test]
    fn undo_drops_selections_and_layers_that_are_gone() {
        let mut d = Desk::default();
        let p = d.edit("add note", |s| s.put(0, Note::new(0, 3, 960))).unwrap();
        d.picked.insert(p);
        d.edit("add layer", |s| s.add_layer(Layer::of("Harp")));
        d.layer = 1;
        assert!(d.is_changed() && d.now().instrument == "Harp");
        assert_eq!(d.step(false), Some("add layer"));
        assert_eq!((d.layer, d.picked.len()), (0, 1));
        d.step(false);
        assert!(d.picked.is_empty());
        let v = d.version();
        d.open(Sheet::default(), Home::New);
        assert!(v != d.version() && !d.is_changed());
    }
}
