//! The instrument pad: its keys, what plays them, and how they light up.

use super::Room;
use super::prefs::Labels;
use super::stand::Practice;
use crate::core::Cx;
use egui::{Align2, Color32, Event, Key, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, TouchId, TouchPhase, pos2, vec2};
use music::midi::What;
use music::pad::{KEYS, note_name};
use music::practice::Struck;
use music::sheet::FULL;
use music::{BEAT, Face, Pad};
use std::collections::HashMap;
use ui::theme::Type;
use ui::palette;

/// Largest side of a key, in points.
const LARGEST: f32 = 164.0;
/// Between keys, as a share of a key.
const GAP: f32 = 0.13;
/// Seconds a key glows after it was let go, and a ring runs out from it.
const FADE: f32 = 0.28;
const RING: f32 = 0.42;
/// Beats ahead that coming notes close in on their keys.
const AHEAD: f64 = 1.5;

/// The computer keys by their place on the keyboard, in the order of the pad's keys. Those of
/// fifteen are the game's own; the smaller pads take the left of the upper rows.
const FIFTEEN: [Key; 15] =
    [Key::Y, Key::U, Key::I, Key::O, Key::P, Key::H, Key::J, Key::K, Key::L, Key::Semicolon, Key::N, Key::M, Key::Comma, Key::Period, Key::Slash];
const EIGHT: [Key; 8] = [Key::Y, Key::U, Key::I, Key::O, Key::H, Key::J, Key::K, Key::L];
const FOUR: [Key; 4] = [Key::Y, Key::U, Key::H, Key::J];

pub fn computer_keys(pad: Pad) -> &'static [Key] {
    match pad {
        Pad::Fifteen => &FIFTEEN,
        Pad::Eight => &EIGHT,
        Pad::Four => &FOUR,
    }
}

/// Who holds a key down. It sounds until all have let go.
#[derive(Clone, Copy, PartialEq)]
enum Source {
    Mouse = 1,
    Keyboard = 2,
    Midi = 4,
    Finger = 8,
}

#[derive(Clone, Copy, Default)]
struct KeyState {
    held: u8,
    /// Seconds since it was struck, by hand or by the sheet.
    struck: f32,
    /// How much it glows, 0 to 1.
    glow: f32,
    /// Seconds left of showing that it was not the right one.
    wrong: f32,
}

pub struct PadView {
    keys: [KeyState; KEYS],
    /// The key under the mouse while its button is down.
    mouse: Option<u8>,
    /// Fingers that came down on the pad, and the key each is on.
    pub(super) fingers: Vec<(TouchId, Option<u8>)>,
    /// Computer keys that are down, and what they play.
    down: Vec<(Key, u8)>,
    /// What is printed on a key of this place, once it was pressed.
    caps: HashMap<Key, Key>,
    /// The key that was played last, for "Show in Audio".
    pub last: Option<u8>,
    /// Pad keys and their rectangles in the last frame.
    pub rects: Vec<Rect>,
    /// A MIDI note that was just pressed, for whoever learns.
    pub heard_note: Option<u8>,
}

impl Default for PadView {
    fn default() -> Self {
        Self { keys: [KeyState { struck: 9.0, ..KeyState::default() }; KEYS], mouse: None, fingers: Vec::new(), down: Vec::new(), caps: HashMap::new(), last: None, rects: Vec::new(), heard_note: None }
    }
}

impl PadView {
    /// Lights a key for a moment.
    pub fn flash(&mut self, key: u8) {
        if let Some(k) = self.keys.get_mut(usize::from(key)) {
            (k.struck, k.glow) = (0.0, 1.0);
        }
    }
}

/// The line of a key's shape: a circle, a diamond, or both. `r` is the circle's radius.
pub fn glyph(p: &Painter, c: Pos2, r: f32, face: Face, stroke: Stroke) {
    let diamond = |r: f32| p.add(Shape::closed_line(vec![c + vec2(0.0, -r), c + vec2(r, 0.0), c + vec2(0.0, r), c + vec2(-r, 0.0)], stroke));
    match face {
        Face::Circle => {
            p.circle_stroke(c, r, stroke);
        }
        Face::Diamond => {
            diamond(r * 1.16);
        }
        Face::Both => {
            p.circle_stroke(c, r * 0.74, stroke);
            diamond(r * 1.3);
        }
    }
}

