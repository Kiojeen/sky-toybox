//! The user's own camera in the game's world: it flies wherever they like, whatever the game
//! looks at. Everything here is in metres, as the levels are.

use super::prefs::LivePrefs;
use egui::{CursorIcon, Key, PointerButton, Pos2, Rect, Response, pos2};
use glam::{Mat3, Mat4, Vec2, Vec3};
use live::world::Camera;

/// Closest a surface may be and still be drawn.
const NEAR: f32 = 0.05;
pub const SPEED: std::ops::RangeInclusive<f32> = 0.5..=80.0;
/// Field of view, degrees.
pub const FOV: std::ops::RangeInclusive<f32> = 15.0..=100.0;
/// Levels end long before this.
const FAR_AWAY: f32 = 20_000.0;
/// How long going somewhere takes, seconds.
const GLIDE: f32 = 0.7;

struct Glide {
    from: Fly,
    to: Fly,
    at: f32,
}

pub struct Flight {
    pub now: Fly,
    glide: Option<Glide>,
    /// Keeps what speed it has for a moment, so stops are soft.
    drift: Vec3,
    /// Goes along with the game's camera.
    pub riding: bool,
}

/// A place to look from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fly {
    pub eye: Vec3,
    /// Radians around the vertical; 0 looks along +Z.
    pub yaw: f32,
    /// Radians up from the horizon.
    pub pitch: f32,
}

impl Default for Fly {
    fn default() -> Self {
        Self { eye: Vec3::ZERO, yaw: 0.0, pitch: 0.0 }
    }
}

impl Fly {
    pub fn looking(eye: Vec3, at: Vec3) -> Self {
        let d = (at - eye).normalize_or(Vec3::Z);
        Self { eye, yaw: d.x.atan2(d.z), pitch: d.y.clamp(-1.0, 1.0).asin() }
    }

    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(sy * cp, sp, cy * cp)
    }

    /// Right, up and forward.
    pub fn axes(&self) -> Mat3 {
        let f = self.forward();
        let (s, c) = self.yaw.sin_cos();
        let r = Vec3::new(-c, 0.0, s);
        Mat3::from_cols(r, r.cross(f), f)
    }

    pub fn view(&self) -> Mat4 {
        Mat4::look_to_rh(self.eye, self.forward(), Vec3::Y)
    }

    fn turn(&mut self, by: Vec2) {
        self.yaw = (self.yaw - by.x).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch - by.y).clamp(-1.54, 1.54);
    }

    fn between(&self, to: &Self, t: f32) -> Self {
        use std::f32::consts::{PI, TAU};
        let turn = (to.yaw - self.yaw + PI).rem_euclid(TAU) - PI;
        Self { eye: self.eye.lerp(to.eye, t), yaw: self.yaw + turn * t, pitch: self.pitch + (to.pitch - self.pitch) * t }
    }
}

/// How the picture maps to the world.
#[derive(Clone, Copy)]
pub struct Eye {
    pub fly: Fly,
    pub view: Mat4,
    pub proj: Mat4,
    pub rect: Rect,
}

impl Eye {
    pub fn new(fly: Fly, fov: f32, rect: Rect) -> Self {
        let aspect = (rect.width() / rect.height().max(1.0)).clamp(0.05, 20.0);
        let proj = Mat4::perspective_infinite_reverse_rh(fov.to_radians(), aspect, NEAR);
        Self { fly, view: fly.view(), proj, rect }
    }

    /// Where a point shows, and how far in front it is; `None` behind the eye.
    pub fn screen(&self, p: Vec3) -> Option<(Pos2, f32)> {
        let c = self.proj * self.view * p.extend(1.0);
        (c.w > NEAR).then(|| {
            let n = c.truncate() / c.w;
            (pos2(self.rect.center().x + n.x * self.rect.width() * 0.5, self.rect.center().y - n.y * self.rect.height() * 0.5), c.w)
        })
    }

