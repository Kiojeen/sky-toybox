//! Everything the mouse does to the notes: picking, drawing, dragging, stretching and the menu.

use super::*;

impl Room {
    /// What is under the pointer: a note of the selected layer, and whether its end is.
    pub(super) fn under(&self, at: Pos2) -> Option<(Note, bool)> {
        let (keys, holds) = (self.pad_now().keys(), self.holds());
        let from = (self.roll.left - f64::from(REACH)).max(0.0) as u32;
        let to = self.roll.tick(self.roll.area.right() + 20.0).max(1.0) as u32;
        let hit = self.desk.now().within(from, to).iter().rev().find(|n| self.roll.place(n, keys, holds).expand2(vec2(1.0, 0.0)).contains(at))?;
        let r = self.roll.place(hit, keys, holds);
        Some((*hit, holds && at.x > r.right() - HANDLE.min(r.width() * 0.4)))
    }

    /// Whether the selected layer's instrument sounds for as long as a key is held.
    pub(super) fn holds(&self) -> bool {
        self.stand.instrument(&self.desk.now().instrument).is_some_and(|i| i.sustain)
    }

    /// Everything the mouse does to the notes.
    pub(super) fn hands_on(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect, sheet: &music::Sheet) {
        let r = ui.interact(area, ui.scope_id().with("notes"), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "Notes"));
        let layer = self.desk.layer;
        let keys = self.pad_now().keys();
        let grid = cx.prefs.music.grid.ticks(sheet.bar());
        let (alt, add) = ui.input(|i| (i.modifiers.alt, i.modifiers.command || i.modifiers.shift));
        let step = if alt { 1 } else { grid };
        let holds = self.holds();

        if let Some(at) = r.hover_pos().filter(|_| self.roll.held.is_none()) {
            let hit = self.under(at);
            ui.set_cursor_icon(match (self.roll.tool, hit) {
                (Tool::Erase, _) => CursorIcon::Default,
                (_, Some((_, true))) => CursorIcon::ResizeHorizontal,
                (_, Some(_)) => CursorIcon::Grab,
                (Tool::Draw, _) => CursorIcon::Crosshair,
                _ => CursorIcon::Default,
            });
        }

