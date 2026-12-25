//! What is selected on the timeline, and the film as a whole.

use super::{Film, Sel, places};
use crate::core::pick::Pick;
use crate::core::project::Scene;
use crate::core::{Action, Cx};
use crate::stage::clips;
use film::camera::{CameraKey, Ease, Hold, Lens};
use film::{Aspect, FocusOn, Join, Shot, SoundSource, TitlePlace, TitleStyle};
use ui::icon::{Icon, icon_button, icon_text_button, icon_text_toggle, icon_toggle};
use ui::theme::{Type, space};
use ui::widgets::{StatusKind, ValueFormat, empty_state, hint, property, property_with, scroll_body, section_label, segmented, slider_row, status_box, text_row, toggle_row};

const SECS: ValueFormat = ValueFormat::unit(2, " s");
const MM: ValueFormat = ValueFormat::unit(0, " mm");
/// Studio units a second; a kid stands about ten tall.
const PACE: ValueFormat = ValueFormat::unit(1, " u/s");
/// The lenses the game's own cut scenes are filmed with.
const LENSES: [(u32, &str); 5] = [(16, "16"), (22, "22"), (35, "35"), (50, "50"), (80, "80")];
/// Tenths of an f-number; 0 keeps everything sharp.
const STOPS: [(u32, &str); 5] = [(0, "Off"), (80, "f/8"), (40, "f/4"), (20, "f/2"), (14, "f/1.4")];

fn name_field(ui: &mut egui::Ui, name: &mut String) {
    property_with(ui, "Name", |ui| ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY)));
}

fn secs_row(ui: &mut egui::Ui, key: &str, v: &mut f32, least: f32, most: f32) -> bool {
    property_with(ui, key, |ui| ui.add_sized([72.0, ui::theme::control()], SECS.drag(v, least..=most).speed(0.02))).changed()
}

/// Lens, blur, focus and tilt. `focus` is the shot's scene and the kid it keeps sharp. True when
/// something changed.
fn lens_rows(ui: &mut egui::Ui, k: &mut CameraKey, focus: Option<(&Scene, &mut FocusOn)>) -> bool {
    let before = *k;
    let mut kid_changed = false;
    let p = &mut k.pose;
    property_with(ui, "Preset", |ui| {
        egui::ComboBox::from_id_salt("lens-preset").width(ui.available_width()).selected_text(Lens::of(p).map_or("Your own", Lens::label)).show_ui(ui, |ui| {
            for l in Lens::ALL {
                if ui.selectable_label(Lens::of(p) == Some(l), l.label()).on_hover_text(l.hint()).clicked() {
                    l.apply(p);
                }
            }
        });
    });
    let mut mm = LENSES.iter().map(|l| l.0).find(|l| (*l as f32 - p.focal_mm).abs() < 0.5).unwrap_or(0);
    property_with(ui, "Lens", |ui| {
        if segmented(ui, &mut mm, &LENSES) {
            p.focal_mm = mm as f32;
        }
    });
    slider_row(ui, "Length", &mut p.focal_mm, 12.0..=200.0, 35.0, MM);
    let mut stop = STOPS.iter().map(|s| s.0).find(|s| (*s as f32 / 10.0 - p.f_stop).abs() < 0.05).unwrap_or(u32::MAX);
    property_with(ui, "Blur", |ui| {
        if segmented(ui, &mut stop, &STOPS) {
            p.f_stop = stop as f32 / 10.0;
        }
    });
    if p.f_stop > 0.0 {
        let (scene, on) = focus.unzip();
        let mut chosen = on.as_deref().copied().unwrap_or_default();
        let kids = scene.map_or(&[][..], |s| s.kids.as_slice());
        let now = match chosen {
            _ if p.focus > 0.0 => "A distance",
            FocusOn::InView => "The kid in view",
            FocusOn::Everyone => "Every kid",
            FocusOn::Kid(id) => kids.iter().find(|k| k.id == id).map_or("The kid in view", |k| k.name.as_str()),
        };
        property_with(ui, "Focus on", |ui| {
            egui::ComboBox::from_id_salt("lens-focus").width(ui.available_width()).selected_text(now).show_ui(ui, |ui| {
                let on_kids = p.focus <= 0.0;
                let mut choice = |ui: &mut egui::Ui, what: FocusOn, label: &str, tip: &str| {
                    if ui.selectable_label(on_kids && chosen == what, label).on_hover_text(tip).clicked() {
                        (p.focus, chosen) = (0.0, what);
                    }
                };
                choice(ui, FocusOn::InView, "The kid in view", "The kid the camera looks at, or the one in the middle of the picture");
                for k in kids {
                    choice(ui, FocusOn::Kid(k.id), &k.name, "This kid stays sharp wherever it goes");
                }
                if kids.len() > 1 {
                    choice(ui, FocusOn::Everyone, "Every kid", "All the kids stay sharp; only what is nearer or farther blurs");
                }
                if ui.selectable_label(!on_kids, "A distance").on_hover_text("Everything this far from the camera is sharp").clicked() && on_kids {
                    p.focus = p.focus_distance();
                }
            });
        });
        if let Some(on) = on
            && *on != chosen
        {
            *on = chosen;
            kid_changed = true;
        }
        if p.focus > 0.0 {
            slider_row(ui, "Focus at", &mut p.focus, 2.0..=200.0, 30.0, ValueFormat::plain(0));
        }
    }
    slider_row(ui, "Tilt", &mut p.roll_deg, -45.0..=45.0, 0.0, ValueFormat::DEGREES);
    *k != before || kid_changed
}

