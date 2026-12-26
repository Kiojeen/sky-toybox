//! A robot that uses the app at random: clicks what can be clicked, drags, types and presses keys
//! in every section, and reports what panics, what makes numbers go bad and what freezes a frame.
//!
//! It leaves the Live section alone, which can write outside the app's folders. Run it sealed off
//! all the same, with `docs/performance.md`'s command: no network, no display, no sound.

use super::Window;
use crate::core::{Action, Section};
use egui::{Key, Modifiers, Pos2, pos2};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

/// Names of controls that leave the app, end it, or start work of minutes.
const LEAVE: &[&str] = &["Quit", "Sky folder", "Find it again", "Sign in", "Send", "Update", "In the game", "in the game", "Make pictures", "Live", "Install", "GitHub", "Source code", "Reveal", "Show in"];
/// Milliseconds a frame may take before it is noted.
const FREEZE: f64 = 120.0;

/// Small and repeatable (xorshift).
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// Everything on screen that takes a click: its name and middle.
fn clickable(w: &mut Window) -> Vec<(String, Pos2)> {
    w.ctx.enable_accesskit();
    w.frame();
    let Some(tree) = w.frame().platform_output.accesskit_update else { return Vec::new() };
    let ppp = w.ctx.pixels_per_point();
    let inside = egui::Rect::from_min_size(Pos2::ZERO, w.size);
    let of = |n: &egui::accesskit::Node| {
        if n.is_disabled() || !n.supports_action(egui::accesskit::Action::Click) {
            return None;
        }
        let b = n.bounds()?;
        let at = pos2(((b.x0 + b.x1) * 0.5) as f32 / ppp, ((b.y0 + b.y1) * 0.5) as f32 / ppp);
        let name = format!("{:?} \u{201c}{}\u{201d}", n.role(), n.label().or(n.value()).unwrap_or_default());
        (inside.contains(at) && !LEAVE.iter().any(|l| name.contains(l))).then_some((name, at))
    };
    tree.nodes.iter().filter_map(|(_, n)| of(n)).collect()
}

fn step(w: &mut Window, d: &mut Dice) -> String {
    const KEYS: [Key; 20] = [
        Key::Space, Key::Escape, Key::Delete, Key::Enter, Key::Tab, Key::ArrowDown, Key::ArrowUp, Key::ArrowLeft, Key::ArrowRight, Key::W, Key::A, Key::S, Key::F,
        Key::G, Key::R, Key::P, Key::V, Key::K, Key::C, Key::Q,
    ];
    let anywhere = |d: &mut Dice, w: &Window| pos2(d.roll(w.size.x as usize) as f32, d.roll(w.size.y as usize) as f32);
    match d.roll(100) {
        0..70 => {
            let all = clickable(w);
            if all.is_empty() {
                w.press(Key::Escape, Modifiers::NONE);
                return "nothing to click, Escape".into();
            }
            let (name, at) = all[d.roll(all.len())].clone();
            w.click(at);
            format!("click {name} at {at:?}")
        }
        70..75 => {
            let at = anywhere(d, w);
            w.right_click(at);
            format!("right-click {at:?}")
        }
        75..83 => {
            let (a, b) = (anywhere(d, w), anywhere(d, w));
            // The rail and the top bar lead out of what is being tried.
            let a = a.max(pos2(70.0, 45.0));
            w.drag(a, b);
            format!("drag {a:?} to {b:?}")
        }
        83..93 => {
            let k = KEYS[d.roll(KEYS.len())];
            w.press(k, Modifiers::NONE);
            format!("key {k:?}")
        }
        93..97 => {
            let k = [Key::Z, Key::Y, Key::C, Key::V, Key::X, Key::D, Key::A, Key::K][d.roll(8)];
            w.press(k, Modifiers::COMMAND);
            format!("Ctrl+{k:?}")
        }
        97..99 => {
            let t = ["a", "bow", "-1", "1e9", "0", "\u{1f98b} \u{e9}", "NaN"][d.roll(7)];
            w.text(t);
            format!("type {t}")
        }
        _ => {
            let by = [400.0, -400.0][d.roll(2)];
            let at = anywhere(d, w);
            w.point(at);
            w.wheel(by);
            format!("wheel {by} at {at:?}")
        }
    }
}