    /// The two ends of a line as they show, cut off at the eye.
    pub fn line(&self, a: Vec3, b: Vec3) -> Option<[Pos2; 2]> {
        let depth = |p: Vec3| -(self.view.transform_point3(p).z) - 2.0 * NEAR;
        let (da, db) = (depth(a), depth(b));
        if da <= 0.0 && db <= 0.0 {
            return None;
        }
        let cut = a + (b - a) * (da / (da - db)).clamp(0.0, 1.0);
        let (a, b) = if da <= 0.0 { (cut, b) } else if db <= 0.0 { (a, cut) } else { (a, b) };
        Some([self.screen(a)?.0, self.screen(b)?.0])
    }
}

impl Default for Flight {
    fn default() -> Self {
        Self { now: Fly::default(), glide: None, drift: Vec3::ZERO, riding: false }
    }
}

impl Flight {
    /// There at once.
    pub fn put(&mut self, to: Fly) {
        (self.now, self.glide, self.drift) = (to, None, Vec3::ZERO);
    }

    /// There in a moment, so the user sees where it went.
    pub fn go(&mut self, to: Fly) {
        self.riding = false;
        self.drift = Vec3::ZERO;
        self.glide = Some(Glide { from: self.now, to, at: 0.0 });
    }

    /// In front of something `size` metres large, seen from the side the camera is on.
    pub fn go_see(&mut self, middle: Vec3, size: f32, fov: f32) {
        let back = (size * 0.5 / (fov.to_radians() * 0.5).sin()).clamp(1.2, 400.0) * 1.25;
        let mut side = self.now.eye - middle;
        side.y = 0.0;
        let side = side.normalize_or(Vec3::Z);
        self.go(Fly::looking(middle + (side + Vec3::Y * 0.28).normalize() * back, middle));
    }

    /// Where the game's camera is.
    pub fn of_game(c: &Camera) -> Fly {
        Fly::looking(c.eye, c.eye + c.forward())
    }

    /// Takes the keyboard and the mouse. Returns whether it moved.
    pub fn steer(&mut self, ui: &egui::Ui, r: &Response, prefs: &mut LivePrefs, dt: f32) -> bool {
        let before = self.now;
        let typing = ui.ctx().egui_wants_keyboard_input();
        let (delta, scroll, shift, command) = ui.input(|i| (i.pointer.delta(), i.smooth_scroll_delta.y, i.modifiers.shift, i.modifiers.command || i.modifiers.alt));
        let mut own = false;

        // A drag across the height of the view turns by as much as the view shows.
        let per_point = prefs.fov.to_radians() / r.rect.height().max(1.0);
        let slide = r.dragged_by(PointerButton::Secondary) || r.dragged_by(PointerButton::Middle);
        if slide {
            let m = self.now.axes();
            self.now.eye += (m.x_axis * -delta.x + m.y_axis * delta.y) * prefs.speed * 0.004;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            own = delta != egui::Vec2::ZERO;
        } else if r.dragged_by(PointerButton::Primary) {
            self.now.turn(Vec2::new(-delta.x, -delta.y) * per_point);
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            own = delta != egui::Vec2::ZERO;
        }
        if r.contains_pointer() && scroll.abs() > 0.01 {
            if r.dragged() {
                // While looking around, the wheel sets how fast the keys fly.
                prefs.speed = (prefs.speed * (scroll * 0.004).exp()).clamp(*SPEED.start(), *SPEED.end());
            } else {
                self.now.eye += self.now.forward() * scroll * prefs.speed * 0.006;
                own = true;
            }
        }

        let mut wish = Vec3::ZERO;
        if !typing && !command {
            ui.input(|i| {
                let on = |k: Key, other: Key| f32::from(i.key_down(k) || i.key_down(other));
                wish.x = on(Key::D, Key::ArrowRight) - on(Key::A, Key::ArrowLeft);
                wish.z = on(Key::W, Key::ArrowUp) - on(Key::S, Key::ArrowDown);
                wish.y = on(Key::E, Key::PageUp) - on(Key::Q, Key::PageDown);
            });
        }
        let m = self.now.axes();
        let wish = (m.x_axis * wish.x + Vec3::Y * wish.y + m.z_axis * wish.z).normalize_or_zero() * prefs.speed * if shift { 4.0 } else { 1.0 };
        own |= wish != Vec3::ZERO;
        // Nine tenths of the way to the wished speed within a seventh of a second.
        self.drift += (wish - self.drift) * (1.0 - (-16.0 * dt).exp());
        if self.drift.length_squared() < 1e-4 {
            self.drift = Vec3::ZERO;
        }

        if own {
            (self.glide, self.riding) = (None, false);
        }
        if let Some(g) = &mut self.glide {
            g.at += dt / GLIDE;
            let t = g.at.clamp(0.0, 1.0);
            self.now = g.from.between(&g.to, t * t * (3.0 - 2.0 * t));
            if t >= 1.0 {
                self.glide = None;
            }
        } else {
            self.now.eye += self.drift * dt;
        }
        self.now.eye = self.now.eye.clamp(Vec3::splat(-FAR_AWAY), Vec3::splat(FAR_AWAY));
        before != self.now || self.glide.is_some()
    }

