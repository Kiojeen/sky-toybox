//! What the tools do to the selected notes: round, copy, paste, move and stretch them.

use super::*;

impl Room {
    pub fn quantise(&mut self, cx: &Cx) {
        let step = cx.prefs.music.grid.ticks(self.desk.sheet().bar());
        if step <= 1 {
            return;
        }
        let target = self.desk.target();
        let all = self.desk.picked.is_empty();
        let now = self.desk.edit("quantise", |s| s.quantise(&target, step, 1.0, true));
        if !all {
            self.desk.picked = now;
        }
    }

    pub fn delete_picked(&mut self) {
        let picked = std::mem::take(&mut self.desk.picked);
        if !picked.is_empty() {
            self.desk.edit("delete notes", |s| s.remove(&picked));
        }
    }

    /// Copies the selected notes, also as note text for chats and other apps.
    pub fn copy_picked(&mut self, cx: &mut Cx) {
        if self.desk.picked.is_empty() {
            return;
        }
        self.desk.clip = self.desk.sheet().copy(&self.desk.picked);
        let mut only = (**self.desk.sheet()).clone();
        let picked = &self.desk.picked;
        for (i, l) in only.layers.iter_mut().enumerate() {
            l.notes.retain(|n| picked.contains(&Place::of(i, n)));
        }
        only.layers.retain(|l| !l.notes.is_empty());
        let (text, _) = music::formats::letters::write(&only, |id| self.stand.pad(id));
        self.desk.clip_text.clone_from(&text);
        cx.ctx.copy_text(text);
        let n = self.desk.picked.len();
        cx.notes.info(format!("Copied {n} {}", if n == 1 { "note" } else { "notes" }));
    }

    /// Puts the copied notes down where the sheet stands, or where the menu was opened.
    pub fn paste(&mut self, at: u32) {
        if self.desk.clip.is_empty() {
            return;
        }
        let keys = self.key_counts();
        let (clip, layer) = (std::mem::take(&mut self.desk.clip), self.desk.layer);
        self.desk.picked = self.desk.edit("paste", |s| s.paste(&clip, at, layer, |l| keys[l]));
        self.desk.clip = clip;
    }

    /// Puts the selection down once more, right after itself.
    pub fn duplicate(&mut self) {
        let picked = &self.desk.picked;
        let Some(first) = picked.iter().map(|p| p.start).min() else { return };
        let clip = self.desk.sheet().copy(picked);
        let at = first / BEAT * BEAT + clip.span;
        let keys = self.key_counts();
        let layer = self.desk.layer;
        self.desk.picked = self.desk.edit("duplicate", |s| s.paste(&clip, at, layer, |l| keys[l]));
    }

    /// How many keys each layer's pad has.
    pub(super) fn key_counts(&self) -> Vec<usize> {
        self.desk.sheet().layers.iter().map(|l| self.stand.pad(&l.instrument).keys()).collect()
    }

    /// Moves the selection with the arrow keys: by the grid, or by keys of the pad.
    pub fn nudge(&mut self, cx: &Cx, steps: i64, by_keys: i32) {
        let step = match cx.prefs.music.grid.ticks(self.desk.sheet().bar()) {
            0 | 1 => i64::from(BEAT / 16),
            s => i64::from(s),
        };
        let (picked, keys) = (self.desk.picked.clone(), self.key_counts());
        if picked.is_empty() {
            return;
        }
        self.desk.picked = self.desk.edit("move notes", |s| s.shift(&picked, steps * step, by_keys, |l| keys[l]));
        if by_keys != 0
            && let Some(p) = self.desk.picked.first().copied()
        {
            self.taste(p.key, FULL);
        }
    }

    pub fn stretch(&mut self, cx: &Cx, steps: i64) {
        let step = cx.prefs.music.grid.ticks(self.desk.sheet().bar()).max(BEAT / 16);
        let picked = self.desk.picked.clone();
        if !picked.is_empty() {
            self.desk.picked = self.desk.edit("note length", |s| s.stretch(&picked, steps * i64::from(step), step.min(BEAT / 4)));
        }
    }

    /// Goes round in what is selected.
    pub fn round_selection(&mut self) {
        let sheet = self.desk.sheet();
        let notes: Vec<Note> = self.desk.picked.iter().filter_map(|p| sheet.note(*p).copied()).collect();
        let (Some(a), Some(b)) = (notes.iter().map(|n| n.start).min(), notes.iter().map(Note::end).max()) else { return };
        let from = a / BEAT * BEAT;
        self.stand.round = Some((from, b.div_ceil(BEAT).max(from / BEAT + 1) * BEAT));
        self.stand.looping = true;
    }
}
