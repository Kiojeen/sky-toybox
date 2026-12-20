//! Where shots are filmed. A shot is filmed in a scene, and a scene stands in a level or in the
//! studio. Picking a place for one shot finds a scene there or makes one with the same kids, and
//! moves only that shot, so the other shots stay where they were.

use super::{Film, Sel};
use crate::core::project::{LevelRef, Scene};
use crate::core::{Cx, Library, Project};
use film::camera::{CameraTrack, Pose};
use glam::Vec3;
use ui::theme::Type;
use ui::widgets::search_field_id;
use std::collections::HashMap;

/// A level by its folder id, or the studio.
pub(super) type Place = Option<String>;

/// A shot whose camera was framed on kids that move once their level has loaded: the level puts
/// them where it starts, and the camera goes with them.
#[derive(Clone, Copy, Debug)]
pub(super) struct Waiting {
    shot: u64,
    kid: u64,
    at: [f32; 3],
}

pub(super) fn place_of(scene: &Scene) -> Place {
    scene.level.as_ref().map(|l| l.id.clone())
}

pub(super) fn place_name(lib: &Library, place: &Place) -> String {
    match place {
        Some(id) => lib.level(id).map_or_else(|| id.clone(), |l| l.title.clone()),
        None => "Studio".into(),
    }
}

/// A scene that is only somewhere to act, not a design for a shared space or memory, which
/// have kids and items of their own.
fn plain(s: &Scene) -> bool {
    s.space.is_none() && s.memory.is_none()
}

/// The scene to film in at `place`: `own` when it is there already, else the first scene there,
/// else a new one named after the place, with copies of the kids of `own` dressed as they are.
pub(super) fn scene_at(project: &mut Project, lib: &Library, place: &Place, own: u64) -> u64 {
    if project.scene_by_id(own).is_some_and(|s| place_of(s) == *place) {
        return own;
    }
    if let Some(s) = project.scenes.iter().find(|s| plain(s) && place_of(s) == *place) {
        return s.id;
    }
    let like = project.scene_by_id(own).unwrap_or(project.scene()).clone();
    let id = project.new_id();
    let n = like.kids.len() as f32;
    let mut kids = Vec::with_capacity(like.kids.len());
    let mut active = 0;
    for (i, k) in like.kids.iter().enumerate() {
        let mut k = k.clone();
        k.id = project.new_id();
        if like.kids[i].id == like.active || active == 0 {
            active = k.id;
        }
        // Side by side where the place begins; a level moves them to its start when it loads.
        k.at.offset = [(i as f32 - (n - 1.0) * 0.5) * 8.0, 0.0, 0.0];
        kids.push(k);
    }
    let base = place_name(lib, place);
    let name = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base} {n}"))).find(|n| !project.scenes.iter().any(|s| &s.name == n)).unwrap_or(base);
    let level = place.clone().map(LevelRef::new);
    let pedestal = level.is_none();
    project.scenes.push(Scene { id, name, kids, active, level, pedestal, style: like.style, wind: like.wind, ..Scene::default() });
    id
}

/// Takes the open scene to `place`, unless shots of the film are filmed in it. Those shots keep
/// where they are, and the place goes to a scene of its own there, which is opened. Returns what
/// was done then, for the user; `None` when the open scene itself may move.
pub(crate) fn keep_filmed(project: &mut Project, lib: &Library, place: &Place) -> Option<String> {
    let open = project.scene();
    let shots = project.film.shots.iter().filter(|s| s.scene == open.id).count();
    if shots == 0 || !plain(open) || place_of(open) == *place {
        return None;
    }
    let (from, was) = (open.id, open.name.clone());
    let to = scene_at(project, lib, place, from);
    project.open = to;
    let name = project.scene_by_id(to).map_or_else(String::new, |s| s.name.clone());
    let these = if shots == 1 { "its shot is".to_owned() } else { format!("its {shots} shots are") };
    Some(format!("{was} keeps its map, as {these} in the film. {name} opens as a scene of its own, and Film can add a shot there"))
}