/// What must hold whatever the user did.
fn sound(w: &Window) -> Result<(), String> {
    let project = &w.app.session.project;
    for s in &project.scenes {
        for k in &s.kids {
            let a = &k.at;
            if a.offset.iter().chain([&a.scale, &a.yaw_deg]).any(|v| !v.is_finite()) {
                return Err(format!("{} stands at {a:?}", k.name));
            }
        }
    }
    if project.scene().id == 0 && !project.scenes.is_empty() {
        return Err("no scene is open".into());
    }
    let c = &w.app.stage.camera;
    if !c.target.is_finite() || !c.distance.is_finite() {
        return Err(format!("the camera looks at {} from {}", c.target, c.distance));
    }
    let text = serde_json::to_string(project).map_err(|e| format!("the project cannot be written: {e}"))?;
    serde_json::from_str::<crate::core::Project>(&text).map(|_| ()).map_err(|e| format!("the project cannot be read back: {e}"))
}

#[test]
#[ignore = "minutes of random use; run it sealed off, see docs/performance.md"]
fn the_robot_breaks_nothing() {
    let number = |name: &str, or: usize| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let (first, runs, steps) = (number("TOYBOX_SEED", 1), number("TOYBOX_RUNS", 1), number("TOYBOX_STEPS", 60));
    let (mut broken, mut slow) = (Vec::new(), BTreeMap::<String, (f64, usize)>::new());
    for seed in first..first + runs {
        for section in Section::ALL.into_iter().filter(|s| *s != Section::Live) {
            // A large window, a phone held upright and one held sideways, each with and without a level.
            let size = [[1600.0, 900.0], [320.0, 693.0], [693.0, 320.0]][seed / 2 % 3];
            let Some(mut w) = Window::open("robot", size) else { return };
            if seed / 2 % 3 > 0 {
                super::small::touch(&mut w);
            }
            let mut d = Dice(0x9e37_79b9_7f4a_7c15 ^ (((seed as u64) << 20) | (section as u64 + 1)));
            w.settle();
            if seed % 2 == 0 && section.uses_stage() {
                w.app.actions.push(Action::UseLevel("Dawn".into()));
            }
            if section == Section::Film && seed % 2 == 0 {
                w.app.actions.push(Action::ExampleFilm(crate::core::Example::Travellers));
            }
            w.app.actions.push(Action::Go(section));
            w.settle();
            let mut log = Vec::new();
            for n in 0..steps {
                // Whatever led out of the section is followed for a while, then it is back.
                if n % 20 == 0 && w.app.section != section {
                    w.press(Key::Escape, Modifiers::NONE);
                    w.app.actions.push(Action::Go(section));
                    w.frames(2);
                }
                if w.app.section == Section::Live {
                    w.app.actions.push(Action::Go(section));
                    w.frames(2);
                }
                let t = Instant::now();
                w.worst = 0.0;
                let done = catch_unwind(AssertUnwindSafe(|| step(&mut w, &mut d)));
                let what = done.as_ref().map_or("?".into(), Clone::clone);
                if w.worst > FREEZE {
                    let key = format!("{section:?}: {}", what.split(" at [").next().unwrap_or(&what));
                    let s = slow.entry(key).or_default();
                    *s = (s.0.max(w.worst), s.1 + 1);
                }
                log.push(format!("{:>5} ms  {what}", t.elapsed().as_millis()));
                if w.worst > FREEZE {
                    let from = log.len().saturating_sub(5);
                    eprintln!("{section:?}, seed {seed}, step {n}: a frame of {:.0} ms\n    {}", w.worst, log[from..].join("\n    "));
                }
                let bad = match done {
                    Err(_) => Some("it panicked".to_owned()),
                    Ok(_) => sound(&w).err(),
                };
                if let Some(bad) = bad {
                    let from = log.len().saturating_sub(12);
                    broken.push(format!("{section:?}, seed {seed}, step {n}: {bad}\n    {}", log[from..].join("\n    ")));
                    break;
                }
            }
            eprintln!("{section:?}, seed {seed}: {} steps", log.len());
        }
    }
    let mut slow: Vec<_> = slow.into_iter().collect();
    slow.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
    for (what, (ms, n)) in slow.iter().take(40) {
        eprintln!("{ms:>6.0} ms, {n} times: {what}");
    }
    assert!(broken.is_empty(), "\n{}", broken.join("\n\n"));
}
