//! What stands over the pad: the sheet's name, playing and recording, the instrument with its
//! musical key, tempo and speed, and a line that says what is going on.

use super::desk::Home;
use super::panels::{SPEED, line_in};
use super::prefs::Labels;
use super::shelf::describe;
use super::stand::Practice;
use super::{P, Room, Show, part};
use crate::core::Cx;
use crate::sections::audio::time;
use egui::{Align, Align2, Color32, Layout, Rect, Sense, Stroke, StrokeKind, UiBuilder, pos2, vec2};
use ui::icon::{Icon, icon_button, icon_toggle, paint_icon};
use ui::{Form, palette};
use ui::theme::{Type, space};
use ui::widgets::{paint_text, progress_bar, segmented};

const HEADING: f32 = 46.0;
const TRANSPORT: f32 = 42.0;
const HANDS: f32 = 38.0;
const SAYS: f32 = 30.0;
/// The same rows under the pad of a phone, where thumbs are.
const THUMBS: f32 = 60.0;
const THUMB: f32 = 46.0;
/// Height of the middle under which the words make room for the keys.
const LOW: f32 = 300.0;
/// Seconds from a key to its sound that somebody who plays notices. With a cable it is 0.02.
const LATE: f32 = 0.08;
/// What can be written on the keys.
pub const LABELS: [(Labels, &str); 4] = [(Labels::Keys, "Computer keys"), (Labels::Notes, "Notes (C4)"), (Labels::Places, "Places (A1)"), (Labels::None, "Nothing")];

/// A button of the transport. `fill` is its colour when it stands out.
fn big(ui: &mut egui::Ui, icon: Icon, size: egui::Vec2, fill: Option<Color32>, ink: Color32, name: &str, tip: &str) -> bool {
    let p = palette();
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let base = fill.unwrap_or(p.widget);
    let face = if r.hovered() { base.lerp_to_gamma(p.text, 0.12) } else { base };
    ui.painter().rect_filled(rect, 4.0, face);
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.5, p.focus), StrokeKind::Outside);
    }
    paint_icon(ui.painter(), Rect::from_center_size(rect.center(), vec2(16.0, 16.0) * (size.y / 28.0).min(1.4)), icon, ink);
    r.on_hover_text(tip).clicked()
}

/// The loudness of the whole app: a slider and a button for silence, or a button that shows it.
fn volume(ui: &mut egui::Ui, cx: &mut Cx, loud: &mut f32, folded: bool) {
    ui.spacing_mut().item_spacing.x = space::XS;
    let v = &mut cx.prefs.volume;
    let slider = |ui: &mut egui::Ui, v: &mut f32| ui::widgets::slider(ui, v, 0.0..=1.0, false).on_hover_text(format!("Volume {:.0}%", *v * 100.0));
    let muted = *v <= 0.0;
    let icon = if muted { Icon::Mute } else { Icon::Speaker };
    if folded {
        let r = icon_button(ui, icon, "Volume");
        egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.spacing_mut().slider_width = 180.0;
            slider(ui, v);
            if let Some(why) = cx.audio.player.status().problem {
                ui.label(Type::Caption.text(format!("No sound output: {why}")).color(palette().warn()));
            }
        });
        return;
    }
    ui.spacing_mut().slider_width = 84.0;
    slider(ui, v);
    if icon_button(ui, icon, if muted { "Sound on" } else { "Silence" }).clicked() {
        if muted {
            *v = *loud;
        } else {
            (*loud, *v) = (*v, 0.0);
        }
    }
    if let Some(why) = cx.audio.player.status().problem {
        ui.label(Type::Caption.text("No sound output").color(palette().warn())).on_hover_text(why);
    }
}

fn row(ui: &mut egui::Ui, name: &str, rect: Rect) -> egui::Ui {
    let mut c = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect.shrink2(vec2(space::M, 0.0))).layout(Layout::left_to_right(Align::Center)));
    c.set_clip_rect(rect.intersect(ui.clip_rect()));
    c.spacing_mut().item_spacing.x = space::XS;
    c
}

