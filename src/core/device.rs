//! What a phone's system tells the app and the app tells it, once a frame: the edges of the
//! screen, the on-screen keyboard, going to the background.

use egui::output::OutputEvent;
use egui::{Event, ImeEvent, Key, Modifiers, RawInput, Role, SafeAreaInsets};
use egui::epaint::MarginF32;
use phone::{Edges, Touch, Typed};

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

/// Tells egui that there is a touch screen. It would believe so only from the first touch on, and
/// then a list does not follow the first swipe. The end of a touch that never was does nothing else.
pub fn touch_screen() -> Event {
    Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(u64::MAX), phase: egui::TouchPhase::Cancel, pos: egui::Pos2::ZERO, force: None }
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
    /// When it was last told to go or come, in egui's seconds.
    told: f64,
}

impl Keyboard {
    /// After a frame: the keyboard comes when a field takes text, and again when one is tapped after
    /// the user put it away.
    pub fn follow(&mut self, ctx: &egui::Context) {
        let wants = ctx.egui_wants_keyboard_input();
        let away = phone::edges().keyboard <= 0.0;
        let (tapped, now) = ctx.input(|i| (i.pointer.any_click(), i.time));
        // Android brings back the keyboard of an app that it ended, for a field that is no more.
        let astray = !wants && !away && now - self.told > 0.6;
        if wants != self.shown || (wants && away && tapped) || astray {
            phone::keyboard(wants);
            (self.shown, self.told) = (wants, now);
        }
        if !wants && !away {
            // In case it does not go.
            ctx.request_repaint_after(std::time::Duration::from_millis(700));
        }
    }
}

/// Which touches the motor answers.
#[derive(Default)]
pub struct Fingers {
    menu: bool,
}

impl Fingers {
    /// After a frame.
    pub fn answer(&mut self, ctx: &egui::Context) {
        let clicked = ctx.output(|o| o.events.iter().filter_map(touch_of).next());
        let menu = ctx.any_popup_open();
        if let Some(t) = clicked {
            phone::feel(t);
        } else if menu && !self.menu {
            // Opened without a tap: by a finger that rested.
            phone::feel(Touch::Hold);
        }
        self.menu = menu;
    }
}

/// What a finger is to feel of what happened to a widget.
fn touch_of(e: &OutputEvent) -> Option<Touch> {
    match e {
        // The keyboard answers its own keys, and a group's parts do for themselves.
        OutputEvent::Clicked(w) | OutputEvent::ValueChanged(w) if matches!(w.role, Role::TextInput | Role::Group) => None,
        OutputEvent::Clicked(_) | OutputEvent::DoubleClicked(_) => Some(Touch::Tap),
        OutputEvent::ValueChanged(_) => Some(Touch::Tick),
        _ => None,
    }
}

/// Text that a widget copied goes to the system's clipboard, which the window library does not do
/// on a phone; so do addresses that were opened.
pub fn hand_out(ctx: &egui::Context) {
    ctx.output_mut(|o| {
        // Else the window library shows a keyboard of its own there, which types into nothing.
        if cfg!(target_os = "ios") {
            o.ime = None;
        }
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
    fn taps_and_steps_are_felt() {
        let info = |r| egui::WidgetInfo::labeled(r, true, "it");
        assert_eq!(touch_of(&OutputEvent::Clicked(info(Role::Button))), Some(Touch::Tap));
        assert_eq!(touch_of(&OutputEvent::ValueChanged(info(Role::Slider))), Some(Touch::Tick));
        assert_eq!(touch_of(&OutputEvent::Clicked(info(Role::Group))), None, "the pad's keys answer one by one");
        assert_eq!(touch_of(&OutputEvent::ValueChanged(info(Role::TextInput))), None);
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
