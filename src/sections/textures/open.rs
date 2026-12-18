//! Opening a texture: which one is shown, loading it, comparing, and the pictures that come back.

use super::*;

impl Textures {
    pub(super) fn show_named(&mut self, name: &str, cx: &mut Cx) {
        let Some(items) = self.items.clone() else {
            self.wanted = Some(name.to_owned());
            return;
        };
        match items.find(name) {
            Some(i) => self.open(i, cx),
            None => cx.notes.error(format!("{name} is not among this game's textures")),
        }
    }

    // ---- the picture in the viewer ----

    pub(super) fn select(&mut self, i: usize, cx: &mut Cx) {
        if self.selected == Some(i) && (self.mode != Mode::Viewer || self.current.as_ref().is_some_and(|c| c.item == i)) {
            return;
        }
        self.selected = Some(i);
        if self.mode == Mode::Viewer {
            self.load_selected(cx);
        }
    }

    pub(super) fn open(&mut self, i: usize, cx: &mut Cx) {
        (self.selected, self.reveal) = (Some(i), true);
        self.set_mode(Mode::Viewer, cx);
    }

    pub(super) fn set_mode(&mut self, mode: Mode, cx: &mut Cx) {
        self.reveal |= mode != self.mode;
        self.mode = mode;
        if mode == Mode::Viewer && self.selected.is_some() && self.current.as_ref().map(|c| c.item) != self.selected {
            self.load_selected(cx);
        }
    }

    /// Opens the selection as a new picture: view settings and adjustments that belonged to
    /// the one before are gone.
    fn load_selected(&mut self, cx: &mut Cx) {
        let (Some(i), Some(items)) = (self.selected, self.items.clone()) else { return };
        self.view.reset_for_new_image();
        if !self.out.keep_edits {
            self.edits = Edits::default();
        }
        if self.view.compare == CompareMode::Off {
            self.compare = None;
        }
        (self.trouble, self.crop_from) = (None, None);
        cx.prefs.textures.push_recent(&items.items[i].key);
        self.reload(cx);
    }

    /// Reads the selection again: another mip, layer or picture of the same texture.
    pub(super) fn reload(&mut self, cx: &mut Cx) {
        let (Some(i), Some(items)) = (self.selected, self.items.clone()) else { return };
        let it = &items.items[i];
        let mine = picture_for(&items.catalog.entries[it.entry], &cx.session.project.repaints).filter(|_| !it.is_sprite()).cloned();
        self.shown_picture.clone_from(&mine);
        if self.mode != Mode::Viewer && self.current.is_none() {
            return;
        }
        let Some(loads) = &mut self.loads else { return };
        loads.forget_adjustment();
        loads.request(0, &items, i, mine.filter(|_| !self.view.before), self.view.mip, self.view.surface);
        if self.view.compare != CompareMode::Off {
            self.request_b();
        }
    }

    fn request_b(&mut self) {
        let (Some(i), Some(items), Some(loads)) = (self.selected, &self.items, &mut self.loads) else { return };
        match self.view.compare_source {
            CompareSource::Original => loads.request(1, items, i, None, self.view.mip, self.view.surface),
            CompareSource::Item(b) => loads.request(1, items, b, None, 0, 0),
        }
    }

    pub(super) fn set_compare(&mut self, mode: CompareMode, source: CompareSource) {
        // Side by side halves the room for each picture.
        self.view.fit_pending |= (mode == CompareMode::SideBySide) != (self.view.compare == CompareMode::SideBySide);
        let again = self.compare.is_none() || source != self.view.compare_source;
        (self.view.compare, self.view.compare_source) = (mode, source);
        if mode == CompareMode::Off {
            self.compare = None;
        } else if again {
            self.request_b();
        }
    }

    /// The adjustments changed: shows them.
    pub(super) fn adjust(&mut self, cx: &Cx) {
        if let (Some(l), Some(c)) = (&mut self.loads, &self.current) {
            l.adjust(c, &self.edits, cx.ctx, cx.gpu);
        }
    }

    pub(super) fn change_mip(&mut self, by: i64, cx: &mut Cx) {
        let Some(c) = &self.current else { return };
        let to = (self.view.mip as i64 + by).clamp(0, c.decoded.mip_count.max(1) as i64 - 1) as usize;
        if to != self.view.mip {
            self.view.mip = to;
            self.reload(cx);
        }
    }

    pub(super) fn change_surface(&mut self, by: i64, cx: &mut Cx) {
        let Some(c) = &self.current else { return };
        let to = (self.view.surface as i64 + by).clamp(0, c.decoded.surface_count.max(1) as i64 - 1) as usize;
        if to != self.view.surface {
            self.view.surface = to;
            self.reload(cx);
        }
    }

    /// Takes in what the workers finished.
    pub(super) fn poll_pictures(&mut self, cx: &mut Cx) {
        let Some(loads) = &mut self.loads else { return };
        for l in loads.finished() {
            match (l.slot, l.result) {
                (0, Ok(r)) => {
                    gpu::place(cx.gpu, 0, r.uploaded);
                    let old = self.current.as_ref().filter(|c| c.item == l.item).map(|c| c.shown().width.max(1) as f32);
                    let wide = r.raw.width.max(1) as f32;
                    self.current = Some(Current { item: l.item, painted: l.painted, decoded: r.decoded, raw: r.raw, edited: None, stats: r.stats });
                    self.trouble = None;
                    if let Some(old) = old.filter(|o| *o != wide && self.edits.is_identity()) {
                        // Another mip covers the same part of the view.
                        self.view.zoom *= old / wide;
                        self.view.center *= wide / old;
                    }
                    if !self.edits.is_identity() {
                        self.adjust(cx);
                    }
                }
                (0, Err(e)) => {
                    (self.current, self.hover) = (None, None);
                    self.trouble = Some(format!("{e:#}"));
                }
                (_, Ok(r)) => {
                    gpu::place(cx.gpu, 1, r.uploaded);
                    (self.compare, self.single_b) = (Some(r.raw), r.decoded.single_channel);
                }
                (_, Err(e)) => {
                    (self.compare, self.view.compare) = (None, CompareMode::Off);
                    cx.notes.error(format!("Nothing to compare with: {e:#}"));
                }
            }
        }
        let Some(loads) = &mut self.loads else { return };
        let (resized, again) = loads.adjusted(&mut self.current, cx.gpu);
        self.view.fit_pending |= resized;
        if again {
            self.adjust(cx);
        }
    }

    pub(super) fn edit_atlas(&mut self, i: usize, cx: &mut Cx) {
        let Some(items) = self.items.clone() else { return };
        let it = &items.items[i];
        let sprite = it.is_sprite().then(|| it.name.clone());
        self.atlas.open_game(&items.catalog.entries[it.entry].stem, sprite, cx);
        self.set_mode(Mode::Atlas, cx);
    }
}