/// A camera in front of the kids of a scene, as they stand there.
pub(super) fn framing(scene: &Scene) -> Pose {
    let shown: Vec<_> = scene.kids.iter().filter(|k| k.visible).collect();
    let Some(lead) = scene.active_kid().or(shown.first().copied()) else { return Pose::default() };
    let centre = shown.iter().map(|k| Vec3::from(k.at.offset)).sum::<Vec3>() / shown.len().max(1) as f32;
    let wide = shown.iter().map(|k| Vec3::from(k.at.offset).distance(centre)).fold(0.0, f32::max);
    let yaw = lead.at.yaw_deg.to_radians();
    // A kid faces -Z at no turn.
    let ahead = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    let size = lead.at.scale.max(0.2);
    let eye = centre + ahead * (30.0 * size + wide * 1.5) + Vec3::Y * 10.0 * size;
    Pose { eye: eye.to_array(), target: (centre + Vec3::Y * 7.8 * size).to_array(), ..Pose::default() }
}

/// Which kid of `to` plays each kid of `from`: the one of the same name, else the next one in
/// order.
fn cast(from: &Scene, to: &Scene) -> HashMap<u64, u64> {
    let mut free: Vec<bool> = vec![true; to.kids.len()];
    let mut out = HashMap::new();
    for k in &from.kids {
        if let Some(j) = to.kids.iter().position(|o| o.name == k.name).filter(|j| free[*j]) {
            free[j] = false;
            out.insert(k.id, to.kids[j].id);
        }
    }
    for k in &from.kids {
        if out.contains_key(&k.id) {
            continue;
        }
        if let Some(j) = free.iter().position(|f| *f) {
            free[j] = false;
            out.insert(k.id, to.kids[j].id);
        }
    }
    out
}

/// Moves a shot into scene `to`. What each kid does goes to the kid who plays it there. In
/// another place, paths are left behind and the camera starts again in front of the kids.
pub(super) fn move_shot(project: &mut Project, shot: u64, to: u64) -> Option<Waiting> {
    let i = project.film.shots.iter().position(|s| s.id == shot)?;
    let from = project.film.shots[i].scene;
    let a = project.scene_by_id(from).cloned().unwrap_or_default();
    let b = project.scene_by_id(to)?;
    if from == to {
        return None;
    }
    let elsewhere = place_of(&a) != place_of(b);
    let cast = cast(&a, b);
    let frame = elsewhere.then(|| framing(b));
    let lead = b.active_kid().map(|k| (k.id, k.at.offset));
    let loads = b.level.as_ref().is_some_and(|l| l.origin.is_none());
    let s = &mut project.film.shots[i];
    s.scene = to;
    s.roles.retain(|r| cast.contains_key(&r.kid));
    for r in &mut s.roles {
        r.kid = cast[&r.kid];
        if elsewhere {
            r.path.clear();
        }
    }
    s.camera.follow = s.camera.follow.and_then(|k| cast.get(&k).copied());
    s.camera.look_at = s.camera.look_at.and_then(|k| cast.get(&k).copied());
    let frame = frame?;
    let lens = s.camera.keys.first().map_or(frame, |k| k.pose);
    let pose = Pose { focal_mm: lens.focal_mm, f_stop: lens.f_stop, roll_deg: lens.roll_deg, ..frame };
    s.camera.keys = CameraTrack::still(pose).keys;
    let (kid, at) = lead.filter(|_| loads)?;
    Some(Waiting { shot, kid, at })
}

impl Film {
    /// Films shot `id` at `place`, in a scene there.
    pub(super) fn film_at_place(&mut self, cx: &mut Cx, id: u64, place: &Place) {
        let Some(own) = cx.session.project.film.shot(id).map(|s| s.scene) else { return };
        let to = scene_at(&mut cx.session.project, cx.lib, place, own);
        self.move_to_scene(cx, id, to);
    }

    /// Films shot `id` in scene `to`.
    pub(super) fn move_to_scene(&mut self, cx: &mut Cx, id: u64, to: u64) {
        self.waiting.extend(move_shot(&mut cx.session.project, id, to));
        self.loose = None;
        if !matches!(self.sel, Sel::Sound(_) | Sel::Title(_)) {
            self.sel = Sel::Shot;
        }
        cx.ctx.request_repaint();
    }

    /// A new shot after the one under the playhead, filmed at `place` with the kids of this one.
    pub(super) fn add_shot_at(&mut self, cx: &mut Cx, place: &Place) {
        let project = &mut cx.session.project;
        let own = self.now(&project.film).map_or(project.open, |(i, _)| project.film.shots[i].scene);
        let to = scene_at(project, cx.lib, place, own);
        self.add_shot_in(cx, to);
    }

