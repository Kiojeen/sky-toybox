//! Walking and flying with fingers: a stick under the left thumb, buttons under the right, and any
//! other finger looks around.
//!
//! egui follows the first finger as a pointer and knows of the others only as a pinch, so the
//! fingers are followed here one by one.

use super::play::Input;
use egui::{Event, LayerId, Pos2, Rect, Stroke, TouchId, TouchPhase, Vec2, pos2, vec2};
use ui::icon::{Icon, paint_icon};
use ui::palette;

const STICK: f32 = 46.0;
/// How far a thumb must move before it steers, as a share of the stick.
const DEAD: f32 = 0.18;
/// Below this much of the stick a kid walks instead of running.
const STROLL: f32 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// Jump, flap and climb; up for the camera.
    Up,
    /// Dive; down for the camera.
    Down,
    Fast,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Stick,
    Press(Button),
    Look,
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: TouchId,
    does: Does,
    from: Pos2,
    at: Pos2,
}

/// What the fingers ask for in this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Asked {
    /// Right and forward, at most one long.
    pub stick: Vec2,
    pub stroll: bool,
    pub up: bool,
    pub up_now: bool,
    pub down: bool,
    pub fast: bool,
    /// How far the looking finger moved, in points.
    pub look: Vec2,
    /// How much further apart two looking fingers are than a frame ago.
    pub pinch: f32,
}