fn kid_choice(ui: &mut egui::Ui, key: &str, v: &mut Option<u64>, scene: &Scene, none: &str) {
    property_with(ui, key, |ui| {
        let now = v.and_then(|id| scene.kid(id)).map_or(none, |k| k.name.as_str());
        egui::ComboBox::from_id_salt(key).width(ui.available_width()).selected_text(now).show_ui(ui, |ui| {
            ui.selectable_value(v, None, none);
            for k in &scene.kids {
                ui.selectable_value(v, Some(k.id), &k.name);
            }
        });
    });
}

/// A camera that goes along with a kid: who, whether it turns as the kid turns, and how soon it
/// catches up.
fn follow_rows(ui: &mut egui::Ui, shot: &mut Shot, scene: &Scene) {
    let was = shot.camera.follow;
    kid_choice(ui, "Follows", &mut shot.camera.follow, scene, "Nobody");
    let Some(kid) = shot.camera.follow.and_then(|id| scene.kid(id)) else { return };
    if was.is_none() && shot.camera.lag <= 0.0 {
        shot.camera.lag = film::camera::FOLLOW_LAG;
    }
    let c = &mut shot.camera;
    toggle_row(ui, "Turns as it turns", &mut c.turns_with);
    slider_row(ui, "Catches up in", &mut c.lag, 0.0..=film::camera::MOST_LAG, film::camera::FOLLOW_LAG, SECS);
    let tip = "One key a little above and behind, looking the way it goes. Replaces the keys of the shot";
    if icon_text_button(ui, Icon::Camera, &format!("Start behind {}", kid.name)).on_hover_text(tip).clicked() {
        let focal = c.keys.first().map_or(35.0, |k| k.pose.focal_mm);
        let pose = crate::stage::film::behind(shot, kid, focal);
        shot.camera.keys = film::CameraTrack::still(pose).keys;
        shot.camera.turns_with = true;
    }
}

impl Film {
    pub(super) fn details(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        if cx.session.project.film.is_empty() && !matches!(self.sel, Sel::Sound(_) | Sel::Title(_)) {
            empty_state(ui, Icon::Film, "No shot yet", "What you select on the timeline is changed here.", None);
            return;
        }
        scroll_body(ui, "film-details", |ui| {
            match self.sel {
                Sel::Shot => self.shot_details(ui, cx),
                Sel::Key(shot, i) => self.key_details(ui, cx, shot, i),
                Sel::Kid(kid) => self.kid_details(ui, cx, kid),
                Sel::Act { shot, kid, id } => self.act_details(ui, cx, shot, kid, id),
                Sel::Mark { shot, kid, i } => self.mark_details(ui, cx, shot, kid, i),
                Sel::Sound(id) => self.sound_details(ui, cx, id),
                Sel::Title(id) => self.title_details(ui, cx, id),
            }
            self.copy_row(ui, cx);
        });
    }

