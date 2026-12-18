//! Film: shots on a timeline, filmed by a keyed camera on the shared stage.
//!
//! The picture in the middle is the film at the playhead. The shot under the playhead is the one
//! the panels change; its scene is the open one, so dressing a kid in Avatar changes the film.

mod cameras;
mod details;
pub mod example;
mod export;
mod lanes;
mod look;
#[cfg(test)]
mod tests;
mod thumbs;
mod timeline;
pub mod titles;
mod view;

pub use export::FilmOutput;

use super::studio::emotes::Emotes;
use super::studio::spots::GameCameras;
use super::studio::style::Styles;
use super::{Pane, load_dock, store_dock};
use crate::core::audio::FilmSound;
use crate::core::pick::Pick;
use crate::core::prefs::Keys;
use crate::core::{Action, Cx, Prefs};
use crate::stage::{Stage, clips, film as staged};
use egui::UiBuilder;
use serde::{Deserialize, Serialize};
use film::camera::Pose;
use film::edit::Copied;
use film::{Act, CameraTrack, ClipRef, Shot, ShotLook, Title};
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack, panels_menu};
use ui::icon::{Icon, icon_text_button, primary_button};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum P {
    Timeline,
    Details,
    Look,
    Film,
    Cameras,
    Emotes,
}

impl Panel for P {
    const ALL: &'static [Self] = &[P::Timeline, P::Details, P::Look, P::Film, P::Cameras, P::Emotes];

    fn title(self) -> &'static str {
        match self {
            P::Timeline => "Timeline",
            P::Details => "Details",
            P::Look => "Look",
            P::Film => "Film",
            P::Cameras => "Cameras",
            P::Emotes => "Emotes",
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            P::Timeline => "Shots, camera keys, emotes, titles and sounds over time",
            P::Details => "What is selected on the timeline",
            P::Look => "Style, light, wind and colour of this shot",
            P::Film => "Shape, frame rate, fades and sound tracks",
            P::Cameras => "Ready-made moves, saved views and the game's own cameras",
            P::Emotes => "Emotes for the selected kid, placed at the playhead",
        }
    }
}

fn layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(292.0, [Stack::new([P::Cameras, P::Emotes])]),
        right: Side::new(312.0, [Stack::new([P::Details, P::Look, P::Film])]),
        bottom: Side::new(292.0, [Stack::new([P::Timeline])]),
        floats: Vec::new(),
    }
}

/// What is selected on the timeline. Ids, so it survives undo and reordering.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Sel {
    /// The shot under the playhead.
    #[default]
    Shot,
    /// A camera key of a shot, by index.
    Key(u64, usize),
    /// A kid's part in the shot under the playhead.
    Kid(u64),
    Act { shot: u64, kid: u64, id: u64 },
    /// A point of a kid's path, by index.
    Mark { shot: u64, kid: u64, i: usize },
    Sound(u64),
    Title(u64),
}

/// A new shot's length in seconds.
const SHOT: f32 = 4.0;
/// How fast marks are laid apart for a kid that walks, and with Shift for one that runs, in
/// studio units a second. The kid's walk and run clips cover this much ground at their own
/// pace, so the feet do not slide and the film does not look slowed down.
pub(crate) const WALK_PACE: f32 = crate::stage::play::WALK_CLIP_SPEED;
pub(crate) const RUN_PACE: f32 = crate::stage::play::RUN_CLIP_SPEED;

pub struct Film {
    dock: Dock<P>,
    /// The playhead, in film seconds.
    at: f32,
    playing: bool,
    round: bool,
    sel: Sel,
    /// A camera moved by hand but not yet kept, for this shot.
    loose: Option<(u64, Pose)>,
    /// Clicks on the ground give the selected kid places to walk to.
    walking: bool,
    thirds: bool,
    /// The film time drawn last, to tell running on from jumping.
    drawn: Option<f32>,
    line: timeline::Timeline,
    view: view::View,
    emotes: Emotes,
    styles: Styles,
    spots: GameCameras,
    sound: FilmSound,
    emote_sounds: crate::core::emote_sound::FilmEmotes,
    export: export::Export,
    picking_sound: Option<Pick>,
    thumbs: HashMap<u64, thumbs::Thumb>,
    /// Brings the Details panel to the front after this frame.
    reveal: bool,
    /// What Copy took, for Paste.
    copied: Option<Copied>,
}