    /// A new shot after the one under the playhead, filmed in scene `to` from in front of its
    /// kids.
    pub(super) fn add_shot_in(&mut self, cx: &mut Cx, to: u64) {
        let Some(scene) = cx.session.project.scene_by_id(to) else { return };
        let (pose, lead) = (framing(scene), scene.active_kid().map(|k| (k.id, k.at.offset)));
        let loads = scene.level.as_ref().is_some_and(|l| l.origin.is_none());
        self.add_shot(cx, to, pose, false);
        if let (Some((i, _)), Some((kid, at)), true) = (self.now(&cx.session.project.film), lead, loads) {
            self.waiting.push(Waiting { shot: cx.session.project.film.shots[i].id, kid, at });
        }
        self.unfilmed = None;
    }

    /// Takes the cameras of shots framed before their level loaded along with their kids, now
    /// that it has put them at its start.
    pub(super) fn carry_waiting(&mut self, project: &mut Project) {
        let Project { film, scenes, .. } = project;
        self.waiting.retain(|w| {
            let Some(shot) = film.shot_mut(w.shot) else { return false };
            let Some(scene) = scenes.iter().find(|s| s.id == shot.scene) else { return false };
            if scene.level.as_ref().is_none_or(|l| l.origin.is_none()) {
                return scene.level.is_some();
            }
            if let Some(k) = scene.kid(w.kid) {
                let by = Vec3::from(k.at.offset) - Vec3::from(w.at);
                for key in &mut shot.camera.keys {
                    key.pose.eye = (Vec3::from(key.pose.eye) + by).to_array();
                    key.pose.target = (Vec3::from(key.pose.target) + by).to_array();
                }
            }
            false
        });
    }
}

/// Every place to film in, those the project has scenes in first, with a search. Returns the one
/// clicked. `now` is marked.
pub(super) fn place_list(ui: &mut egui::Ui, lib: &Library, project: &Project, salt: &str, now: Option<&Place>) -> Option<Place> {
    ui.set_min_width(250.0);
    let id = egui::Id::NULL.with((salt, "place-search"));
    let mut text: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    search_field_id(ui, &mut text, "Search levels and realms", Some(id.with("field")), ui.available_width());
    // Typing searches at once.
    if ui.memory(|m| m.focused().is_none()) {
        ui.memory_mut(|m| m.request_focus(id.with("field")));
    }
    ui.data_mut(|d| d.insert_temp(id, text.clone()));
    let q = text.trim().to_lowercase();
    let mut out = None;
    let mut row = |ui: &mut egui::Ui, place: Place, name: &str, about: &str| {
        let on = now == Some(&place);
        let r = ui.add(egui::Button::selectable(on, name).right_text(Type::Caption.weak(about)).min_size(egui::vec2(ui.available_width(), 0.0)));
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, name));
        if r.clicked() {
            out = Some(place);
            ui.data_mut(|d| d.remove::<String>(id));
            ui.close();
        }
    };
    let fits = |title: &str, realm: &str, id: &str| q.is_empty() || [title, realm, id].iter().any(|s| s.to_lowercase().contains(&q));
    let mut used: Vec<(Place, &str)> = Vec::new();
    for s in project.scenes.iter().filter(|s| plain(s)) {
        let p = place_of(s);
        if !used.iter().any(|(u, _)| *u == p) {
            used.push((p, &s.name));
        }
    }
    egui::ScrollArea::vertical().max_height(340.0).auto_shrink([false, true]).show(ui, |ui| {
        let realm_of = |p: &Place| p.as_ref().and_then(|id| lib.level(id)).map_or("", |l| l.realm);
        let shown: Vec<_> = used.iter().filter(|(p, _)| fits(&place_name(lib, p), realm_of(p), p.as_deref().unwrap_or(""))).collect();
        if !shown.is_empty() {
            ui.label(Type::Caption.weak("In this project"));
            for (p, scene) in shown {
                row(ui, p.clone(), &place_name(lib, p), scene);
            }
        }
        if !used.iter().any(|(p, _)| p.is_none()) && fits("Studio", "", "") {
            ui.label(Type::Caption.weak("Studio"));
            row(ui, None, "Studio", "small sets");
        }
        let mut realm = "";
        for l in lib.levels.iter() {
            if used.iter().any(|(p, _)| p.as_deref() == Some(l.id.as_str())) || !fits(&l.title, l.realm, &l.id) {
                continue;
            }
            if l.realm != realm {
                realm = l.realm;
                ui.add_space(2.0);
                ui.label(Type::Caption.weak(realm));
            }
            row(ui, Some(l.id.clone()), &l.title, "");
        }
        if lib.levels.is_empty() {
            ui.label(Type::Caption.weak("The game's levels are still being read"));
        }
    });
    out
}