    /// Copy and paste for whatever is selected, as Ctrl+C and Ctrl+V do.
    fn copy_row(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let copyable = self.copyable(cx);
        let pasting = self.copied.as_ref().map(|c| c.name());
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            let r = ui.add_enabled_ui(copyable.is_some(), |ui| icon_text_button(ui, Icon::Copy, "Copy")).inner;
            if r.on_hover_text("Keep a copy to paste somewhere else  Ctrl+C").on_disabled_hover_text("Nothing here can be copied").clicked() {
                self.copy(cx, false);
            }
            let r = ui.add_enabled_ui(pasting.is_some(), |ui| icon_text_button(ui, Icon::Paste, "Paste")).inner;
            let tip = pasting.map_or("Nothing is copied yet".to_owned(), |w| format!("Put the copied {w} at the playhead  Ctrl+V"));
            if r.on_hover_text(&tip).on_disabled_hover_text(&tip).clicked() {
                self.paste(cx);
            }
        });
    }

    /// Where the shot is filmed: the place, and the scene there that gives the kids.
    fn where_rows(&mut self, ui: &mut egui::Ui, cx: &mut Cx, i: usize) {
        let project = &cx.session.project;
        let shot = &project.film.shots[i];
        let (id, own) = (shot.id, shot.scene);
        let scene = project.scene_by_id(own);
        let here = scene.map(places::place_of);
        let mut place = None;
        property_with(ui, "Place", |ui| {
            let now = here.as_ref().map_or("Missing".to_owned(), |p| places::place_name(cx.lib, p));
            let r = egui::ComboBox::from_id_salt("shot-place")
                .width(ui.available_width())
                .height(400.0)
                .selected_text(now)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show_ui(ui, |ui| place = places::place_list(ui, cx.lib, project, "shot-place", here.as_ref()));
            r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Place"));
            r.response.on_hover_text("The level this shot is filmed in. Another place moves only this shot, into a scene there with the same kids");
        });
        let mut to = own;
        let named = |s: &Scene| match places::place_name(cx.lib, &places::place_of(s)) {
            p if p == s.name => p,
            p => format!("{}, {p}", s.name),
        };
        property_with(ui, "Filmed in", |ui| {
            let now = scene.map_or("Missing".to_owned(), named);
            let r = egui::ComboBox::from_id_salt("shot-scene").width(ui.available_width()).selected_text(now).show_ui(ui, |ui| {
                for s in &project.scenes {
                    ui.selectable_value(&mut to, s.id, named(s));
                }
            });
            r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Filmed in"));
            r.response.on_hover_text("The scene gives the kids, their clothes and where they stand. The top bar opens the scene of the shot at the playhead");
        });
        if let Some(p) = place.filter(|p| Some(p) != here.as_ref()) {
            self.film_at_place(cx, id, &p);
        } else if to != own {
            self.move_to_scene(cx, id, to);
        }
    }

    fn shot_details(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some((i, _)) = self.now(&cx.session.project.film) else { return };
        name_field(ui, &mut cx.session.project.film.shots[i].name);
        self.where_rows(ui, cx, i);
        let Some((i, t)) = self.now(&cx.session.project.film) else { return };
        let project = &mut cx.session.project;
        let shot = &mut project.film.shots[i];
        secs_row(ui, "Length", &mut shot.secs, film::model::MIN_SHOT, 600.0);

        section_label(ui, "Starts with");
        if i == 0 {
            hint(ui, "The first shot. Fades at both ends of the film are under Film.");
        } else {
            join_rows(ui, &mut shot.join);
        }

        section_label(ui, "Camera");
        let Some(scene) = project.scenes.iter().find(|s| s.id == shot.scene) else { return };
        if let Some(first) = shot.camera.keys.first().copied() {
            let mut k = first;
            if lens_rows(ui, &mut k, Some((scene, &mut shot.camera.focus_on))) {
                // Changes the same thing in every key and leaves the rest of each alone.
                for x in &mut shot.camera.keys {
                    for (now, (old, new)) in [
                        (&mut x.pose.focal_mm, (first.pose.focal_mm, k.pose.focal_mm)),
                        (&mut x.pose.f_stop, (first.pose.f_stop, k.pose.f_stop)),
                        (&mut x.pose.focus, (first.pose.focus, k.pose.focus)),
                        (&mut x.pose.roll_deg, (first.pose.roll_deg, k.pose.roll_deg)),
                    ] {
                        if old != new {
                            *now = new;
                        }
                    }
                }
            }
        }
        follow_rows(ui, shot, scene);
        kid_choice(ui, "Looks at", &mut shot.camera.look_at, scene, "Where it points");
        let shake = &mut shot.camera.shake;
        property_with(ui, "Held", |ui| {
            egui::ComboBox::from_id_salt("hold").width(ui.available_width()).selected_text(Hold::of(shake).map_or("Your own", Hold::label)).show_ui(ui, |ui| {
                for h in Hold::ALL {
                    if ui.selectable_label(Hold::of(shake) == Some(h), h.label()).on_hover_text(h.hint()).clicked() {
                        h.apply(shake);
                    }
                }
            });
        });
        if shake.amount > 0.0 {
            slider_row(ui, "Shake", &mut shake.amount, 0.0..=2.0, 0.0, ValueFormat::PERCENT);
            slider_row(ui, "Restless", &mut shake.speed, 0.3..=4.0, 1.0, ValueFormat::PERCENT);
        }

        section_label(ui, "Kids");
        let mut pick = None;
        for k in &scene.kids {
            let mut hidden = shot.hides(k.id);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), ui::theme::row()), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_height(ui::theme::row());
                if icon_toggle(ui, false, if hidden { Icon::EyeClosed } else { Icon::Eye }, "In this shot").clicked() {
                    hidden = !hidden;
                    shot.role_mut(k.id).hidden = hidden;
                }
                let does = shot.role(k.id).map_or(String::new(), |r| match (r.act_at(t), r.path.len()) {
                    (Some(a), _) => a.label.clone(),
                    (None, 2..) => "walks".into(),
                    _ => String::new(),
                });
                if text_row(ui, false, Some(Icon::Kid), &k.name, &does).clicked() {
                    pick = Some(k.id);
                }
            });
        }
        ui.add_space(space::S);
        let mut gone = false;
        ui.horizontal(|ui| {
            if icon_text_button(ui, Icon::Copy, "Duplicate").clicked() {
                self.duplicate(cx);
            }
            gone = icon_text_button(ui, Icon::Trash, "Delete").clicked();
        });
        if let Some(id) = pick {
            cx.session.project.scene_mut().active = id;
            self.sel = Sel::Kid(id);
        }
        if gone {
            self.delete(cx);
        }
    }

    fn key_details(&mut self, ui: &mut egui::Ui, cx: &mut Cx, id: u64, i: usize) {
        let project = &mut cx.session.project;
        let Some(shot) = project.film.shot_mut(id) else { return };
        let scene = project.scenes.iter().find(|s| s.id == shot.scene);
        let (secs, n) = (shot.secs, shot.camera.keys.len());
        let before = if i > 0 { shot.camera.keys[i - 1].t + 0.04 } else { 0.0 };
        let after = shot.camera.keys.get(i + 1).map_or(secs, |k| k.t - 0.04);
        let (keys, focus_on) = (&mut shot.camera.keys, &mut shot.camera.focus_on);
        let k = &mut keys[i];
        ui.label(Type::Strong.text(format!("Camera key {} of {n}", i + 1)));
        ui.add_space(space::XS);
        secs_row(ui, "Time", &mut k.t, before, after.max(before));
        lens_rows(ui, k, scene.map(|s| (s, focus_on)));
        if i + 1 < n {
            property_with(ui, "To the next", |ui| {
                egui::ComboBox::from_id_salt("ease").width(ui.available_width()).selected_text(k.ease.label()).show_ui(ui, |ui| {
                    for e in Ease::ALL {
                        ui.selectable_value(&mut k.ease, e, e.label()).on_hover_text(e.hint());
                    }
                });
            });
        }
        ui.add_space(space::S);
        hint(ui, "Drag the picture with the playhead on this key to move the camera.");
        if n > 1 && icon_text_button(ui, Icon::Trash, "Delete key").clicked() {
            self.delete(cx);
        }
    }

    fn kid_details(&mut self, ui: &mut egui::Ui, cx: &mut Cx, kid: u64) {
        let Some((i, _)) = self.now(&cx.session.project.film) else { return };
        let project = &mut cx.session.project;
        let shot: &mut Shot = &mut project.film.shots[i];
        let Some(k) = project.scenes.iter().find(|s| s.id == shot.scene).and_then(|s| s.kid(kid)) else {
            hint(ui, "This kid is not in the scene of this shot.");
            return;
        };
        ui.label(Type::Strong.text(format!("{} in {}", k.name, shot.name)));
        ui.add_space(space::XS);
        let shot_id = shot.id;
        let role = shot.role_mut(kid);
        let mut here = !role.hidden;
        if toggle_row(ui, "In this shot", &mut here) {
            role.hidden = !here;
        }
        section_label(ui, "Path");
        if role.path.is_empty() {
            hint(ui, "Stands where the scene has it.");
        }
        let mut sel = None;
        for (n, m) in role.path.iter().enumerate() {
            if text_row(ui, false, Some(Icon::Marker), &format!("Mark {}", n + 1), &format!("{:.1} s", m.t)).clicked() {
                sel = Some(Sel::Mark { shot: shot_id, kid, i: n });
            }
        }
        ui.horizontal(|ui| {
            if icon_text_toggle(ui, self.walking, Icon::Walk, "Walk a path").on_hover_text("Click the ground where the kid should go").clicked() {
                self.walking = !self.walking;
            }
            if !role.path.is_empty() && ui.button("Clear").clicked() {
                role.path.clear();
            }
        });
        let mut pace = super::edit::pace_of(Some(role), self.pace);
        if pace_rows(ui, &mut pace) {
            self.pace = pace;
            super::edit::walk_at(&mut project.film.shots[i], kid, pace);
        }
        let role = project.film.shots[i].role_mut(kid);
        if role.path.len() > 1
            && let (Some(a), Some(b)) = (role.path.first(), role.path.last())
        {
            property(ui, "Takes", format!("{:.1} s, {}", b.t - a.t, gait_word(pace)));
            toggle_row(ui, "Walk and run by speed", &mut role.walk);
        } else {
            hint(ui, "Its time follows from the pace: a faster walk arrives sooner.");
        }
        section_label(ui, "Emotes");
        for a in &role.acts {
            if text_row(ui, false, Some(Icon::Play), &a.label, &format!("{:.1} s", a.start)).clicked() {
                sel = Some(Sel::Act { shot: shot_id, kid, id: a.id });
            }
        }
        hint(ui, "Pick one under Emotes to start it at the playhead.");
        if let Some(s) = sel {
            self.sel = s;
        }
        ui.add_space(space::S);
        if icon_text_button(ui, Icon::Kid, "Dress in Avatar").clicked() {
            cx.act(Action::SelectKid(kid));
            cx.go(crate::core::Section::Avatar);
        }
    }

    fn act_details(&mut self, ui: &mut egui::Ui, cx: &mut Cx, shot: u64, kid: u64, id: u64) {
        let Cx { session, lib, .. } = &mut *cx;
        let Some(s) = session.project.film.shot_mut(shot) else { return };
        let secs = s.secs;
        let Some(a) = s.role_mut(kid).acts.iter_mut().find(|a| a.id == id) else { return };
        let round = clips::emote_secs(&a.clips, true, a.speed, lib);
        ui.label(Type::Strong.text(&a.label));
        ui.add_space(space::XS);
        secs_row(ui, "Starts", &mut a.start, 0.0, (secs - 0.1).max(0.0));
        secs_row(ui, "Length", &mut a.secs, film::edit::MIN_CLIP, 600.0);
        slider_row(ui, "Speed", &mut a.speed, 0.1..=3.0, 1.0, ValueFormat::PERCENT);
        toggle_row(ui, "Repeat", &mut a.looping);
        if !a.looping {
            hint(ui, "Holds its last pose when it is over.");
        }
        if round > 0.2 {
            property(ui, "One round", format!("{round:.2} s"));
            ui.horizontal(|ui| {
                if ui.button("Play once").clicked() {
                    (a.secs, a.looping, a.trim) = (round, false, 0.0);
                }
                if ui.button("To the end").on_hover_text("Goes on until the shot ends").clicked() {
                    (a.secs, a.looping) = ((secs - a.start).max(0.1), true);
                }
            });
        }
        ui.add_space(space::S);
        if icon_text_button(ui, Icon::Trash, "Delete").clicked() {
            self.delete(cx);
        }
    }

    fn mark_details(&mut self, ui: &mut egui::Ui, cx: &mut Cx, shot: u64, kid: u64, i: usize) {
        let Some(s) = cx.session.project.film.shot_mut(shot) else { return };
        let secs = s.secs;
        let role = s.role_mut(kid);
        let before = if i > 0 { role.path[i - 1].t + 0.1 } else { 0.0 };
        let after = role.path.get(i + 1).map_or(secs, |m| m.t - 0.1);
        ui.label(Type::Strong.text(format!("Mark {}", i + 1)));
        ui.add_space(space::XS);
        secs_row(ui, "Is here at", &mut role.path[i].t, before, after.max(before));
        if let Some(p) = role.pace_to(i) {
            let mut v = p;
            if pace_rows(ui, &mut v) {
                // The marks after this one keep their paces and come sooner or later with it.
                let end = role.set_pace_to(i, v);
                s.secs = s.secs.max(end + 0.5);
            }
            property(ui, "Getting here", gait_word(v));
        }
        let m = &mut s.role_mut(kid).path[i];
        let mut turned = m.yaw_deg.is_some();
        property_with(ui, "Faces", |ui| {
            if segmented(ui, &mut turned, &[(false, "The way it goes"), (true, "Own")]) {
                m.yaw_deg = turned.then_some(0.0);
            }
        });
        if let Some(y) = &mut m.yaw_deg {
            slider_row(ui, "Turn", y, -180.0..=180.0, 0.0, ValueFormat::DEGREES);
        }
        ui.add_space(space::S);
        hint(ui, "Drag the numbered mark in the picture to move it.");
        if icon_text_button(ui, Icon::Trash, "Delete mark").clicked() {
            self.delete(cx);
        }
    }

    fn sound_details(&mut self, ui: &mut egui::Ui, cx: &mut Cx, id: u64) {
        let Some(clip) = cx.session.project.film.sound(id).cloned() else { return };
        if let Some(why) = self.sound.problem(&clip) {
            status_box(ui, StatusKind::Error, why);
            if ui.button("Try again").clicked() {
                self.sound.retry();
            }
            ui.add_space(space::S);
        }
        let whole = self.sound.sound(&clip).map(|s| s.peaks.secs() as f32);
        let film = &mut cx.session.project.film;
        let tracks: Vec<String> = film.sounds.iter().map(|t| t.name.clone()).collect();
        let on = film.sounds.iter().position(|t| t.clips.iter().any(|c| c.id == id)).unwrap_or(0);
        let Some(c) = film.sound_mut(id) else { return };
        name_field(ui, &mut c.label);
        secs_row(ui, "Starts", &mut c.start, 0.0, 3600.0);
        let most = if c.looping { 3600.0 } else { whole.map_or(3600.0, |w| (w - c.trim).max(0.1)) };
        secs_row(ui, "Length", &mut c.secs, film::edit::MIN_CLIP, most);
        secs_row(ui, "Skips", &mut c.trim, 0.0, whole.map_or(3600.0, |w| (w - 0.1).max(0.0)));
        slider_row(ui, "Volume", &mut c.volume, 0.0..=2.0, 1.0, ValueFormat::PERCENT);
        let half = c.secs;
        slider_row(ui, "Fade in", &mut c.fade_in, 0.0..=half.min(10.0), 0.0, SECS);
        slider_row(ui, "Fade out", &mut c.fade_out, 0.0..=half.min(10.0), 0.0, SECS);
        toggle_row(ui, "Repeat", &mut c.looping);
        let mut to = on;
        if tracks.len() > 1 {
            property_with(ui, "Track", |ui| {
                egui::ComboBox::from_id_salt("sound-track").width(ui.available_width()).selected_text(&tracks[on]).show_ui(ui, |ui| {
                    for (n, t) in tracks.iter().enumerate() {
                        ui.selectable_value(&mut to, n, t);
                    }
                });
            });
        }
        if to != on
            && let Some(at) = film.sounds[on].clips.iter().position(|c| c.id == id)
        {
            let c = film.sounds[on].clips.remove(at);
            film.sounds[to].clips.push(c);
        }
        if let Some(w) = whole {
            hint(ui, format!("The whole sound lasts {w:.1} s."));
        }
        if clip.effects.is_some() {
            hint(ui, "Plays with the effects chosen in Audio.");
        }
        ui.add_space(space::S);
        ui.horizontal(|ui| {
            if let SoundSource::Game { bank, name } = &clip.source
                && icon_text_button(ui, Icon::Sound, "Open in Audio").clicked()
            {
                cx.act(Action::ShowSound { bank: bank.clone(), name: name.clone() });
            }
            if icon_text_button(ui, Icon::Trash, "Delete").clicked() {
                self.delete(cx);
            }
        });
    }

    fn title_details(&mut self, ui: &mut egui::Ui, cx: &mut Cx, id: u64) {
        let Some(t) = cx.session.project.film.title_mut(id) else { return };
        property_with(ui, "Text", |ui| ui.add(egui::TextEdit::multiline(&mut t.text).desired_rows(1).desired_width(f32::INFINITY)));
        property_with(ui, "Below it", |ui| ui.add(egui::TextEdit::singleline(&mut t.under).desired_width(f32::INFINITY)));
        property_with(ui, "Place", |ui| {
            let before = t.place;
            egui::ComboBox::from_id_salt("title-place").width(ui.available_width()).selected_text(t.place.label()).show_ui(ui, |ui| {
                for p in TitlePlace::ALL {
                    ui.selectable_value(&mut t.place, p, p.label());
                }
            });
            if t.place != before {
                // The size that suits the place, unless it was set by hand.
                let usual = |p| if matches!(p, TitlePlace::Centre | TitlePlace::Top) { 0.085 } else if p == TitlePlace::LowerThird { 0.055 } else { 0.04 };
                if (t.size - usual(before)).abs() < 1e-3 {
                    t.size = usual(t.place);
                }
            }
        });
        property_with(ui, "Style", |ui| {
            egui::ComboBox::from_id_salt("title-style").width(ui.available_width()).selected_text(t.style.label()).show_ui(ui, |ui| {
                for st in TitleStyle::ALL {
                    ui.selectable_value(&mut t.style, st, st.label()).on_hover_text(st.hint());
                }
            });
        });
        slider_row(ui, "Size", &mut t.size, 0.02..=0.3, 0.085, ValueFormat::PERCENT);
        property_with(ui, "Colour", |ui| ui.color_edit_button_rgb(&mut t.color));
        secs_row(ui, "Starts", &mut t.start, 0.0, 3600.0);
        secs_row(ui, "Length", &mut t.secs, 0.2, 600.0);
        slider_row(ui, "Fades", &mut t.fade, 0.0..=3.0, 0.5, SECS);
        ui.add_space(space::S);
        if icon_text_button(ui, Icon::Trash, "Delete").clicked() {
            self.delete(cx);
        }
    }

    /// The Film panel.
    pub(super) fn about_film(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        scroll_body(ui, "film-film", |ui| {
            let film = &mut cx.session.project.film;
            section_label(ui, "Picture");
            for a in Aspect::ALL {
                if text_row(ui, film.aspect == a, None, a.label(), a.hint()).clicked() {
                    film.aspect = a;
                }
            }
            ui.add_space(space::XS);
            property_with(ui, "Frame rate", |ui| segmented(ui, &mut film.fps, &[(24, "24"), (25, "25"), (30, "30"), (50, "50"), (60, "60")]));
            section_label(ui, "Beginning and end");
            let most = (film.secs() * 0.5).clamp(0.5, 5.0);
            slider_row(ui, "From black", &mut film.open, 0.0..=most, 0.0, SECS);
            slider_row(ui, "To black", &mut film.close, 0.0..=most, 0.0, SECS);
            section_label(ui, "Sound tracks");
            if film.sounds.is_empty() {
                hint(ui, "Add a sound file, or send a sound here from Audio.");
            }
            let mut gone = None;
            let several = film.sounds.len() > 1;
            for (n, t) in film.sounds.iter_mut().enumerate() {
                ui.push_id(n, |ui| {
                    ui.horizontal(|ui| {
                        if icon_toggle(ui, false, if t.mute { Icon::Mute } else { Icon::Speaker }, if t.mute { "Let it be heard" } else { "Silence this track" }).clicked() {
                            t.mute = !t.mute;
                        }
                        let w = ui.available_width() - ui::icon::icon_side(ui.ctx()) - space::XS;
                        ui.add(egui::TextEdit::singleline(&mut t.name).desired_width(w));
                        if icon_button(ui, Icon::Trash, "Delete the track and its sounds").clicked() {
                            gone = Some(n);
                        }
                    });
                    slider_row(ui, "Volume", &mut t.volume, 0.0..=2.0, 1.0, ValueFormat::PERCENT);
                    if several {
                        // Music under a voice: the track turns itself down while others sound.
                        slider_row(ui, "Gives way", &mut t.duck, 0.0..=1.0, 0.0, ValueFormat::PERCENT);
                    }
                });
            }
            if let Some(n) = gone {
                film.sounds.remove(n);
            }
            ui.add_space(space::XS);
            self.add_sound_button(ui, cx, false);
            ui.add_space(space::M);
            let film = &cx.session.project.film;
            if film.sounds.iter().any(|t| t.ducks()) {
                hint(ui, "A track that gives way is turned down while the tracks that do not give way have a sound going.");
            }
            let s = film.secs();
            hint(ui, format!("{} {}, {}:{:04.1}", film.shots.len(), if film.shots.len() == 1 { "shot" } else { "shots" }, (s / 60.0) as u32, s % 60.0));
        });
    }

    pub(super) fn add_sound_button(&mut self, ui: &mut egui::Ui, cx: &mut Cx, short: bool) {
        let b = if short { icon_button(ui, Icon::Sound, "Add sound") } else { icon_text_button(ui, Icon::Sound, "Add sound") };
        egui::Popup::menu(&b).show(|ui| {
            if ui.button("From a file\u{2026}").clicked() {
                self.picking_sound = Some(Pick::open(cx.ctx, &cx.prefs.exports(), "Add a sound", Some(("Sound files", &["wav", "ogg", "mp3"]))));
            }
            if ui.button("From the game, in Audio").clicked() {
                cx.go(crate::core::Section::Audio);
            }
        });
    }
}