impl Film {
    /// Puts the playhead somewhere, for tests of other sections.
    #[cfg(test)]
    pub fn show_at(&mut self, t: f32) {
        (self.at, self.loose, self.drawn) = (t, None, None);
    }

    pub fn new(prefs: &Prefs) -> Self {
        Self {
            dock: load_dock(prefs, "film", layout()),
            at: 0.0,
            playing: false,
            round: false,
            sel: Sel::default(),
            loose: None,
            walking: false,
            thirds: false,
            drawn: None,
            line: Default::default(),
            view: Default::default(),
            emotes: Default::default(),
            styles: Default::default(),
            spots: Default::default(),
            sound: Default::default(),
            emote_sounds: Default::default(),
            export: Default::default(),
            picking_sound: None,
            thumbs: HashMap::new(),
            reveal: false,
            copied: None,
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// The export window is open, or the film is being written.
    pub fn is_exporting(&self) -> bool {
        self.export.open || self.export.is_running()
    }

    /// Goes to the start, as for a film that has just been opened.
    pub fn rewind(&mut self) {
        (self.at, self.playing, self.sel, self.loose, self.drawn) = (0.0, false, Sel::Shot, None, None);
    }

    /// The shot under the playhead: its index and the time inside it.
    fn now(&self, film: &film::Film) -> Option<(usize, f32)> {
        film.at(self.at).map(|m| m.over.map_or((m.main.shot, m.main.t), |(o, mix)| if mix > 0.5 { (o.shot, o.t) } else { (m.main.shot, m.main.t) }))
    }

    /// Moves the playhead.
    fn seek(&mut self, t: f32, cx: &mut Cx) {
        let film = &cx.session.project.film;
        // Frames, so that the picture shown is one that will be exported.
        let fps = film.fps.max(1) as f32;
        self.at = ((t * fps).round() / fps).clamp(0.0, film.secs());
        self.loose = None;
        self.drawn = None;
        if self.playing {
            cx.audio.player.mix.play(f64::from(self.at), f64::from(film.secs()));
        }
        cx.ctx.request_repaint();
    }

    fn play(&mut self, cx: &mut Cx) {
        let secs = cx.session.project.film.secs();
        if secs <= 0.0 {
            return;
        }
        if self.at >= secs - 0.05 {
            self.at = 0.0;
        }
        self.playing = true;
        self.loose = None;
        self.drawn = None;
        cx.audio.player.mix.play(f64::from(self.at), f64::from(secs));
        cx.ctx.request_repaint();
    }

    fn pause(&mut self, cx: &mut Cx) {
        if std::mem::take(&mut self.playing) {
            cx.audio.player.mix.pause();
            let at = self.at;
            self.seek(at, cx);
        }
    }

    fn toggle(&mut self, cx: &mut Cx) {
        if self.playing { self.pause(cx) } else { self.play(cx) }
    }

    /// Follows the sound: what is heard says which picture to show.
    fn run(&mut self, cx: &mut Cx) {
        let secs = cx.session.project.film.secs();
        if !self.playing {
            self.at = self.at.min(secs);
            return;
        }
        if cx.audio.player.mix.is_playing() {
            self.at = (cx.audio.player.mix.position() as f32).clamp(0.0, secs);
        } else if self.round {
            self.at = 0.0;
            self.play(cx);
        } else {
            (self.playing, self.at) = (false, secs);
        }
        cx.ctx.request_repaint();
    }

    /// Adds a shot of `scene` seen from `pose` after the one under the playhead, and goes there.
    fn add_shot(&mut self, cx: &mut Cx, scene: u64, pose: Pose, at_end: bool) {
        let after = if at_end { None } else { self.now(&cx.session.project.film).map(|n| n.0) };
        let film = &mut cx.session.project.film;
        let shot = Shot {
            id: film.new_id(),
            name: film.free_name(),
            scene,
            secs: SHOT,
            join: Default::default(),
            camera: CameraTrack::still(pose),
            roles: Vec::new(),
            look: ShotLook::default(),
        };
        let i = film.insert_shot(after, shot);
        let at = film.starts()[i];
        self.sel = Sel::Shot;
        self.seek(at, cx);
    }

    /// The camera of the shot under the playhead as it stands, with its scene.
    fn pose_now(&self, cx: &Cx) -> Option<(u64, Pose)> {
        let project = &cx.session.project;
        let (i, t) = self.now(&project.film)?;
        let shot = &project.film.shots[i];
        let scene = project.scene_by_id(shot.scene).unwrap_or(project.scene());
        let pose = match self.loose {
            Some((id, p)) if id == shot.id => p,
            _ => staged::aim(shot, scene, t),
        };
        Some((scene.id, pose))
    }

    /// Keeps `pose` as a key at the playhead.
    fn key(&mut self, cx: &mut Cx) {
        let Some((scene, mut pose)) = self.pose_now(cx) else { return };
        let Some((i, t)) = self.now(&cx.session.project.film) else { return };
        let project = &mut cx.session.project;
        if let Some(s) = project.scenes.iter().find(|s| s.id == scene) {
            let by = staged::following(&project.film.shots[i], s, t);
            pose.eye = (glam::Vec3::from(pose.eye) - by).to_array();
            pose.target = (glam::Vec3::from(pose.target) - by).to_array();
        }
        let shot = &mut project.film.shots[i];
        let k = shot.camera.set_key(t, pose);
        self.sel = Sel::Key(shot.id, k);
        self.loose = None;
        cx.ctx.request_repaint();
    }

    /// Puts the camera at `pose` for the shot: the whole of it when it stands still.
    fn aim_shot(&mut self, cx: &mut Cx, pose: Pose) {
        let Some((i, t)) = self.now(&cx.session.project.film) else { return };
        let fps = cx.session.project.film.fps.max(1) as f32;
        let shot = &mut cx.session.project.film.shots[i];
        self.loose = Some((shot.id, pose));
        let on_key = shot.camera.keys.iter().any(|k| (k.t - t).abs() < 0.6 / fps);
        if on_key || shot.camera.keys.is_empty() {
            self.key(cx);
        }
    }

    fn cut(&mut self, cx: &mut Cx) {
        let at = self.at;
        let film = &mut cx.session.project.film;
        let done = match self.sel {
            Sel::Sound(id) => film.cut_sound(id, at).map(Sel::Sound),
            _ => film.cut_at(at).map(|_| Sel::Shot),
        };
        match done {
            Some(s) => {
                self.sel = s;
                self.seek(at, cx);
            }
            None => cx.notes.info("Put the playhead inside a shot or sound, away from its edges and from a dissolve, to cut it"),
        }
    }

    fn delete(&mut self, cx: &mut Cx) {
        let now = self.now(&cx.session.project.film);
        let film = &mut cx.session.project.film;
        match self.sel {
            Sel::Shot => {
                if let Some((i, _)) = now {
                    film.remove_shot(i);
                }
            }
            Sel::Key(shot, i) => {
                if let Some(s) = film.shot_mut(shot)
                    && s.camera.keys.len() > 1
                    && i < s.camera.keys.len()
                {
                    s.camera.keys.remove(i);
                } else {
                    cx.notes.info("A shot keeps at least one camera key");
                    return;
                }
            }
            Sel::Act { shot, kid, id } => {
                if let Some(s) = film.shot_mut(shot) {
                    s.role_mut(kid).acts.retain(|a| a.id != id);
                }
            }
            Sel::Mark { shot, kid, i } => {
                if let Some(s) = film.shot_mut(shot) {
                    let path = &mut s.role_mut(kid).path;
                    if i < path.len() {
                        path.remove(i);
                    }
                }
            }
            Sel::Sound(id) => film.sounds.iter_mut().for_each(|t| t.clips.retain(|c| c.id != id)),
            Sel::Title(id) => film.titles.retain(|t| t.id != id),
            Sel::Kid(_) => return,
        }
        self.sel = Sel::Shot;
        self.loose = None;
    }

    fn duplicate(&mut self, cx: &mut Cx) {
        let now = self.now(&cx.session.project.film);
        let film = &mut cx.session.project.film;
        match self.sel {
            Sel::Sound(id) => {
                if let Some(c) = film.sound(id).cloned() {
                    let new = film.new_id();
                    film.place_sound(film::SoundClip { id: new, start: c.start + c.secs, ..c });
                    self.sel = Sel::Sound(new);
                }
            }
            Sel::Title(id) => {
                if let Some(t) = film.title(id).cloned() {
                    let new = film.new_id();
                    film.titles.push(Title { id: new, start: t.start + t.secs, ..t });
                    self.sel = Sel::Title(new);
                }
            }
            Sel::Act { shot, kid, id } => {
                let new = film.new_id();
                if let Some(s) = film.shot_mut(shot)
                    && let Some(a) = s.role(kid).and_then(|r| r.acts.iter().find(|a| a.id == id)).cloned()
                {
                    s.role_mut(kid).acts.push(Act { id: new, start: a.start + a.secs, ..a });
                    self.sel = Sel::Act { shot, kid, id: new };
                }
            }
            _ => {
                if let Some(i) = now.and_then(|(i, _)| film.duplicate_shot(i)) {
                    let at = film.starts()[i];
                    self.sel = Sel::Shot;
                    self.seek(at, cx);
                }
            }
        }
    }

    /// What the selection would copy.
    fn copyable(&self, cx: &Cx) -> Option<Copied> {
        let film = &cx.session.project.film;
        let (i, _) = self.now(film)?;
        match self.sel {
            Sel::Shot => film.shots.get(i).cloned().map(Copied::Shot),
            Sel::Key(shot, _) => film.shot(shot).map(|s| Copied::Camera(s.camera.clone())),
            Sel::Kid(kid) | Sel::Mark { kid, .. } => {
                let shot = match self.sel {
                    Sel::Mark { shot, .. } => film.shot(shot)?,
                    _ => film.shots.get(i)?,
                };
                shot.role(kid).filter(|r| !r.acts.is_empty() || !r.path.is_empty()).cloned().map(Copied::Role)
            }
            Sel::Act { shot, kid, id } => film.shot(shot)?.role(kid)?.acts.iter().find(|a| a.id == id).cloned().map(Copied::Act),
            Sel::Sound(id) => film.sound(id).cloned().map(Copied::Sound),
            Sel::Title(id) => film.title(id).cloned().map(Copied::Title),
        }
    }

    /// Keeps a copy of the selection; with `cut`, takes it out of the film as well.
    fn copy(&mut self, cx: &mut Cx, cut: bool) {
        let Some(c) = self.copyable(cx) else {
            cx.notes.info("Select a shot, camera key, emote, kid, sound or title to copy it");
            return;
        };
        let what = c.name();
        self.copied = Some(c);
        if cut {
            self.delete(cx);
            cx.notes.info(format!("Cut the {what}. Paste puts it back at the playhead"));
        } else {
            cx.notes.info(format!("Copied the {what}. Paste puts it at the playhead"));
        }
    }

    /// Puts what was copied at the playhead: shots go after the one under it, sounds and titles
    /// start there, and a kid's emotes, path or camera go into the shot under it.
    fn paste(&mut self, cx: &mut Cx) {
        let Some(c) = self.copied.clone() else {
            cx.notes.info("Nothing is copied yet");
            return;
        };
        let at = self.at;
        let project = &mut cx.session.project;
        let now = self.now(&project.film);
        // The kid it goes to: the one selected, else the one it came from, else the active one.
        let kid = match self.sel {
            Sel::Kid(k) | Sel::Act { kid: k, .. } | Sel::Mark { kid: k, .. } => Some(k),
            _ => None,
        };
        let kid = kid.or(match &c {
            Copied::Role(r) => Some(r.kid).filter(|k| project.find_kid(*k).is_some()),
            _ => None,
        });
        let kid = kid.or_else(|| project.kid().map(|k| k.id));
        let film = &mut project.film;
        match c {
            Copied::Shot(shot) => {
                let i = film.paste_shot(&shot, now.map(|n| n.0));
                let start = film.starts()[i];
                self.sel = Sel::Shot;
                self.seek(start, cx);
                return;
            }
            Copied::Sound(clip) => self.sel = Sel::Sound(film.paste_sound(&clip, at)),
            Copied::Title(title) => {
                self.sel = Sel::Title(film.paste_title(&title, at));
                self.reveal = true;
            }
            Copied::Act(act) => {
                let (Some((i, t)), Some(kid)) = (now, kid) else { return cx.notes.info("Put the playhead in a shot, with a kid to give the emote to") };
                if let Some(id) = film.paste_act(i, kid, &act, t) {
                    self.sel = Sel::Act { shot: film.shots[i].id, kid, id };
                }
            }
            Copied::Role(role) => {
                let (Some((i, _)), Some(kid)) = (now, kid) else { return cx.notes.info("Put the playhead in a shot, with a kid to give it to") };
                film.paste_role(i, kid, &role);
                self.sel = Sel::Kid(kid);
            }
            Copied::Camera(camera) => {
                let Some((i, _)) = now else { return cx.notes.info("Put the playhead in a shot to give it the camera") };
                film.shots[i].paste_camera(&camera);
                self.sel = Sel::Shot;
            }
        }
        self.loose = None;
        cx.ctx.request_repaint();
    }

    /// Gives `kid` an emote `t` seconds into shot `i`, as long as it naturally takes.
    fn add_act(&mut self, cx: &mut Cx, i: usize, kid: u64, t: f32, label: &str, clip: Vec<ClipRef>, effects: bool) {
        let round = clips::emote_secs(&clip, true, 1.0, cx.lib);
        let film = &mut cx.session.project.film;
        let id = film.new_id();
        let shot = &mut film.shots[i];
        let start = t.clamp(0.0, (shot.secs - 0.5).max(0.0));
        // A held pose has no length of its own.
        let secs = if round > 0.2 { round.max(0.8) } else { 2.0 };
        let acts = &mut shot.role_mut(kid).acts;
        // One thing at a time: what was there ends where this begins.
        for a in acts.iter_mut().filter(|a| a.start < start && a.start + a.secs > start) {
            a.secs = (start - a.start).max(film::edit::MIN_CLIP);
        }
        acts.push(Act { id, start, secs, label: label.into(), clips: clip, speed: 1.0, looping: true, trim: 0.0, effects });
        acts.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.sel = Sel::Act { shot: shot.id, kid, id };
    }

    fn add_title(&mut self, cx: &mut Cx) {
        let film = &mut cx.session.project.film;
        let mut t = Title::new(film.new_id(), self.at);
        t.secs = t.secs.min((film.secs() - self.at).max(1.0));
        self.sel = Sel::Title(t.id);
        film.titles.push(t);
        self.reveal = true;
    }

    fn follow_files(&mut self, cx: &mut Cx) {
        if let Some(path) = crate::core::pick::chosen(&mut self.picking_sound) {
            self.add_sound_file(cx, path);
        }
        let dropped: Vec<_> = cx.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| is_sound(p)).collect());
        for p in dropped {
            self.add_sound_file(cx, p);
        }
    }

