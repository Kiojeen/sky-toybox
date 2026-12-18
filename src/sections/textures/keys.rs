//! The keyboard and dropped files in the texture section.

use super::*;

impl Textures {
    pub(super) fn keys(&mut self, cx: &mut Cx) {
        let ctx = cx.ctx;
        if egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        if self.mode == Mode::Atlas {
            if self.atlas.keys(cx) {
                self.set_mode(Mode::Library, cx);
            }
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        // Enter and Space press the focused button, and the arrows move between buttons.
        let free = ctx.memory(|m| m.focused().is_none());
        for e in ctx.input(|i| i.events.clone()) {
            let (key, m) = match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => (key, modifiers),
                egui::Event::Copy => (Key::C, egui::Modifiers::COMMAND),
                _ => continue,
            };
            if m.command {
                match key {
                    Key::F => self.focus_search = true,
                    Key::B => self.ask_batch(if self.marked.is_empty() { BatchScope::Listed } else { BatchScope::Marked }),
                    Key::C if !typing && self.mode == Mode::Viewer => self.copy_picture(cx),
                    Key::D if !typing => {
                        if let Some(i) = self.selected {
                            self.toggle_favourite(i, cx);
                        }
                    }
                    Key::A if !typing && self.mode == Mode::Library => self.marked = self.listed(cx),
                    _ => {}
                }
                continue;
            }
            if typing || m.alt {
                continue;
            }
            match key {
                Key::ArrowLeft if free => self.step(-1, 0, cx),
                Key::ArrowRight if free => self.step(1, 0, cx),
                Key::ArrowUp if free => self.step(0, -1, cx),
                Key::ArrowDown if free => self.step(0, 1, cx),
                Key::Enter if free && self.mode == Mode::Library => {
                    if let Some(i) = self.selected {
                        self.open(i, cx);
                    }
                }
                Key::Escape => self.leave_one(cx),
                _ if self.mode == Mode::Viewer => self.viewer_key(key, cx),
                _ => {}
            }
        }
    }

    /// Escape: out of the innermost thing.
    fn leave_one(&mut self, cx: &mut Cx) {
        if self.view.crop_tool || self.view.pick_key {
            (self.view.crop_tool, self.view.pick_key, self.crop_from) = (false, false, None);
        } else if self.view.compare != CompareMode::Off && self.mode == Mode::Viewer {
            self.set_compare(CompareMode::Off, self.view.compare_source);
        } else if self.mode == Mode::Viewer {
            self.set_mode(Mode::Library, cx);
        } else {
            self.marked.clear();
        }
    }

    fn viewer_key(&mut self, key: Key, cx: &mut Cx) {
        let zoom = |v: &mut ViewState, by: f32| v.zoom = (v.zoom * by).clamp(*view::ZOOM.start(), *view::ZOOM.end());
        let v = &mut self.view;
        match key {
            Key::F => v.fit_pending = true,
            Key::Num0 => v.zoom = 1.0,
            Key::Plus | Key::Equals => zoom(v, 1.25),
            Key::Minus => zoom(v, 0.8),
            Key::R => v.isolate(0),
            Key::G => v.isolate(1),
            Key::B => v.isolate(2),
            Key::A => v.isolate(3),
            Key::C => v.channels = [true; 4],
            Key::T => self.toggle_tile(),
            Key::P => self.toggle_grid(cx),
            Key::I => v.invert = !v.invert,
            Key::H => v.false_color = !v.false_color,
            Key::N => {
                v.normal = match v.normal {
                    NormalView::Off => NormalView::Rebuilt,
                    NormalView::Rebuilt => NormalView::Lit,
                    NormalView::Lit => NormalView::Off,
                }
            }
            Key::OpenBracket => self.change_mip(-1, cx),
            Key::CloseBracket => self.change_mip(1, cx),
            Key::PageUp => self.change_surface(-1, cx),
            Key::PageDown => self.change_surface(1, cx),
            _ => {}
        }
    }

    pub(super) fn can_export(&self) -> bool {
        match self.mode {
            Mode::Atlas => self.atlas.can_export(),
            Mode::Library => self.items.is_some(),
            Mode::Viewer => self.current.is_some(),
        }
    }

    /// Ctrl+E and the button in the top bar.
    pub(super) fn export_now(&mut self, cx: &mut Cx) {
        match (self.mode, self.selected) {
            (Mode::Atlas, _) => self.atlas.export_now(cx),
            (Mode::Library, _) if !self.marked.is_empty() => self.ask_batch(BatchScope::Marked),
            (Mode::Library, Some(i)) => self.export_item(i, cx),
            (Mode::Viewer, Some(_)) => self.export_current(cx),
            _ => self.ask_batch(BatchScope::Listed),
        }
    }

    /// A picture dropped on the viewer repaints the open texture; atlases, Lua files and
    /// pictures dropped on the editor open there.
    pub(super) fn take_files(&mut self, cx: &mut Cx) {
        let files: Vec<PathBuf> = cx.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if files.is_empty() {
            return;
        }
        let lua = files.iter().any(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("lua") || e == data::game::texture::atlas::project::PROJECT_EXT));
        if lua || self.mode == Mode::Atlas {
            self.set_mode(Mode::Atlas, cx);
            self.atlas.take_files(files, cx);
        } else if let (Mode::Viewer, Some((_, entry))) = (self.mode, self.selected_texture()) {
            self.replace_with(entry, files[0].clone(), cx);
        } else {
            cx.notes.info("Open a texture first, then drop your picture on it");
        }
    }
}
