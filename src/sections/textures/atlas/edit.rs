//! Changing the regions of the open sheet: the tools, the keys and the history.

use super::*;

impl Editor {
    /// Changes the selected regions as one undo step.
    pub(super) fn edit_selected(&mut self, label: &'static str, merge: Merge, mut f: impl FnMut(&mut Region, (u32, u32))) {
        let ids = self.selected.clone();
        let Some(s) = self.project.sheet_mut() else { return };
        let size = s.size;
        s.edit(label, merge, |regions| regions.iter_mut().filter(|r| ids.contains(&r.id)).for_each(|r| f(r, size)));
    }

    pub(super) fn delete(&mut self) {
        let ids = std::mem::take(&mut self.selected);
        if let (Some(s), false) = (self.project.sheet_mut(), ids.is_empty()) {
            s.edit("Delete", Merge::No, |r| r.retain(|r| !ids.contains(&r.id)));
        }
    }

    /// Copies the selected regions a little down and right, under new names.
    pub(super) fn duplicate(&mut self) {
        let Some(s) = self.project.sheet() else { return };
        let size = s.size;
        let originals: Vec<Region> = self.selected.iter().filter_map(|&id| s.region(id)).cloned().collect();
        let mut copies: Vec<Region> = Vec::new();
        for r in originals {
            let mut c = r.clone();
            c.def.name = unique_name(&r.def.name, |n| self.project.name_taken(n, None) || copies.iter().any(|c| c.def.name == n));
            (c.id, c.from, c.def.line) = (new_id(), None, None);
            let px = r.def.px(size.0, size.1);
            let by = |lo: f64, hi: f64, max: u32| if hi + 8.0 <= f64::from(max) { 8.0 } else { -lo.min(8.0) };
            let (dx, dy) = (by(px[0], px[2], size.0), by(px[1], px[3], size.1));
            c.def.set_px([px[0] + dx, px[1] + dy, px[2] + dx, px[3] + dy], size.0, size.1);
            copies.push(c);
        }
        if copies.is_empty() {
            return;
        }
        self.selected = copies.iter().map(|c| c.id).collect();
        self.reveal = true;
        if let Some(s) = self.project.sheet_mut() {
            s.edit("Duplicate", Merge::No, |r| r.extend(copies));
        }
    }

    /// Shrinks the selected regions to their visible pixels.
    pub(super) fn trim(&mut self, cx: &mut Cx) {
        let Some(px) = self.project.sheet().and_then(|s| s.pixels()).cloned() else { return };
        let mut empty = 0;
        self.edit_selected("Trim", Merge::No, |r, size| match px.trim_rect(r.def.pixel_rect(size.0, size.1)) {
            Some(t) => r.def.set_px([t.x, t.y, t.x + t.w, t.y + t.h].map(f64::from), size.0, size.1),
            None => empty += 1,
        });
        if empty > 0 {
            cx.notes.info(format!("{} with nothing visible stayed as before", sprites(empty)));
        }
    }

    /// Adds a region and starts naming it.
    pub fn add_region(&mut self, px: [f64; 4]) {
        let name = self.project.free_name("NewSprite");
        let Some(s) = self.project.sheet_mut() else { return };
        let mut def = RegionDef::from_pixels(&name, &s.name, PixelRect { x: 0, y: 0, w: 1, h: 1 }, s.size.0, s.size.1);
        def.set_px(px, s.size.0, s.size.1);
        let r = Region::new(def);
        self.selected = vec![r.id];
        s.edit("Add sprite", Merge::No, |list| list.push(r));
        self.reveal = true;
        self.start_rename();
    }

    pub(super) fn start_rename(&mut self) {
        if let Some(r) = self.primary() {
            self.rename = Rename { id: r.id, text: r.def.name.clone(), focus: true };
            self.dock.reveal(P::Sprite, Edge::Right);
        }
    }

    pub fn step_history(&mut self, redo: bool, cx: &mut Cx) {
        let what = self.history()[usize::from(redo)].take();
        let Some((s, what)) = self.project.sheet_mut().zip(what) else { return };
        let size = s.size;
        let done = if redo { s.redo() } else { s.undo() };
        self.view.fit |= done && s.size != size;
        cx.notes.info(format!("{} {what}", if redo { "Redid" } else { "Undid" }));
        (self.rename, self.typed_hex) = (Rename::default(), None);
    }

    pub(super) fn copy_lua(&mut self, cx: &mut Cx) {
        let Some(s) = self.project.sheet() else { return };
        let defs = defs_for_export(s);
        let lines: Vec<String> = defs.iter().zip(s.regions()).filter(|(_, r)| self.selected.contains(&r.id)).map(|(d, _)| region_line(d)).collect();
        if lines.is_empty() {
            return;
        }
        cx.ctx.copy_text(lines.join("\n"));
        cx.notes.info(if lines.len() == 1 { "Copied the Lua line".to_owned() } else { format!("Copied {} Lua lines", lines.len()) });
    }

