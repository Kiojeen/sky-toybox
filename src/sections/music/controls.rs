//! Playing, recording, the keyboard, and the questions other sections ask of the room.

use super::*;

impl Room {
    pub(super) fn finish(&self, cx: &Cx) -> music::record::Finish {
        stand::finish(cx.prefs.music.tidy, cx.prefs.music.replace, self.desk.sheet())
    }

    /// Stops whatever runs. A recording is kept and selected.
    pub fn stop(&mut self, cx: &Cx) {
        self.wait = None;
        let how = self.finish(cx);
        if let Some(notes) = self.stand.stop(&mut self.desk, how) {
            self.desk.picked = notes;
        }
    }

    pub fn toggle_play(&mut self, cx: &mut Cx) {
        if self.stand.is_playing() || self.wait.is_some() {
            self.stop(cx);
            return;
        }
        if self.stand.practice == Practice::Listen {
            if self.desk.sheet().count() == 0 {
                cx.notes.info(if ui::form::touch(cx.ctx) { "There is nothing to play yet. Record something with the red button, or open one under Sheets" } else { "There is nothing to play yet. Record something with R, or open one of the sheets on the left" });
                return;
            }
        } else if self.desk.now().notes.is_empty() {
            cx.notes.info("This layer has no notes to practise. Choose another one in the Timeline panel");
            return;
        }
        self.wait = Some(Wait::Play);
        self.begin(cx);
    }

    pub fn toggle_record(&mut self, cx: &mut Cx) {
        let on = self.stand.is_recording() || self.wait == Some(Wait::Record);
        if self.stand.is_playing() || on {
            self.stop(cx);
        }
        if !on {
            self.wait = Some(Wait::Record);
            self.begin(cx);
        }
    }

    /// Starts what waits, once the recordings of the instruments are there.
    pub(super) fn begin(&mut self, cx: &mut Cx) {
        let Some(what) = self.wait else { return };
        if self.stand.all.is_none() || self.desk.sheet().layers.iter().any(|l| self.stand.is_loading(&l.instrument)) {
            if self.stand.problem.is_some() || cx.lib.root.is_none() {
                self.wait = None;
            }
            return;
        }
        self.wait = None;
        // One thing at a time is heard.
        cx.audio.player.sound.pause();
        cx.audio.player.mix.pause();
        match what {
            Wait::Play => self.stand.play(&self.desk, cx.prefs.music.click),
            Wait::Record => {
                self.desk.picked.clear();
                self.stand.record(&self.desk, cx.prefs.music.count_in);
            }
        }
    }

    /// To the start of the part to go round in, or of the sheet.
    pub fn to_start(&mut self) {
        let at = self.stand.around(self.desk.sheet()).map_or(0, |r| r.0);
        self.stand.seek(f64::from(at));
    }


    pub(super) fn keys(&mut self, cx: &mut Cx) {
        let ctx = cx.ctx;
        if ctx.egui_wants_keyboard_input() || ctx.any_popup_open() || self.files.is_asking() || self.game.rebinding.is_some() {
            return;
        }
        let key = |k: Key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let with = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if Keys::hit(ctx, &cx.prefs.keys.play) {
            self.toggle_play(cx);
        }
        // Longer chords first: egui matches a chord even when more modifiers are held.
        if with(Modifiers::COMMAND, Key::A) {
            self.desk.picked = self.desk.all_of_layer();
        }
        if with(Modifiers::COMMAND, Key::D) {
            self.duplicate();
        }
        for (k, steps) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
            if with(Modifiers::SHIFT, k) {
                self.stretch(cx, steps);
            }
            if key(k) {
                self.nudge(cx, steps, 0);
            }
        }
        for (k, by) in [(Key::ArrowUp, 1), (Key::ArrowDown, -1)] {
            if key(k) {
                self.nudge(cx, 0, by);
            }
        }
        if key(Key::Delete) || key(Key::Backspace) {
            self.delete_picked();
        }
        if key(Key::R) {
            self.toggle_record(cx);
        }
        if key(Key::G) {
            self.stand.looping = !self.stand.looping;
        }
        if key(Key::T) {
            cx.prefs.music.click = !cx.prefs.music.click;
        }
        if key(Key::Q) {
            self.quantise(cx);
        }
        for (k, t) in [(Key::V, Tool::Select), (Key::B, Tool::Draw), (Key::E, Tool::Erase)] {
            if key(k) {
                self.roll.tool = t;
            }
        }
        if key(Key::Z) {
            self.roll.whole();
        }
        if key(Key::Plus) || key(Key::Equals) {
            self.roll.zoom(1.4, None);
        }
        if key(Key::Minus) {
            self.roll.zoom(1.0 / 1.4, None);
        }
        if key(Key::Home) {
            self.to_start();
        }
        if key(Key::Escape) {
            if self.midi.learning.is_some() {
                self.midi.learning = None;
            } else if self.stand.is_recording() {
                self.throw_away(cx);
            } else if !self.desk.picked.is_empty() {
                self.desk.picked.clear();
            } else {
                self.stop(cx);
            }
        }
        let mut text = None;
        let (mut copy, mut cut) = (false, false);
        ctx.input(|i| {
            for e in &i.events {
                match e {
                    egui::Event::Copy => copy = true,
                    egui::Event::Cut => cut = true,
                    egui::Event::Paste(t) => text = Some(t.clone()),
                    _ => {}
                }
            }
        });
        if copy || cut {
            self.copy_picked(cx);
        }
        if cut {
            self.delete_picked();
        }
        if let Some(t) = text {
            let mine = |s: &str| s.split_whitespace().collect::<String>();
            if !self.desk.clip.is_empty() && mine(&t) == mine(&self.desk.clip_text) {
                self.paste(self.stand.position().max(0.0) as u32);
            } else {
                self.paste_text(cx, &t);
            }
        }
    }

    /// Ends a recording without keeping it.
    pub fn throw_away(&mut self, cx: &Cx) {
        if self.stand.is_recording() {
            self.stand.mode = Mode::Playing;
            self.stop(cx);
            self.stand.rewind();
        }
    }


    pub(super) fn answer(&mut self, cx: &mut Cx) {
        match &self.asked {
            None => {}
            Some(Action::OpenSheet(p)) => {
                let p = p.clone();
                self.asked = None;
                self.open_path(cx, &p);
            }
            Some(Action::OpenProjectSheet(id)) => {
                let id = *id;
                self.asked = None;
                self.open_in_project(cx, id);
            }
            Some(_) if self.stand.all.is_none() => {
                if self.stand.problem.is_some() || cx.lib.root.is_none() {
                    self.asked = None;
                }
            }
            Some(Action::Instrument(id)) => {
                let id = id.clone();
                self.asked = None;
                self.choose(cx, &id);
                self.want = Some(P::Instruments);
            }
            Some(Action::PlayOnPad { bank, name }) => {
                let all = self.stand.all.clone();
                let found = all.as_ref().and_then(|a| a.playing(a.index().find(bank, name)?).map(|(i, key)| (i.id.clone(), i.title.clone(), key)));
                self.asked = None;
                match found {
                    Some((id, title, key)) => {
                        self.choose(cx, &id);
                        self.show = Show::Pad;
                        self.want = Some(P::Instruments);
                        if let Some(k) = key {
                            self.pad.last = Some(k as u8);
                            self.pad.flash(k as u8);
                        }
                        cx.notes.info(format!("{title} is on the pad"));
                    }
                    None => cx.notes.info("No instrument plays this sound"),
                }
            }
            Some(_) => self.asked = None,
        }
    }
}