/// The same shape, filled.
pub fn glyph_filled(p: &Painter, c: Pos2, r: f32, face: Face, fill: Color32) {
    let r = match face {
        Face::Circle => {
            p.circle_filled(c, r, fill);
            return;
        }
        Face::Diamond => r * 1.16,
        Face::Both => r * 1.3,
    };
    p.add(Shape::convex_polygon(vec![c + vec2(0.0, -r), c + vec2(r, 0.0), c + vec2(0.0, r), c + vec2(-r, 0.0)], fill, Stroke::NONE));
}

/// Rectangles of the keys, as large as fits in the middle of `area`.
pub fn arrange(pad: Pad, area: Rect) -> Vec<Rect> {
    let (rows, columns) = (pad.rows() as f32, pad.columns() as f32);
    let wide = |n: f32| n + (n - 1.0) * GAP;
    let side = (area.width() / wide(columns)).min(area.height() / wide(rows)).min(LARGEST).floor();
    let step = (side * (1.0 + GAP)).round();
    let size = vec2(step * (columns - 1.0) + side, step * (rows - 1.0) + side);
    let min = (area.center() - size * 0.5).round();
    (0..pad.keys())
        .map(|k| {
            let (row, column) = pad.place(k);
            Rect::from_min_size(min + vec2(column as f32 * step, row as f32 * step), vec2(side, side))
        })
        .collect()
}

impl Room {
    fn strike(&mut self, cx: &Cx, source: Source, key: u8, loud: u8) {
        if usize::from(key) >= self.pad_now().keys() {
            return;
        }
        if let Some(b) = &self.stand.band {
            b.hands().press(key, loud);
        }
        self.struck(source, key, loud, cx.audio.player.now());
    }

    /// Everything but the sound, which a MIDI keyboard makes by itself.
    fn struck(&mut self, source: Source, key: u8, loud: u8, when: u64) {
        let said = self.stand.pressed(&self.desk, key, loud, when);
        let Some(k) = self.pad.keys.get_mut(usize::from(key)) else { return };
        k.held |= source as u8;
        k.struck = 0.0;
        k.glow = 1.0;
        k.wrong = if said == Some(Struck::Wrong) { 0.35 } else { 0.0 };
        self.pad.last = Some(key);
    }

    fn lift(&mut self, cx: &Cx, source: Source, key: u8) {
        let Some(k) = self.pad.keys.get_mut(usize::from(key)) else { return };
        let before = k.held;
        k.held &= !(source as u8);
        if before != 0 && k.held == 0 {
            if source != Source::Midi
                && let Some(b) = &self.stand.band
            {
                b.hands().release(key);
            }
            self.stand.released(key, cx.audio.player.now());
        }
    }

    /// Lets go of everything, as when the window or the section goes away.
    pub fn lift_all(&mut self, cx: &Cx) {
        for key in 0..KEYS as u8 {
            for s in [Source::Mouse, Source::Keyboard, Source::Midi, Source::Finger] {
                self.lift(cx, s, key);
            }
        }
        self.pad.down.clear();
        self.pad.mouse = None;
        self.pad.fingers.clear();
        if let Some(b) = &self.stand.band {
            b.hands().lift();
        }
    }