    /// Selects the sprite `by` places away in the list.
    pub(super) fn step(&mut self, by: i64, cx: &Cx) {
        let order = self.order(cx);
        let Some(last) = order.len().checked_sub(1) else { return };
        let at = self.selected.last().and_then(|id| order.iter().position(|o| o == id));
        let next = at.map_or(0, |i| (i as i64 + by).clamp(0, last as i64) as usize);
        self.selected = vec![order[next]];
        (self.reveal, self.focus_selection) = (true, true);
    }

    pub(super) fn nudge(&mut self, by: Vec2) {
        self.edit_selected("Move", Merge::Field(field::NUDGE), |r, size| {
            let p = canvas::moved(r.def.px(size.0, size.1), f64::from(by.x), f64::from(by.y), false, size);
            r.def.set_px(p, size.0, size.1);
        });
    }

    /// Returns true when Escape had nothing left to close: the editor may be left.
    pub fn keys(&mut self, cx: &mut Cx) -> bool {
        let typing = cx.ctx.egui_wants_keyboard_input();
        let mut leave = false;
        let browsing = self.browsing();
        for e in cx.ctx.input(|i| i.events.clone()) {
            match e {
                // The sheet behind the gallery is out of sight, so nothing happens to it.
                egui::Event::Copy if browsing => {}
                egui::Event::Key { key, modifiers, .. } if browsing && !matches!(key, Key::Escape | Key::G) && !(key == Key::F && modifiers.command) => {}
                egui::Event::Copy if !typing => self.copy_lua(cx),
                egui::Event::Paste(text) if !typing => self.paste.load(None, text),
                egui::Event::Key { key, pressed: true, modifiers, .. } => leave |= self.key(key, modifiers, typing, cx),
                _ => {}
            }
        }
        leave
    }

    pub(super) fn key(&mut self, key: Key, m: egui::Modifiers, typing: bool, cx: &mut Cx) -> bool {
        let prefs = &mut cx.prefs.textures.atlas;
        let far = if m.shift { 10.0 } else { 1.0 };
        match (m.command, key) {
            (true, Key::F) => {
                self.focus_search = true;
                self.dock.reveal(P::Sprites, Edge::Left);
            }
            _ if typing => {}
            (true, Key::A) => self.selected = self.order(cx),
            (true, Key::D) => self.duplicate(),
            (false, Key::F2) => self.start_rename(),
            (false, Key::Delete | Key::Backspace) => self.delete(),
            (false, Key::ArrowUp | Key::ArrowLeft) if self.selected.is_empty() => self.step(-1, cx),
            (false, Key::ArrowDown | Key::ArrowRight) if self.selected.is_empty() => self.step(1, cx),
            (false, Key::ArrowLeft) => self.nudge(Vec2::new(-far, 0.0)),
            (false, Key::ArrowRight) => self.nudge(Vec2::new(far, 0.0)),
            (false, Key::ArrowUp) => self.nudge(Vec2::new(0.0, -far)),
            (false, Key::ArrowDown) => self.nudge(Vec2::new(0.0, far)),
            (false, Key::OpenBracket) => self.step(-1, cx),
            (false, Key::CloseBracket) => self.step(1, cx),
            (false, Key::G) => self.gallery.on = !self.gallery.on && self.project.sheet().is_some(),
            (false, Key::V) => self.tool = Tool::Select,
            (false, Key::N) => self.tool = if self.tool == Tool::Add { Tool::Select } else { Tool::Add },
            (false, Key::F) if m.shift => self.focus_selection = true,
            (false, Key::F) => self.view.fit = true,
            (false, Key::Num0) => self.view.zoom = 1.0,
            (false, Key::Plus | Key::Equals) => self.view.zoom_by(1.25),
            (false, Key::Minus) => self.view.zoom_by(0.8),
            (false, Key::T) => prefs.tints = !prefs.tints,
            (false, Key::U) => self.show_unused = !self.show_unused,
            (false, Key::O) => prefs.outlines = !prefs.outlines,
            (false, Key::L) => prefs.names = !prefs.names,
            (false, Key::P) => prefs.grid = !prefs.grid,
            (false, Key::Escape) => return self.escape(),
            _ => {}
        }
        false
    }

    /// Leaves the gallery for the open sheet. Else cancels the drag, then the tool, then closes the sprite finder, then deselects.
    fn escape(&mut self) -> bool {
        if self.gallery.on && self.project.sheet().is_some() {
            self.gallery.on = false;
        } else if let Some(drag) = &mut self.drag {
            let was = std::mem::replace(drag, canvas::Drag::Cancelled);
            if let canvas::Drag::Move { key, .. } | canvas::Drag::Resize { key, .. } = was
                && let Some(s) = self.project.sheet_mut()
            {
                s.cancel_drag(key);
            }
        } else if self.tool == Tool::Add {
            self.tool = Tool::Select;
        } else if self.detect.open {
            self.detect.open = false;
        } else if !self.selected.is_empty() {
            self.selected.clear();
        } else {
            return true;
        }
        false
    }
}