    /// Follows the game's camera, softly, as it is only seen now and then.
    pub fn ride(&mut self, camera: &Camera, dt: f32) {
        let to = Self::of_game(camera);
        self.now = if self.now.eye.distance(to.eye) > 60.0 { to } else { self.now.between(&to, 1.0 - (-7.0 * dt).exp()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn looking_at_something_puts_it_in_the_middle() {
        let rect = Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 600.0));
        for (eye, at) in [(Vec3::new(3.0, 2.0, -5.0), Vec3::new(1.0, 1.0, 4.0)), (Vec3::ZERO, Vec3::new(-8.0, 3.0, -2.0))] {
            let e = Eye::new(Fly::looking(eye, at), 55.0, rect);
            let (p, depth) = e.screen(at).unwrap();
            assert!(p.distance(rect.center()) < 0.1 && (depth - eye.distance(at)).abs() < 1e-2);
            assert!(e.screen(eye - (at - eye)).is_none());
            // What is to the right shows on the right, and what is above shows higher.
            let m = e.fly.axes();
            assert!(e.screen(at + m.x_axis).unwrap().0.x > p.x + 1.0);
            assert!(e.screen(at + m.y_axis).unwrap().0.y < p.y - 1.0);
            // A line from in front to behind ends at the eye, not across the picture.
            assert!(e.line(at, eye - (at - eye)).is_some());
            assert!(e.line(eye - m.z_axis, eye - m.z_axis * 2.0).is_none());
        }
    }

    #[test]
    fn turning_takes_the_short_way() {
        let (a, b) = (Fly { yaw: 0.1, ..Fly::default() }, Fly { yaw: 6.2, ..Fly::default() });
        let mid = a.between(&b, 0.5).yaw;
        assert!(mid.abs() < 0.1, "{mid}");
        assert!((a.between(&b, 1.0).yaw.sin() - b.yaw.sin()).abs() < 1e-5);
    }

    #[test]
    fn going_to_see_something_ends_with_it_in_view() {
        let mut f = Flight::default();
        f.put(Fly { eye: Vec3::new(50.0, 3.0, 10.0), yaw: 2.0, pitch: 0.0 });
        f.riding = true;
        f.go_see(Vec3::new(5.0, 1.0, 5.0), 2.0, 55.0);
        let to = f.glide.as_ref().unwrap().to;
        assert!(!f.riding && to.eye.distance(Vec3::new(5.0, 1.0, 5.0)) < 6.0);
        let e = Eye::new(to, 55.0, Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0)));
        assert!(e.screen(Vec3::new(5.0, 1.0, 5.0)).unwrap().0.distance(pos2(50.0, 50.0)) < 0.1);
    }
}