    /// The computer's keys. Takes the events of the ones that play, so that nothing else acts on
    /// them.
    pub fn play_computer_keys(&mut self, cx: &mut Cx) {
        let ctx = cx.ctx;
        if !ctx.input(|i| i.focused) {
            if !self.pad.down.is_empty() {
                self.lift_all(cx);
            }
            return;
        }
        let typing = ctx.egui_wants_keyboard_input() || ctx.any_popup_open();
        let table = computer_keys(self.pad_now());
        let mut played = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let Event::Key { key, physical_key, pressed, repeat, modifiers } = e else { return true };
                let place = physical_key.unwrap_or(*key);
                if !*pressed {
                    // Let go even where a field has the keyboard by now.
                    played.push((place, *key, None));
                    return true;
                }
                let Some(n) = table.iter().position(|k| *k == place).filter(|_| !typing && !modifiers.command && !modifiers.alt && !modifiers.ctrl) else { return true };
                if !*repeat {
                    played.push((place, *key, Some(n as u8)));
                }
                false
            });
        });
        for (place, key, n) in played {
            match n {
                Some(n) => {
                    self.pad.caps.insert(place, key);
                    self.pad.down.retain(|d| d.0 != place);
                    self.pad.down.push((place, n));
                    self.strike(cx, Source::Keyboard, n, FULL);
                }
                None => {
                    if let Some(i) = self.pad.down.iter().position(|d| d.0 == place) {
                        let (_, n) = self.pad.down.swap_remove(i);
                        self.lift(cx, Source::Keyboard, n);
                    }
                }
            }
        }
    }

    /// What a MIDI keyboard did since the last frame. It has sounded already.
    pub fn follow_midi(&mut self) {
        let Some(k) = &self.midi.keyboard else { return };
        for e in k.events() {
            match e.what {
                What::Press { note, key, loud } => {
                    self.pad.heard_note = Some(note);
                    if let Some(key) = key {
                        self.struck(Source::Midi, key, loud, e.when);
                    }
                }
                What::Release { key: Some(key), .. } => {
                    if let Some(k) = self.pad.keys.get_mut(usize::from(key)) {
                        k.held &= !(Source::Midi as u8);
                    }
                    self.stand.released(key, e.when);
                }
                What::Release { .. } => {}
                What::Pedal(down) => self.midi.pedal = down,
            }
        }
    }

    /// Whether somebody holds a key down.
    pub fn is_held(&self, key: usize) -> bool {
        self.pad.keys.get(key).is_some_and(|k| k.held != 0)
    }

    /// Lets keys fade, and lights those the sheet plays between two frames.
    pub fn light(&mut self, dt: f32, before: f64) {
        let now = self.stand.position();
        let playing = self.stand.is_playing();
        let practising = self.stand.lesson().is_some();
        let mut sounding = [false; KEYS];
        if playing && !practising && now >= 0.0 {
            // Long notes began a while ago; sixteen beats are more than anybody holds one.
            let from = (now - 16.0 * f64::from(BEAT)).max(0.0) as u32;
            for n in self.desk.now().within(from, now as u32 + 1) {
                let k = usize::from(n.key);
                let start = f64::from(n.start);
                if f64::from(n.end()) > now {
                    sounding[k] = true;
                }
                if (start > before || now < before) && start <= now && k < KEYS {
                    self.pad.keys[k].struck = ((now - start) / self.desk.sheet().ticks(1.0)) as f32;
                    self.pad.keys[k].glow = 1.0;
                }
            }
        }
        for (k, on) in self.pad.keys.iter_mut().zip(sounding) {
            k.struck += dt;
            k.wrong = (k.wrong - dt).max(0.0);
            if k.held == 0 && !on {
                k.glow *= (-dt / FADE * 1.6).exp();
                if k.glow < 0.01 {
                    k.glow = 0.0;
                }
            } else {
                k.glow = k.glow.max(0.75);
            }
        }
    }

    /// Whether anything on the pad still moves.
    pub fn is_lit(&self) -> bool {
        self.pad.keys.iter().any(|k| k.glow > 0.0 || k.struck < RING || k.wrong > 0.0)
    }

    /// Every finger plays: several at once for a chord, and each slides from key to key.
    fn follow_fingers(&mut self, ui: &egui::Ui, cx: &Cx, area: Rect, rects: &[Rect]) {
        // Between two keys the nearer one is meant.
        let reach = rects.first().map_or(0.0, |r| r.width() * GAP * 0.5 + 1.0);
        let under = |at: Pos2| rects.iter().position(|r| r.expand(reach).contains(at)).map(|k| k as u8);
        let touches: Vec<_> = ui.input(|i| {
            i.events.iter().filter_map(|e| if let Event::Touch { id, phase, pos, .. } = e { Some((*id, *phase, *pos)) } else { None }).collect()
        });
        for (id, phase, pos) in touches {
            let at = self.pad.fingers.iter().position(|f| f.0 == id);
            let (n, to) = match (phase, at) {
                (TouchPhase::Start, None) => {
                    let free = area.contains(pos) && ui.ctx().layer_id_at(pos).is_none_or(|l| l == ui.layer_id());
                    let Some(k) = under(pos).filter(|_| free) else { continue };
                    self.pad.fingers.push((id, None));
                    (self.pad.fingers.len() - 1, Some(k))
                }
                (TouchPhase::Start | TouchPhase::Move, Some(n)) => (n, under(pos)),
                (TouchPhase::End | TouchPhase::Cancel, Some(n)) => (n, None),
                (_, None) => continue,
            };
            let was = std::mem::replace(&mut self.pad.fingers[n].1, to);
            if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
                self.pad.fingers.swap_remove(n);
            }
            if was == to {
                continue;
            }
            // Another finger may be on the same key.
            if let Some(k) = was.filter(|k| self.pad.fingers.iter().all(|f| f.1 != Some(*k))) {
                self.lift(cx, Source::Finger, k);
            }
            if let Some(k) = to {
                phone::feel(phone::Touch::Tap);
                self.strike(cx, Source::Finger, k, FULL);
            }
        }
    }

    pub fn show_pad(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        let p = palette();
        let pad = self.pad_now();
        let rects = arrange(pad, area);
        let tonic = usize::from(self.desk.sheet().tonic);
        let id = ui.scope_id().with("pad");
        // One area for all keys, so that the mouse can slide from one to the next.
        let whole = rects.iter().fold(Rect::NOTHING, |a, r| a.union(*r));
        let r = ui.interact(whole, id, Sense::click_and_drag());
        let pointer = r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on());
        let under = |at: Pos2| rects.iter().position(|r| r.contains(at)).map(|k| k as u8);
        self.follow_fingers(ui, cx, area, &rects);
        // egui takes the first finger for the mouse as well.
        let now = pointer.and_then(under).filter(|_| self.pad.fingers.is_empty() && !ui.input(|i| i.any_touches()));
        if now != self.pad.mouse {
            if let Some(k) = self.pad.mouse.take() {
                self.lift(cx, Source::Mouse, k);
            }
            if let Some(k) = now {
                self.strike(cx, Source::Mouse, k, FULL);
                self.pad.mouse = Some(k);
            }
        }
        let hover = r.hover_pos().and_then(under);
        // What a lesson wants next, and what comes after it.
        let pos = self.stand.position();
        let mut next = [false; KEYS];
        let mut coming: Vec<(u8, f64)> = Vec::new();
        if let Some(l) = self.stand.lesson() {
            l.next().for_each(|k| next[usize::from(k) % KEYS] = true);
            coming.extend(l.coming(pos, AHEAD * f64::from(BEAT)));
        }
        let waits = self.stand.practice == Practice::Wait;
        let labels = cx.prefs.music.labels;
        let instrument = self.stand.instrument(&self.desk.now().instrument);
        let painter = ui.painter().clone();
        for (k, rect) in rects.iter().enumerate() {
            let state = self.pad.keys[k];
            let side = rect.width();
            let radius = side * 0.27;
            let hovered = hover == Some(k as u8);
            let glow = state.glow;
            let hot = if state.wrong > 0.0 { p.error() } else { p.accent };
            let base = if hovered { p.widget_hover } else { p.widget };
            // Pressed keys sink a little.
            let r = if state.held != 0 { rect.shrink(side * 0.02) } else { *rect };
            let round = (side * 0.15).round();
            let fill = base.lerp_to_gamma(hot, glow * 0.9);
            painter.rect(r, round, fill, Stroke::new(1.0, p.hairline.lerp_to_gamma(hot, glow)), StrokeKind::Inside);
            let wanted = next[k] && (waits || coming.iter().any(|(c, _)| usize::from(*c) == k));
            if wanted {
                painter.rect_stroke(r, round, Stroke::new(2.5, p.accent), StrokeKind::Inside);
            }
            let ink = if wanted && glow < 0.1 { p.accent } else { on_fill(fill, if hovered { p.text } else { p.text_weak.lerp_to_gamma(p.text, 0.45) }) };
            let weight = (side * 0.022).clamp(1.4, 2.6);
            let face = pad.face(k);
            // A ring of the key's own shape runs out from a strike, under the shape itself.
            if state.struck < RING {
                let t = state.struck / RING;
                let c = hot.gamma_multiply((1.0 - t) * 0.8);
                glyph(&painter, r.center(), radius * (1.0 + t * 1.1), face, Stroke::new(weight * (1.0 - t * 0.5), c));
            }
            glyph(&painter, r.center(), radius, face, Stroke::new(weight, ink));
            // Coming notes close in on theirs.
            for (_, until) in coming.iter().filter(|(c, _)| usize::from(*c) == k).take(2) {
                let t = (until.max(0.0) / (AHEAD * f64::from(BEAT))) as f32;
                let c = p.accent.gamma_multiply((1.0 - t).powf(0.7) * 0.9);
                glyph(&painter, r.center(), radius * (1.0 + t * 0.85), face, Stroke::new(weight, c));
            }
            let text = match labels {
                Labels::Keys if phone::HERE => None,
                Labels::Keys => computer_keys(pad).get(k).map(|c| cap(*self.pad.caps.get(c).unwrap_or(c))),
                Labels::Notes => instrument.and_then(|i| i.note(k, tonic)).map(note_name),
                Labels::Places => Some(pad.label(k)),
                Labels::None => None,
            };
            // On a smaller key the letter would stand in the shape.
            if let Some(t) = text.filter(|_| side >= 40.0) {
                let ink = if glow > 0.1 { ink } else { on_fill(fill, p.text_weak) };
                let mut font = Type::Caption.font();
                font.size = (side * 0.13).clamp(font.size - 1.0, font.size + 3.0);
                let inset = side * 0.1;
                painter.text(pos2(r.left() + inset, r.bottom() - inset * 0.7), Align2::LEFT_BOTTOM, t, font, ink);
            }
        }
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "Instrument pad"));
        self.pad.rects = rects;
    }
}