        let Some(at) = r.interact_pointer_pos() else {
            if !ui.input(|i| i.pointer.any_down()) && !matches!(self.roll.held, Some(Held::Round { .. })) {
                self.roll.held = None;
            }
            self.notes_menu(&r, cx);
            return;
        };
        if ui.input(|i| i.pointer.primary_pressed()) && area.contains(at) {
            self.take(at, add, step, layer, keys, holds);
        }
        if r.double_clicked() && self.roll.tool == Tool::Select {
            self.roll.held = None;
            match self.under(at) {
                Some((n, _)) => {
                    let one = Picked::from([Place::of(layer, &n)]);
                    self.desk.edit("delete note", |s| s.remove(&one));
                }
                None => self.draw(at, step, layer, keys, holds),
            }
        }
        self.pull(at, step, layer, keys, sheet);
        if ui.input(|i| i.pointer.primary_released()) {
            self.roll.held = None;
        }
        if r.secondary_clicked() {
            self.roll.menu_at = Some((round_to(self.roll.tick(at.x).max(0.0) as u32, grid), self.roll.key(at.y, keys)));
            if let Some((n, _)) = self.under(at) {
                let place = Place::of(layer, &n);
                if !self.desk.picked.contains(&place) {
                    self.desk.picked = [place].into();
                }
            }
        }
        self.notes_menu(&r, cx);
    }

    /// The button went down at `at`.
    pub(super) fn take(&mut self, at: Pos2, add: bool, step: u32, layer: usize, keys: usize, holds: bool) {
        let hit = self.under(at);
        if self.roll.tool == Tool::Erase {
            let gesture = self.desk.grab();
            self.desk.picked.clear();
            self.roll.held = Some(Held::Erase { gesture, gone: Picked::new(), last: at });
            return;
        }
        match hit {
            Some((note, end)) => {
                let place = Place::of(layer, &note);
                if add {
                    if !self.desk.picked.remove(&place) {
                        self.desk.picked.insert(place);
                    }
                } else if !self.desk.picked.contains(&place) {
                    self.desk.picked = [place].into();
                }
                self.taste(note.key, note.loud);
                if self.desk.picked.contains(&place) {
                    let (gesture, picked) = (self.desk.grab(), self.desk.picked.clone());
                    self.roll.held = Some(if end { Held::Stretch { gesture, from: at, note, picked } } else { Held::Move { gesture, from: at, note, picked } });
                }
            }
            None if self.roll.tool == Tool::Draw => self.draw(at, step, layer, keys, holds),
            None => {
                if !add {
                    self.desk.picked.clear();
                }
                self.roll.held = Some(Held::Frame { tick: self.roll.tick(at.x), y: at.y, before: self.desk.picked.clone() });
            }
        }
    }

    /// A new note at the pointer, held on to for its length.
    pub(super) fn draw(&mut self, at: Pos2, step: u32, layer: usize, keys: usize, holds: bool) {
        let tick = self.roll.tick(at.x).max(0.0) as u32;
        // A bar begins in the cell that was clicked, a shape stands on the line next to it.
        let start = if holds { tick / step.max(1) * step.max(1) } else { round_to(tick, step) };
        let key = self.roll.key(at.y, keys);
        let gesture = self.desk.grab();
        let len = if step > 1 { step } else { BEAT / 4 };
        let place = self.desk.drag(gesture, "add note", |s| s.put(layer, Note::new(start, key, len)));
        self.desk.picked = place.into_iter().collect();
        self.taste(key, FULL);
        self.roll.held = Some(Held::Draw { gesture, start, key });
    }

    /// The button is down and the pointer is at `at`.
    pub(super) fn pull(&mut self, at: Pos2, step: u32, layer: usize, keys: usize, sheet: &music::Sheet) {
        let Some(held) = self.roll.held.take() else { return };
        let per = f64::from(BEAT) / f64::from(self.roll.px);
        let counts = self.key_counts();
        let held = match held {
            Held::Move { gesture, from, note, picked } => {
                // A click is not a move.
                if (at - from).length() > 3.0 || self.desk.picked != picked {
                    let to = (f64::from(note.start) + f64::from(at.x - from.x) * per).max(0.0) as u32;
                    let by = if (at.x - from.x).abs() > 3.0 { i64::from(round_to(to, step)) - i64::from(note.start) } else { 0 };
                    let by_keys = i32::from(self.roll.key(at.y, keys)) - i32::from(self.roll.key(from.y, keys));
                    let before = self.desk.picked.iter().next().map(|p| p.key);
                    self.desk.picked = self.desk.drag(gesture, "move notes", |s| s.shift(&picked, by, by_keys, |l| counts[l]));
                    let now = self.desk.picked.iter().next().map(|p| p.key);
                    if now != before
                        && let Some(k) = now
                    {
                        self.taste(k, note.loud);
                    }
                }
                Held::Move { gesture, from, note, picked }
            }
            Held::Stretch { gesture, from, note, picked } => {
                if (at.x - from.x).abs() > 2.0 {
                    let to = (f64::from(note.end()) + f64::from(at.x - from.x) * per).max(0.0) as u32;
                    let by = i64::from(round_to(to, step)) - i64::from(note.end());
                    self.desk.picked = self.desk.drag(gesture, "note length", |s| s.stretch(&picked, by, step.clamp(BEAT / 16, BEAT / 4)));
                }
                Held::Stretch { gesture, from, note, picked }
            }
            Held::Draw { gesture, start, key } => {
                let cell = if step > 1 { step } else { BEAT / 4 };
                let end = self.roll.tick(at.x).max(0.0) as u32;
                let len = end.saturating_sub(start).div_ceil(cell).max(1) * cell;
                let now = self.roll.key(at.y, keys);
                if now != key {
                    self.taste(now, FULL);
                }
                let place = self.desk.drag(gesture, "add note", |s| s.put(layer, Note::new(start, now, len)));
                self.desk.picked = place.into_iter().collect();
                Held::Draw { gesture, start, key: now }
            }
            Held::Erase { gesture, mut gone, last } => {
                // Quick strokes skip pixels, not notes.
                let steps = ((at - last).length() / 4.0).ceil().max(1.0) as usize;
                for i in 0..=steps {
                    let p = last + (at - last) * (i as f32 / steps as f32);
                    if let Some((n, _)) = self.under(p) {
                        gone.insert(Place::of(layer, &n));
                    }
                }
                if !gone.is_empty() {
                    self.desk.drag(gesture, "erase notes", |s| s.remove(&gone));
                }
                Held::Erase { gesture, gone, last: at }
            }
            Held::Frame { tick, y, before } => {
                let frame = Rect::from_two_pos(pos2(self.roll.x(tick), y), at);
                if frame.width() > 3.0 || frame.height() > 3.0 {
                    let holds = self.holds();
                    let ticks = (self.roll.tick(frame.left()) - f64::from(REACH)).max(0.0) as u32..self.roll.tick(frame.right() + 20.0).max(1.0) as u32;
                    let found = sheet.layers[layer].within(ticks.start, ticks.end).iter().filter(|n| self.roll.place(n, keys, holds).intersects(frame));
                    self.desk.picked = before.iter().copied().chain(found.map(|n| Place::of(layer, n))).collect();
                }
                Held::Frame { tick, y, before }
            }
            other => other,
        };
        self.roll.held = Some(held);
    }

    pub(super) fn notes_menu(&mut self, r: &egui::Response, cx: &mut Cx) {
        let some = !self.desk.picked.is_empty();
        let others: Vec<(usize, String)> = (0..self.desk.sheet().layers.len()).filter(|i| *i != self.desk.layer).map(|i| (i, self.layer_name(i))).collect();
        r.context_menu(|ui| {
            let item = |ui: &mut egui::Ui, on: bool, text: &str, keys: &str| ui.add_enabled(on, egui::Button::new(text).shortcut_text(keys)).clicked();
            if item(ui, some, "Cut", "Ctrl+X") {
                self.copy_picked(cx);
                self.delete_picked();
            }
            if item(ui, some, "Copy", "Ctrl+C") {
                self.copy_picked(cx);
            }
            if item(ui, !self.desk.clip.is_empty(), "Paste here", "") {
                let at = self.roll.menu_at.map_or(0, |m| m.0);
                self.paste(at);
            }
            if item(ui, some, "Duplicate", "Ctrl+D") {
                self.duplicate();
            }
            if item(ui, some, "Delete", "Delete") {
                self.delete_picked();
            }
            ui.separator();
            if item(ui, true, "Select all of this layer", "Ctrl+A") {
                self.desk.picked = self.desk.all_of_layer();
            }
            if item(ui, some, "Go round in the selection", "") {
                self.round_selection();
            }
            if some && !others.is_empty() {
                ui.menu_button("Move to layer", |ui| {
                    for (i, name) in &others {
                        if ui.button(name).clicked() {
                            let (picked, keys) = (self.desk.picked.clone(), self.key_counts()[*i]);
                            let now = self.desk.edit("move to layer", |s| s.to_layer(&picked, *i, keys));
                            self.desk.layer = *i;
                            self.desk.picked = now;
                        }
                    }
                });
            }
            ui.separator();
            let bar = self.desk.sheet().bar();
            let at = self.roll.menu_at.map_or(0, |m| m.0) / bar * bar;
            if item(ui, true, "Insert an empty bar here", "") {
                self.desk.edit("insert a bar", |s| s.insert_time(at, i64::from(bar)));
            }
            if item(ui, true, "Take this bar out", "") {
                self.desk.edit("take out a bar", |s| s.insert_time(at, -i64::from(bar)));
            }
        });
    }
}