impl Room {
    /// Draws the bars at the top of `rect` and returns what is left.
    pub fn head(&mut self, ui: &mut egui::Ui, cx: &mut Cx, rect: Rect) -> Rect {
        if Form::now(ui.ctx()) == Form::Tall {
            return self.around_thumbs(ui, cx, rect);
        }
        let mut y = rect.top();
        let mut band = |h: f32| {
            y += h;
            Rect::from_min_max(pos2(rect.left(), y - h), pos2(rect.right(), y))
        };
        // In a low window the pad needs the room more than the words do. The Sheets panel has the
        // name, and the View menu the way to the pages.
        let words = rect.height() >= LOW;
        let heading = band(if words { HEADING } else { 4.0 });
        let (transport, hands) = if Form::now(ui.ctx()) == Form::Low && rect.width() > 560.0 {
            // Held sideways there is width to spare and no height.
            let row = band(TRANSPORT);
            row.split_left_right_at_x(row.left() + 310.0)
        } else {
            (band(TRANSPORT), band(HANDS))
        };
        // What has to be known while it goes on is said all the same.
        let says_now = words || self.stand.is_recording() || self.stand.lesson().is_some() || self.stand.failed.contains_key(&self.desk.now().instrument);
        let says = band(if says_now || self.show != Show::Pad { SAYS } else { 0.0 });
        if words {
            self.heading(&mut part(ui, "heading", heading), cx, heading);
        }
        self.transport(&mut row(ui, "transport", transport), cx);
        self.hands_row(&mut row(ui, "hands", hands), cx);
        ui.painter().hline(rect.x_range(), hands.bottom() - 0.5, Stroke::new(1.0, palette().hairline));
        if self.show == Show::Pages {
            self.pages_bar(&mut row(ui, "pages-bar", says), cx);
        } else if self.show == Show::Score {
            self.score_bar(&mut row(ui, "score-bar", says), cx);
        } else if says_now {
            self.says(&mut part(ui, "says", says), cx, says);
        }
        Rect::from_min_max(pos2(rect.left(), says.bottom()), rect.max)
    }

    /// On a phone held upright: the sheet's name above, and what plays it below the pad.
    fn around_thumbs(&mut self, ui: &mut egui::Ui, cx: &mut Cx, rect: Rect) -> Rect {
        let p = palette();
        let bottom = |low: f32, h: f32| Rect::from_min_max(pos2(rect.left(), low - h), pos2(rect.right(), low));
        // With a panel open the pad needs the room of the name and of the instrument, which have
        // panels themselves.
        let short = rect.height() < 330.0;
        let heading = Rect::from_min_size(rect.min, vec2(rect.width(), if short { 0.0 } else { HEADING }));
        if !short {
            self.heading(&mut part(ui, "heading", heading), cx, heading);
        }
        let hands = if short { 0.0 } else { 44.0 };
        let transport = bottom(rect.bottom(), THUMBS);
        let hands = bottom(transport.top(), hands);
        ui.painter().rect_filled(hands.union(transport), 0.0, p.header);
        ui.painter().hline(rect.x_range(), hands.top() + 0.5, Stroke::new(1.0, p.hairline));
        self.transport(&mut row(ui, "transport", transport), cx);
        if hands.height() > 0.0 {
            self.hands_row(&mut row(ui, "hands", hands), cx);
        }
        let quiet = short && self.show == Show::Pad && !self.stand.is_recording() && self.stand.lesson().is_none();
        let says = Rect::from_min_size(heading.left_bottom(), vec2(rect.width(), if quiet { space::S } else { SAYS }));
        match self.show {
            Show::Pad if quiet => {}
            Show::Pages => self.pages_bar(&mut row(ui, "pages-bar", says), cx),
            Show::Score => self.score_bar(&mut row(ui, "score-bar", says), cx),
            Show::Pad => self.says(&mut part(ui, "says", says), cx, says),
        }
        Rect::from_min_max(says.left_bottom(), hands.right_top())
    }