/// `ink` while it can be seen on `fill`, else black or white, whichever can be seen better.
fn on_fill(fill: Color32, ink: Color32) -> Color32 {
    let light = |c: Color32| {
        let c = egui::Rgba::from(c);
        0.05 + 0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b()
    };
    let contrast = |c: Color32| (light(c) / light(fill)).max(light(fill) / light(c));
    let (dark, bright) = (Color32::from_rgb(12, 18, 26), Color32::WHITE);
    if contrast(ink) >= 3.8 { ink } else if contrast(dark) > contrast(bright) { dark } else { bright }
}

/// What is on a key cap.
pub fn cap(k: Key) -> String {
    match k {
        Key::Semicolon => ";".into(),
        Key::Comma => ",".into(),
        Key::Period => ".".into(),
        Key::Slash => "/".into(),
        k => k.symbol_or_name().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_lie_in_rows_and_fit() {
        for (w, h) in [(560.0, 250.0), (900.0, 420.0), (1900.0, 900.0), (300.0, 500.0)] {
            let area = Rect::from_min_size(pos2(10.0, 20.0), vec2(w, h));
            for pad in [Pad::Fifteen, Pad::Eight, Pad::Four] {
                let r = arrange(pad, area);
                assert_eq!(r.len(), pad.keys());
                assert!(r.iter().all(|k| area.expand(1.0).contains_rect(*k) && k.width() >= 40.0), "{pad:?} {w}x{h}");
                assert!(r.iter().enumerate().all(|(i, a)| r[..i].iter().all(|b| !a.intersects(*b))));
                assert_eq!(computer_keys(pad).len(), pad.keys());
            }
        }
        let r = arrange(Pad::Fifteen, Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0)));
        assert!(r[1].left() > r[0].right() && r[5].top() > r[0].bottom() && r[5].left() == r[0].left());
    }
}
