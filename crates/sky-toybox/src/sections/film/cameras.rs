//! Ways to set the camera of a shot at once: moves, angles, saved views, the game's cameras.

use super::{Film, Sel};
use crate::core::Cx;
use crate::stage::tour::look_through;
use crate::stage::view::preset_label;
use crate::stage::{Stage, camera_of, film as staged};
use glam::Vec3;
use sky_data::scene::LEVEL_SCALE;
use sky_data::world::camera_spots::CameraSpot;
use sky_film::camera::{CameraKey, Ease, Move, Pose};
use sky_render::camera::{CameraPreset, OrbitCamera};
use sky_ui::icon::Icon;
use sky_ui::widgets::{empty_state, fold, hint, scroll_body, text_row};

/// Two columns of buttons. Returns the one clicked.
fn choices<T: Copy>(ui: &mut egui::Ui, all: &[T], label: impl Fn(T) -> &'static str, about: impl Fn(T) -> &'static str) -> Option<T> {
    let mut out = None;
    for pair in all.chunks(2) {
        ui.columns(2, |cols| {
            for (ui, &x) in cols.iter_mut().zip(pair) {
                let r = ui.add_sized([ui.available_width(), 24.0], egui::Button::new(label(x)));
                let r = if about(x).is_empty() { r } else { r.on_hover_text(about(x)) };
                if r.clicked() {
                    out = Some(x);
                }
            }
        });
    }
    out
}

impl Film {
    pub(super) fn cameras(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let (Some((i, t)), Some((scene_id, pose))) = (self.now(&cx.session.project.film), self.pose_now(cx)) else {
            empty_state(ui, Icon::Camera, "No shot yet", "Add a shot first; its camera is set here.", None);
            return;
        };
        scroll_body(ui, "film-cameras", |ui| {
            let mut keys: Option<Vec<CameraKey>> = None;
            let mut aim: Option<Pose> = None;
            let secs = cx.session.project.film.shots[i].secs;
            fold(ui, "Moves", true, |ui| {
                if let Some(m) = choices(ui, &Move::ALL, Move::label, Move::hint) {
                    keys = Some(m.keys(pose, secs));
                }
                hint(ui, "A move starts from the view you see and takes the whole shot. It replaces the shot's keys.");
            });
            let scene = cx.session.project.scene_by_id(scene_id).unwrap_or(cx.session.project.scene());
            fold(ui, "Angles on the kid", true, |ui| {
                if let Some(p) = choices(ui, &CameraPreset::ALL, preset_label, |_| "")
                    && let Some(kid) = scene.active_kid()
                {
                    // Around where the kid is now, not where the scene has it.
                    let at = staged::place_of(cx.session.project.film.shots[i].role(kid.id), kid, t);
                    let there = crate::core::Scene { active: kid.id, kids: vec![crate::core::Kid { at, ..kid.clone() }], ..Default::default() };
                    let own = std::mem::take(&mut stage.camera);
                    stage.use_angle(p, &there);
                    let new = std::mem::replace(&mut stage.camera, own);
                    aim = Some(keeping(&pose, &new));
                }
            });
            if !scene.bookmarks.is_empty() {
                fold(ui, "Saved views", true, |ui| {
                    for b in &scene.bookmarks {
                        if text_row(ui, false, Some(Icon::Bookmark), &b.name, "").clicked() {
                            aim = Some(keeping(&pose, &camera_of(&b.camera)));
                        }
                    }
                });
            }
            if let Some(s) = self.spots.show(ui, cx, stage.set().is_ready(), scene)
                && let Some(origin) = scene.level.as_ref().and_then(|l| l.origin)
            {
                keys = Some(artist(&s, origin, secs));
            }
            if let Some(k) = keys {
                let shot = &mut cx.session.project.film.shots[i];
                shot.camera.keys = k;
                (shot.camera.follow, shot.camera.look_at) = (None, None);
                (self.sel, self.loose) = (Sel::Shot, None);
                ui.ctx().request_repaint();
            }
            if let Some(p) = aim {
                self.aim_shot(cx, p);
            }
        });
    }
}

/// A view with the blur the shot already has.
fn keeping(was: &Pose, c: &OrbitCamera) -> Pose {
    Pose { f_stop: was.f_stop, focus: was.focus, ..staged::pose_of(c) }
}

/// The game's own camera with the lens and the slow drift its artists gave it.
fn artist(s: &CameraSpot, origin: [f32; 3], secs: f32) -> Vec<CameraKey> {
    let mut c = OrbitCamera::default();
    look_through(&mut c, origin, s);
    let a = staged::pose_of(&c);
    let first = CameraKey { t: 0.0, pose: a, ease: Ease::Linear };
    if s.drift.length_squared() < 1e-8 {
        return vec![first];
    }
    let right = s.look.cross(s.up).normalize_or(Vec3::X);
    let by = (right * s.drift.x + s.up * s.drift.y + s.look * s.drift.z) * LEVEL_SCALE * secs;
    let moved = |p: [f32; 3]| (Vec3::from(p) + by).to_array();
    vec![first, CameraKey { t: secs, pose: Pose { eye: moved(a.eye), target: moved(a.target), ..a }, ease: Ease::Linear }]
}