    fn heading(&mut self, ui: &mut egui::Ui, cx: &mut Cx, rect: Rect) {
        let p = palette();
        let mut right = ui.new_child(UiBuilder::new().id_salt("show").max_rect(rect.shrink2(vec2(space::M, 0.0))).layout(Layout::right_to_left(Align::Center)));
        let before = self.show;
        let notation = if rect.width() < 430.0 { "Score" } else { "Sheet music" };
        segmented(&mut right, &mut self.show, &[(Show::Pad, "Pad"), (Show::Pages, "Pages"), (Show::Score, notation)]);
        if before != self.show {
            self.lift_all(cx);
        }
        let end = right.min_rect().left() - space::M;
        let sheet = std::sync::Arc::clone(self.desk.sheet());
        let x = rect.left() + space::M;
        paint_text(ui.painter(), pos2(x, rect.top() + 17.0), &sheet.name, Type::Title.font(), p.text, end - x);
        let home = match &self.desk.home {
            Home::New if sheet.count() == 0 => "New sheet",
            Home::New => "Not saved yet",
            Home::Own(_) => "In your sheets",
            Home::Project(_) => "In the project",
        };
        let facts = format!("{home}  \u{b7}  {}", describe(&sheet));
        paint_text(ui.painter(), pos2(x, rect.top() + 36.0), &facts, Type::Caption.font(), p.text_weak, end - x);
        let name = Rect::from_min_max(pos2(x, rect.top() + 4.0), pos2(end.max(x + 10.0), rect.bottom()));
        if ui.interact(name, ui.scope_id().with("name"), Sense::click()).on_hover_text("Name, composer, tempo and musical key are in the Sheet panel").clicked() {
            self.want = Some(P::Sheet);
        }
    }

    fn transport(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let wide = ui.available_width();
        let thumbs = Form::now(ui.ctx()) == Form::Tall;
        let face = |w: f32| if thumbs { vec2(w * 1.4, THUMB) } else { vec2(w, 28.0) };
        let recording = self.stand.is_recording();
        let playing = self.stand.is_playing();
        let red = p.error();
        let (fill, ink) = if recording { (Some(red), Color32::WHITE) } else { (None, red) };
        if big(ui, Icon::Record, face(34.0), fill, ink, "Record", if recording { "Stop and keep the recording (R)" } else { "Record what you play into the selected layer (R)" }) {
            self.toggle_record(cx);
        }
        let play = &cx.prefs.keys.play.clone();
        let (icon, what) = if playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        if big(ui, icon, face(44.0), Some(p.accent), p.on_accent(), what, &format!("{what} ({play})")) {
            self.toggle_play(cx);
        }
        if icon_button(ui, Icon::ToStart, "To the start (Home)").clicked() {
            self.to_start();
        }
        // What has no room is left out from here on, in the order of how much it is missed.
        if wide < 190.0 {
            return;
        }
        ui.add_space(space::XS);
        let round = if self.stand.round.is_some() { "Go round in the marked part (G)" } else { "Go round from end to start (G). Drag on the ruler to mark a part" };
        if icon_toggle(ui, self.stand.looping, Icon::Loop, round).clicked() {
            self.stand.looping = !self.stand.looping;
        }
        if icon_toggle(ui, cx.prefs.music.click, Icon::Metronome, "Metronome while recording and practising (T)").clicked() {
            cx.prefs.music.click = !cx.prefs.music.click;
        }
        if !thumbs {
            self.game_transport(ui, cx);
        }
        if thumbs {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| volume(ui, cx, &mut self.loud, true));
            return;
        }
        if wide < 268.0 {
            return;
        }
        ui.add_space(space::S);

