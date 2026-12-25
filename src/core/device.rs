//! What a phone's system tells the app and the app tells it, once a frame: the edges of the
//! screen, the on-screen keyboard, going to the background.

use egui::{Event, ImeEvent, Key, Modifiers, RawInput, SafeAreaInsets};
use egui::epaint::MarginF32;
use phone::{Edges, Typed};

/// Puts what came from the system into the frame's input. Back closes things, as Esc does. Pixels become points here.
pub fn input(raw: &mut RawInput, ppp: f32, edges: Edges, typed: Vec<Typed>) {
    let k = 1.0 / ppp.max(0.1);
    // The keyboard covers the bar at the bottom as well.
    let bottom = edges.bottom.max(edges.keyboard);
    raw.safe_area_insets = Some(SafeAreaInsets(MarginF32 { left: edges.left * k, right: edges.right * k, top: edges.top * k, bottom: bottom * k }));
    for t in typed {
        let ime = |e| Event::Ime(e);
        match t {
            Typed::Draft(text) => raw.events.push(ime(ImeEvent::Preedit { text, active_range_chars: None })),
            Typed::Text(text) => raw.events.push(ime(ImeEvent::Commit(text))),
            Typed::Erase(n) => (0..n).for_each(|_| press(raw, Key::Backspace)),
            Typed::Enter => press(raw, Key::Enter),
            Typed::Back => press(raw, Key::Escape),
        }
    }
}

fn press(raw: &mut RawInput, key: Key) {
    for pressed in [true, false] {
        raw.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
    }
}

/// Whether the on-screen keyboard is asked for, so that it is asked once.
#[derive(Default)]
pub struct Keyboard {
    shown: bool,
}

impl Keyboard {
    /// After a frame: the keyboard comes when a field takes text, and again when one is tapped after
    /// the user put it away.
    pub fn follow(&mut self, ctx: &egui::Context) {
        let wants = ctx.egui_wants_keyboard_input();
        let away = phone::edges().keyboard <= 0.0;
        let tapped = ctx.input(|i| i.pointer.any_click());
        if wants != self.shown || (wants && away && tapped) {
            phone::keyboard(wants);
            self.shown = wants;
        }
    }
}

/// Text that a widget copied goes to the system's clipboard, which the window library does not do
/// on a phone; so do addresses that were opened.
pub fn hand_out(ctx: &egui::Context) {
    ctx.output_mut(|o| {
        o.commands.retain(|c| match c {
            egui::OutputCommand::CopyText(t) => {
                phone::copy_text(t);
                false
            }
            egui::OutputCommand::OpenUrl(u) => {
                phone::browse(&u.url);
                false
            }
            _ => true,
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_types_and_covers_the_bottom() {
        let mut raw = RawInput::default();
        let edges = Edges { top: 60.0, bottom: 40.0, keyboard: 600.0, ..Edges::default() };
        input(&mut raw, 2.0, edges, vec![Typed::Text("kid".into()), Typed::Erase(2), Typed::Enter]);
        let inset = raw.safe_area_insets.unwrap().0;
        assert_eq!((inset.top, inset.bottom), (30.0, 300.0));
        let keys = |k| raw.events.iter().filter(|e| matches!(e, Event::Key { key, pressed: true, .. } if *key == k)).count();
        assert_eq!((keys(Key::Backspace), keys(Key::Enter)), (2, 1));
        assert!(matches!(&raw.events[0], Event::Ime(ImeEvent::Commit(t)) if t == "kid"));
    }

    #[test]
    fn a_field_takes_what_the_keyboard_sends() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        let mut frame = |typed: Vec<Typed>, focus: bool| {
            let mut raw = RawInput::default();
            input(&mut raw, 1.0, Edges::default(), typed);
            let mut out = ctx.run_ui(raw, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut text).id(egui::Id::unique("field")));
                if focus {
                    r.request_focus();
                }
            });
            out.textures_delta.clear();
            text.clone()
        };
        frame(vec![], true);
        frame(vec![], false);
        frame(vec![Typed::Draft("ki".into())], false);
        assert_eq!(frame(vec![Typed::Text("kids".into())], false), "kids");
        assert_eq!(frame(vec![Typed::Erase(1)], false), "kid");
        assert_eq!(frame(vec![Typed::Text(" ".into()), Typed::Text("1".into())], false), "kid 1");
    }
}