    fn add_sound_file(&mut self, cx: &mut Cx, path: std::path::PathBuf) {
        let label = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        // Its length is known once it is decoded.
        let film = &mut cx.session.project.film;
        let id = film.new_id();
        let secs = (film.secs() - self.at).max(1.0);
        let pick = crate::core::SoundPick { source: film::SoundSource::File(path), label, trim: 0.0, secs, looping: false, effects: None };
        film.place_sound(pick.clip(id, self.at));
        self.line.unmeasured.push(id);
        self.sel = Sel::Sound(id);
    }

    fn keys(&mut self, cx: &mut Cx) {
        let k = cx.prefs.keys.clone();
        let ctx = cx.ctx;
        let step = 1.0 / cx.session.project.film.fps.max(1) as f32;
        let key = |k: egui::Key| !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.modifiers.is_none() && i.key_pressed(k));
        if Keys::hit(ctx, &k.play) {
            self.toggle(cx);
        }
        if cx.session.project.film.is_empty() {
            return;
        }
        for (pressed, to) in [
            (key(egui::Key::ArrowLeft), self.at - step),
            (key(egui::Key::ArrowRight), self.at + step),
            (key(egui::Key::Home), 0.0),
            (key(egui::Key::End), f32::MAX),
        ] {
            if pressed {
                self.pause(cx);
                self.seek(to, cx);
            }
        }
        if Keys::hit(ctx, &k.key_frame) {
            self.pause(cx);
            self.key(cx);
        }
        if Keys::hit(ctx, &k.cut) {
            self.cut(cx);
        }
        if Keys::hit(ctx, "Delete") || Keys::hit(ctx, "Backspace") {
            self.delete(cx);
        }
        if key(egui::Key::Escape) {
            (self.walking, self.loose) = (false, None);
        }
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D)) {
            self.duplicate(cx);
        }
        // egui turns Ctrl+C, Ctrl+X and Ctrl+V into events of their own.
        if !ctx.egui_wants_keyboard_input() {
            let [copy, cut, paste] = ctx.input_mut(|i| {
                let any = |i: &egui::InputState, f: fn(&egui::Event) -> bool| i.events.iter().any(f);
                [
                    any(i, |e| matches!(e, egui::Event::Copy)) | i.consume_key(egui::Modifiers::COMMAND, egui::Key::C),
                    any(i, |e| matches!(e, egui::Event::Cut)) | i.consume_key(egui::Modifiers::COMMAND, egui::Key::X),
                    any(i, |e| matches!(e, egui::Event::Paste(_))) | i.consume_key(egui::Modifiers::COMMAND, egui::Key::V),
                ]
            });
            if copy {
                self.copy(cx, false);
            } else if cut {
                self.copy(cx, true);
            } else if paste {
                self.paste(cx);
            }
        }
    }

    /// Drops a selection whose thing is gone, as after undo.
    fn check(&mut self, cx: &Cx) {
        let f = &cx.session.project.film;
        let there = match self.sel {
            Sel::Shot => true,
            Sel::Key(s, i) => f.shot(s).is_some_and(|s| i < s.camera.keys.len()),
            Sel::Kid(k) => cx.session.project.find_kid(k).is_some(),
            Sel::Act { shot, kid, id } => f.shot(shot).and_then(|s| s.role(kid)).is_some_and(|r| r.acts.iter().any(|a| a.id == id)),
            Sel::Mark { shot, kid, i } => f.shot(shot).and_then(|s| s.role(kid)).is_some_and(|r| i < r.path.len()),
            Sel::Sound(id) => f.sound(id).is_some(),
            Sel::Title(id) => f.title(id).is_some(),
        };
        if !there {
            self.sel = Sel::Shot;
        }
        if let Some((id, _)) = self.loose
            && f.shot(id).is_none()
        {
            self.loose = None;
        }
    }

    /// Opens the scene of the shot under the playhead, for the panels here and in Avatar.
    fn open_scene(&mut self, cx: &mut Cx) {
        let project = &mut cx.session.project;
        if let Some((i, _)) = self.now(&project.film) {
            let id = project.film.shots[i].scene;
            if project.scene_by_id(id).is_some() {
                project.open = id;
            }
        }
    }

    fn panel(&mut self, ui: &mut egui::Ui, p: P, cx: &mut Cx, stage: &mut Stage) {
        match p {
            P::Timeline => self.timeline(ui, cx, stage),
            P::Details => self.details(ui, cx),
            P::Look => self.look(ui, cx, stage),
            P::Film => self.about_film(ui, cx),
            P::Cameras => self.cameras(ui, cx, stage),
            P::Emotes => super::studio::tiles::margin(ui, |ui| self.choose_emote(ui, cx)),
        }
    }

    fn choose_emote(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let project = &cx.session.project;
        let Some(((i, t), kid)) = self.now(&project.film).zip(project.kid().map(|k| k.id)) else {
            ui::widgets::empty_state(ui, Icon::Film, "No shot yet", "Add a shot first; then emotes go to the kid at the playhead.", None);
            return;
        };
        let (playing, effects) = project.film.shots[i].role(kid).and_then(|r| r.act_at(t)).map_or((Vec::new(), true), |a| (a.clips.clone(), a.effects));
        if let Some(pick) = self.emotes.browse(ui, cx, &playing, effects) {
            self.add_act(cx, i, kid, t, &pick.label, pick.clips, pick.effects);
        }
    }
}