        // The clock: bar and beat, then minutes and seconds. Its width is fixed, so that nothing
        // beside it moves.
        let sheet = self.desk.sheet();
        let at = self.stand.position();
        let (clock, r) = ui.allocate_exact_size(vec2(if wide < 560.0 { 62.0 } else { 168.0 }, 24.0), Sense::hover());
        let beat = f64::from(music::BEAT);
        let beats = u32::from(sheet.beats_per_bar.max(1));
        let text = if at < 0.0 {
            format!("{}", (-at / beat).ceil() as u32)
        } else {
            let n = (at / beat) as u32;
            format!("{}.{}", n / beats + 1, n % beats + 1)
        };
        let now = ui.painter().text(clock.left_center(), Align2::LEFT_CENTER, text, Type::Title.font(), if at < 0.0 { p.accent } else { p.text });
        if clock.width() > 100.0 {
            let passed = time(sheet.secs(at.max(0.0)), 0);
            // A recording may go on past the end.
            let t = if self.stand.is_recording() { passed } else { format!("{passed} of {}", time(sheet.secs(f64::from(sheet.end())), 0)) };
            ui.painter().text(pos2(now.right().max(clock.left() + 44.0) + 8.0, clock.center().y), Align2::LEFT_CENTER, t, Type::Body.font(), p.text_weak);
        }
        r.on_hover_text("Bar and beat, then the time");