/// How a shot takes over from the one before it.
pub(super) fn join_rows(ui: &mut egui::Ui, join: &mut Join) {
    let secs = if join.secs() > 0.0 { join.secs() } else { 1.0 };
    for j in [Join::Cut, Join::Crossfade(secs), Join::FadeBlack(secs), Join::FadeWhite(secs)] {
        if ui.radio(std::mem::discriminant(join) == std::mem::discriminant(&j), j.label()).clicked() {
            *join = j;
        }
    }
    if *join != Join::Cut {
        let mut s = join.secs();
        if slider_row(ui, "Takes", &mut s, 0.1..=4.0, 1.0, SECS) {
            *join = join.with_secs(s);
        }
    }
}

/// The gait a kid going `pace` units a second is shown in, as the film plays it.
fn gait_word(pace: f32) -> &'static str {
    use crate::stage::play::Gait;
    match Gait::for_speed(pace) {
        _ if pace <= crate::stage::film::STANDS => "standing",
        Gait::Jog => "jogging",
        Gait::Run => "running",
        _ => "walking",
    }
}

/// How fast a kid goes along its path: a gait at once, or any pace in units a second. True when
/// it changed.
fn pace_rows(ui: &mut egui::Ui, pace: &mut f32) -> bool {
    let before = *pace;
    let mut at = super::PACES.iter().position(|p| (p.1 - *pace).abs() < 0.05).unwrap_or(usize::MAX);
    let ways: Vec<(usize, &str)> = super::PACES.iter().enumerate().map(|(i, p)| (i, p.0)).collect();
    property_with(ui, "Pace", |ui| {
        if segmented(ui, &mut at, &ways) {
            *pace = super::PACES[at].1;
        }
    });
    slider_row(ui, "Speed", pace, film::edit::PACES, super::WALK_PACE, PACE);
    *pace != before
}