fn is_sound(p: &std::path::Path) -> bool {
    p.extension().is_some_and(|e| ["wav", "ogg", "mp3"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

impl Pane for Film {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        if !cx.session.project.has_film() {
            self.pause(cx);
            let text = "A film is made of shots cut from the scenes of this project, with emotes, sounds and titles on its timeline.";
            if ui::widgets::empty_state(ui, Icon::Film, "No film open", text, Some("New film")) {
                cx.session.project.film_open = true;
            }
            return;
        }
        self.check(cx);
        if !self.export.is_running() {
            self.keys(cx);
            self.run(cx);
            self.follow_files(cx);
            if !self.playing {
                self.open_scene(cx);
            }
        }
        {
            let Cx { session, audio, lib, jobs, ctx, prefs, .. } = cx;
            // The Avatar section may have put an emote's sounds in the player.
            if audio.emote_mix.swap(false, std::sync::atomic::Ordering::Relaxed) {
                self.sound.invalidate();
            }
            let heard = self.emote_sounds.film(&session.project.film, prefs.emote_sounds, lib);
            let sounds = lib.sounds.clone();
            self.sound.follow(heard, audio, sounds.as_ref(), jobs, ctx);
        }
        self.measure(cx);
        let area = ui.max_rect();
        // The dock is taken out so panels can use the rest of the section.
        let mut dock = std::mem::replace(&mut self.dock, Dock::new(DockLayout { floats: Vec::new(), ..layout() }));
        let centre = dock.show(ui, area, &mut |ui, p| self.panel(ui, p, cx, stage));
        let mut view = ui.new_child(UiBuilder::new().id_salt("film-view").max_rect(centre));
        view.set_clip_rect(centre);
        self.picture(&mut view, cx, stage);
        dock.show_floats(ui, area, &mut |ui, p| self.panel(ui, p, cx, stage));
        self.dock = dock;
        if std::mem::take(&mut self.reveal) {
            self.dock.reveal(P::Details, Edge::Right);
        }
        self.export_window(cx, stage);
        self.draw_thumbs(cx, stage);
    }

    fn bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        if !cx.session.project.has_film() {
            return;
        }
        let busy = self.export.is_running();
        let r = ui.add_enabled_ui(!busy, |ui| icon_text_button(ui, Icon::Close, "Close film")).inner;
        if r.on_hover_text("Put the film away. Undo brings it back").on_disabled_hover_text("The film is being written").clicked() {
            self.pause(cx);
            cx.session.project.close_film();
            self.sel = Sel::Shot;
            self.at = 0.0;
        }
        ui.add_enabled_ui(!cx.session.project.film.is_empty(), |ui| {
            if primary_button(ui, Icon::Export, "Export film").on_hover_text("Write the film as a video  Ctrl+E").on_disabled_hover_text("Add a shot first").clicked() {
                self.export.open = true;
            }
        });
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, _cx: &mut Cx, _stage: &mut Stage) {
        ui.menu_button("Panels", |ui| {
            panels_menu(ui, &mut self.dock, |p| match p {
                P::Timeline => Edge::Bottom,
                P::Cameras | P::Emotes => Edge::Left,
                _ => Edge::Right,
            });
        });
        if ui.button("Put panels back").on_hover_text("The arrangement this section came with").clicked() {
            self.dock = Dock::new(layout());
            self.dock.mark_changed();
        }
        ui.checkbox(&mut self.thirds, "Guide lines at thirds");
    }

    fn shortcuts(&self, k: &Keys) -> Vec<(String, &'static str)> {
        super::keys_and_moves(&[
            (&k.play, "Play or pause"),
            ("Left and Right", "One frame back or on"),
            ("Home and End", "To the start or the end"),
            (&k.key_frame, "Add a camera key"),
            (&k.cut, "Cut the shot or sound"),
            ("Ctrl+D", "Duplicate"),
            ("Ctrl+C, Ctrl+X, Ctrl+V", "Copy, cut and paste at the playhead"),
            ("Delete", "Remove what is selected"),
            ("Alt", "Drag without snapping"),
            ("Ctrl+wheel", "Zoom the timeline"),
        ])
    }

    fn export(&mut self, cx: &mut Cx) {
        if !cx.session.project.film.is_empty() {
            self.export.open = true;
        }
    }

    fn hint(&self, cx: &Cx, _stage: &Stage) -> String {
        if self.walking {
            return "Click the ground where the kid should go, with Shift to run. Drag a mark to move it, Esc to finish".into();
        }
        if !cx.session.project.has_film() {
            return "Press New film to start one".into();
        }
        if cx.session.project.film.is_empty() {
            return "Frame the view, then add it as the first shot".into();
        }
        format!("Drag the picture to move the camera, {} adds a camera key, {} cuts, Space plays, arrows step a frame", cx.prefs.keys.key_frame, cx.prefs.keys.cut)
    }

    fn act(&mut self, action: Action, cx: &mut Cx, stage: &mut Stage) {
        match action {
            Action::ShotFromView => {
                let scene = cx.session.project.scene().id;
                self.add_shot(cx, scene, staged::pose_of(&stage.camera), true);
            }
            Action::ActInFilm { label, clips, looping } => {
                let Some(kid) = cx.session.project.kid().map(|k| k.id) else { return };
                let secs = clips::emote_secs(&clips, looping, 1.0, cx.lib);
                if cx.session.project.film.is_empty() {
                    let scene = cx.session.project.scene().id;
                    self.add_shot(cx, scene, staged::pose_of(&stage.camera), true);
                    if let Some(s) = cx.session.project.film.shots.last_mut() {
                        s.secs = s.secs.max(secs);
                    }
                }
                let Some((i, t)) = self.now(&cx.session.project.film) else { return };
                self.add_act(cx, i, kid, t, &label, clips, true);
                if let Sel::Act { shot, kid, id } = self.sel
                    && let Some(s) = cx.session.project.film.shot_mut(shot)
                    && let Some(a) = s.role_mut(kid).acts.iter_mut().find(|a| a.id == id)
                {
                    a.looping = looping;
                }
                self.reveal = true;
            }
            Action::SoundToFilm(pick) => {
                let film = &mut cx.session.project.film;
                let id = film.new_id();
                film.place_sound(pick.clip(id, self.at));
                self.sel = Sel::Sound(id);
            }
            _ => {}
        }
    }

    fn leave(&mut self, cx: &mut Cx, _stage: &mut Stage) {
        self.pause(cx);
        self.walking = false;
    }

    fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, "film", &mut self.dock);
    }
}