        if wide < 296.0 {
            return;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            volume(ui, cx, &mut self.loud, wide < 390.0);
        });
    }

    /// The instrument in the hands, its musical key, the tempo and what is written on the keys.
    fn hands_row(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let wide = ui.available_width();
        let i = self.stand.instrument(&self.desk.now().instrument).cloned();
        let name = i.as_ref().map_or_else(|| self.desk.now().instrument.clone(), |i| i.title.clone());
        let thumbs = Form::now(ui.ctx()) == Form::Tall;
        let size = if thumbs { vec2((wide - 130.0).clamp(140.0, 260.0), 34.0) } else { vec2((wide * 0.29).clamp(140.0, 220.0).min(wide), 28.0) };
        let (r, resp) = ui.allocate_exact_size(size.min(vec2(wide, 40.0)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Instrument"));
        ui.painter().rect_filled(r, 4.0, if resp.hovered() { p.widget_hover } else { p.widget });
        let icon = Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), vec2(22.0, 22.0));
        match &i {
            Some(i) => Self::instrument_icon(ui, cx, i, icon, true),
            None => paint_icon(ui.painter(), icon.shrink(3.0), Icon::Music, p.text_weak),
        }
        paint_text(ui.painter(), pos2(r.left() + 36.0, r.center().y), &name, Type::Strong.font(), p.text, r.width() - 58.0);
        paint_icon(ui.painter(), Rect::from_center_size(pos2(r.right() - 13.0, r.center().y), vec2(12.0, 12.0)), Icon::ChevronDown, p.text_weak);
        let tip = format!("{name}, {}. Every instrument is in the Instruments panel", pad_words(self.pad_now()));
        if resp.on_hover_text(tip).clicked() {
            self.want = Some(P::Instruments);
        }
        ui.add_space(space::S);
        let weak = |ui: &mut egui::Ui, t: &str| {
            if wide > 640.0 {
                ui.label(Type::Body.weak(t));
            }
        };
        // In a narrow window the Sheet and Practice panels and the View menu still have the rest.
        if wide < 264.0 {
            return;
        }
        weak(ui, "Key");
        self.key_stepper(ui);
        if wide < 330.0 {
            return;
        }
        ui.add_space(space::XS);
        weak(ui, "Tempo");
        self.tempo_field(ui);
        if wide < 390.0 {
            return;
        }
        ui.add_space(space::XS);
        weak(ui, "Speed");
        let speed = ui::widgets::ValueFormat::PERCENT.drag(&mut self.stand.speed, SPEED).speed(0.004);
        ui.add_sized([48.0, 24.0], speed).on_hover_text("How fast it is played, for practice. The sheet's tempo stays. Drag, or click to type");
        if wide < 500.0 {
            return;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let labels = &mut cx.prefs.music.labels;
            let now = LABELS.iter().find(|a| a.0 == *labels).map_or("", |a| a.1);
            egui::ComboBox::from_id_salt("labels")
                .selected_text(now)
                .width(if wide < 600.0 { 84.0 } else { 120.0 })
                .truncate()
                .show_ui(ui, |ui| {
                    for (l, text) in LABELS {
                        ui.selectable_value(labels, l, text);
                    }
                })
                .response
                .on_hover_text("What is written on the pad");
        });
    }

    /// One line about what goes on, always in the same place.
    fn says(&mut self, ui: &mut egui::Ui, cx: &mut Cx, rect: Rect) {
        let p = palette();
        let inner = rect.shrink2(vec2(space::M, 0.0));
        if let Some(what) = self.loading_note() {
            let mut c = ui.new_child(UiBuilder::new().id_salt("loading").max_rect(inner).layout(Layout::left_to_right(Align::Center)));
            progress_bar(&mut c, 64.0, None);
            c.label(Type::Body.weak(what));
            return;
        }
        let id = &self.desk.now().instrument;
        if let Some(why) = self.stand.failed.get(id) {
            paint_text(ui.painter(), inner.left_center(), &format!("This instrument cannot be read: {why}"), Type::Body.font(), p.error(), inner.width());
            return;
        }
        let at = self.stand.position();
        let thumbs = ui::form::touch(ui.ctx());
        if self.stand.is_recording() {
            let lamp = pos2(inner.left() + 5.0, inner.center().y);
            ui.painter().circle_filled(lamp, 4.5, p.error());
            let text = if at < 0.0 { "Get ready".to_owned() } else { format!("Recording into {}. {}", self.layer_name(self.desk.layer), if thumbs { "The red button ends it" } else { "R or Space ends it and keeps it, Esc throws it away" }) };
            line_in(ui, inner.with_min_x(inner.left() + 18.0), &text);
            return;
        }
        if let Some(l) = self.stand.lesson().or(self.stand.last.as_ref().filter(|_| !self.stand.is_playing() && self.stand.practice != Practice::Listen)) {
            let runs = self.stand.lesson().is_some();
            let s = l.score();
            let (done, all) = (s.hit + s.missed, l.targets().len());
            let w = 150.0f32.min(inner.width() * 0.3);
            let bar = Rect::from_center_size(pos2(inner.left() + w * 0.5, inner.center().y), vec2(w, 5.0));
            ui.painter().rect_filled(bar, 2.5, p.widget_active);
            let part = |n: usize| bar.left() + bar.width() * (n as f32 / all.max(1) as f32).min(1.0);
            ui.painter().rect_filled(bar.with_max_x(part(done)), 2.5, p.warn());
            ui.painter().rect_filled(bar.with_max_x(part(s.hit)), 2.5, p.success());
            let mut text = format!("{} of {all} right", s.hit);
            if s.missed > 0 {
                text += &format!(", {} missed", s.missed);
            }
            if s.extra > 0 {
                text += &format!(", {} not in the sheet", s.extra);
            }
            if runs && l.waiting(at) {
                text += ". Waiting for you";
            } else if !runs {
                text += if thumbs { ". Play begins again" } else { ". Space begins again" };
            }
            line_in(ui, inner.with_min_x(bar.right() + space::M), &text);
            return;
        }
        let text = if cx.lib.root.is_none() {
            String::new()
        } else if self.stand.practice != Practice::Listen {
            format!("{} begins. You play {}, the others play along", if thumbs { "Play" } else { "Space" }, self.layer_name(self.desk.layer))
        } else if let Some(d) = cx.audio.player.delay().filter(|d| *d > LATE && self.pad.last.is_some()) {
            if thumbs {
                format!("Keys are heard {d:.1} s late, as over Bluetooth")
            } else {
                format!("Keys are heard {d:.1} s late on this output, as on most Bluetooth headphones. A cable is quicker")
            }
        } else {
            // The clock has no room beside the buttons there.
            let sheet = self.desk.sheet();
            if thumbs && sheet.count() > 0 {
                let secs = |t: f64| time(sheet.secs(t), 0);
                line_in(ui, inner, &format!("{} of {}", secs(at.max(0.0)), secs(f64::from(sheet.end()))));
                return;
            }
            if thumbs { "Tap the keys, several at once for a chord" } else { "Click the keys, use your computer's keyboard or plug in a MIDI keyboard" }.to_owned()
        };
        line_in(ui, inner, &text);
    }
}

fn pad_words(p: music::Pad) -> &'static str {
    match p {
        music::Pad::Fifteen => "fifteen keys",
        music::Pad::Eight => "eight keys",
        music::Pad::Four => "four keys",
    }
}