impl Asked {
    /// These on top of what the keys ask for.
    pub fn over(self, keys: Input) -> Input {
        Input {
            forward: keys.forward + self.stick.y,
            right: keys.right + self.stick.x,
            walk: keys.walk || self.stroll,
            boost: keys.boost || self.fast,
            jump_just_pressed: keys.jump_just_pressed || self.up_now,
            jump_held: keys.jump_held || self.up,
            dive_held: keys.dive_held || self.down,
            ..keys
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Fingers {
    held: Vec<Finger>,
    pub asked: Asked,
}

/// The buttons in the corner under the right thumb.
fn buttons(view: Rect, all: bool) -> impl Iterator<Item = (Button, Pos2, f32)> {
    let c = pos2(view.right() - 52.0, view.bottom() - 56.0);
    let more = [(Button::Down, c + vec2(-70.0, 14.0), 24.0), (Button::Fast, c + vec2(-6.0, -74.0), 24.0)];
    std::iter::once((Button::Up, c, 34.0)).chain(more.into_iter().filter(move |_| all))
}

fn resting(view: Rect) -> Pos2 {
    pos2(view.left() + 66.0, view.bottom() - 70.0)
}

impl Fingers {
    /// Takes the frame's touches. `layer` is the view's own: a finger that comes down on a bar or a
    /// panel over it is not ours. `all` says whether the smaller buttons are there.
    pub fn follow(&mut self, ctx: &egui::Context, layer: LayerId, view: Rect, all: bool) {
        self.asked = Asked::default();
        let events: Vec<_> = ctx.input(|i| i.events.iter().filter_map(|e| match e {
            Event::Touch { id, phase, pos, .. } => Some((*id, *phase, *pos)),
            _ => None,
        }).collect());
        let apart = |held: &[Finger]| {
            let mut look = held.iter().filter(|f| f.does == Does::Look);
            Some(look.next()?.at.distance(look.next()?.at))
        };
        let before = apart(&self.held);
        for (id, phase, at) in events {
            match phase {
                TouchPhase::Start => {
                    self.held.retain(|f| f.id != id);
                    if !view.contains(at) || ctx.layer_id_at(at).is_some_and(|l| l != layer) {
                        continue;
                    }
                    let does = self.role(view, at, all);
                    self.asked.up_now |= does == Does::Press(Button::Up);
                    self.held.push(Finger { id, does, from: at, at });
                }
                TouchPhase::Move => {
                    if let Some(f) = self.held.iter_mut().find(|f| f.id == id) {
                        if f.does == Does::Look {
                            self.asked.look += at - f.at;
                        }
                        f.at = at;
                    }
                }
                TouchPhase::End | TouchPhase::Cancel => self.held.retain(|f| f.id != id),
            }
        }
        if let (Some(a), Some(b)) = (before, apart(&self.held)) {
            // Two fingers that pinch do not also turn the view.
            (self.asked.pinch, self.asked.look) = (b - a, Vec2::ZERO);
        }
        for f in &self.held {
            match f.does {
                Does::Stick => {
                    let d = (f.at - f.from) / STICK;
                    let far = d.length();
                    if far > DEAD {
                        self.asked.stick = vec2(d.x, -d.y) / far.max(1.0);
                        self.asked.stroll = far < STROLL;
                    }
                }
                Does::Press(Button::Up) => self.asked.up = true,
                Does::Press(Button::Down) => self.asked.down = true,
                Does::Press(Button::Fast) => self.asked.fast = true,
                Does::Look => {}
            }
        }
    }

    fn role(&self, view: Rect, at: Pos2, all: bool) -> Does {
        // A thumb covers more than a point, so the buttons take what comes near them.
        if let Some((b, ..)) = buttons(view, all).filter(|(_, c, r)| at.distance(*c) < r + 10.0).min_by(|a, b| at.distance(a.1).total_cmp(&at.distance(b.1))) {
            return Does::Press(b);
        }
        let left = at.x < view.left() + view.width() * 0.45 && at.y > view.bottom() - (view.height() * 0.6).max(150.0);
        if left && !self.held.iter().any(|f| f.does == Does::Stick) { Does::Stick } else { Does::Look }
    }

    pub fn let_go(&mut self) {
        *self = Self::default();
    }

    pub fn draw(&self, painter: &egui::Painter, view: Rect, all: bool, icons: [Icon; 3]) {
        let p = palette();
        let (face, edge) = (p.region.gamma_multiply(0.62), Stroke::new(1.5, p.text.gamma_multiply(0.35)));
        let stick = self.held.iter().find(|f| f.does == Does::Stick);
        let c = stick.map_or(resting(view), |f| f.from);
        painter.circle(c, STICK, face, edge);
        let d = stick.map_or(Vec2::ZERO, |f| f.at - f.from);
        let d = if d.length() > STICK { d.normalized() * STICK } else { d };
        painter.circle_filled(c + d, 20.0, if stick.is_some() { p.accent } else { p.text.gamma_multiply(0.55) });
        for (b, c, r) in buttons(view, all) {
            let on = self.held.iter().any(|f| f.does == Does::Press(b));
            painter.circle(c, r, if on { p.accent } else { face }, edge);
            let ink = if on { p.on_accent() } else { p.text };
            paint_icon(painter, Rect::from_center_size(c, Vec2::splat(r * 0.8)), icons[b as usize], ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Rect = Rect { min: Pos2::ZERO, max: pos2(340.0, 500.0) };

    fn step(ctx: &egui::Context, f: &mut Fingers, touches: &[(u64, TouchPhase, [f32; 2])]) -> Asked {
        let events = touches.iter().map(|(id, phase, at)| Event::Touch { device_id: egui::TouchDeviceId(0), id: TouchId(*id), phase: *phase, pos: (*at).into(), force: None }).collect();
        let raw = egui::RawInput { screen_rect: Some(VIEW), events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| f.follow(ui.ctx(), ui.layer_id(), VIEW, true));
        out.textures_delta.clear();
        f.asked
    }

    #[test]
    fn a_thumb_steers_while_the_other_jumps_and_a_third_finger_looks() {
        use TouchPhase::*;
        let (ctx, mut f) = (egui::Context::default(), Fingers::default());
        step(&ctx, &mut f, &[(1, Start, [70.0, 420.0])]);
        let a = step(&ctx, &mut f, &[(1, Move, [70.0, 300.0])]);
        assert_eq!((a.stick, a.stroll), (vec2(0.0, 1.0), false), "pushed as far as it goes, forward");
        let a = step(&ctx, &mut f, &[(2, Start, [288.0, 444.0])]);
        assert!(a.up && a.up_now && a.stick.y > 0.9, "{a:?}");
        let a = step(&ctx, &mut f, &[(3, Start, [250.0, 100.0]), (3, Move, [260.0, 95.0])]);
        assert!(a.up && !a.up_now && a.look == vec2(10.0, -5.0), "{a:?}");
        let a = step(&ctx, &mut f, &[(1, End, [70.0, 300.0]), (2, Cancel, [288.0, 444.0])]);
        assert_eq!((a.stick, a.up, a.look), (Vec2::ZERO, false, Vec2::ZERO));
    }

    #[test]
    fn a_small_push_is_a_stroll_and_two_looking_fingers_zoom() {
        use TouchPhase::*;
        let (ctx, mut f) = (egui::Context::default(), Fingers::default());
        let a = step(&ctx, &mut f, &[(1, Start, [70.0, 420.0]), (1, Move, [90.0, 420.0])]);
        assert!(a.stroll && a.stick.x > 0.4 && a.stick.x < 0.5, "{a:?}");
        step(&ctx, &mut f, &[(1, End, [90.0, 420.0]), (4, Start, [100.0, 80.0]), (5, Start, [200.0, 80.0])]);
        let a = step(&ctx, &mut f, &[(5, Move, [240.0, 80.0])]);
        assert_eq!((a.pinch, a.look), (40.0, Vec2::ZERO));
    }
}
