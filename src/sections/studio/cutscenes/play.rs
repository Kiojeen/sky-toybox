//! A timeline playing on the stage. Everything it changes is the stage's, never the project's:
//! the camera, what the level shows, what the kids do and the stand-ins, and the sound player's
//! mix. Stopping gives all of it back.

use super::plan::{MUSIC, Plan};
use super::words;
use crate::core::Cx;
use crate::core::audio::FilmSound;
use crate::stage::clips::{self, CLIP_RATE};
use crate::stage::{Acting, Stage};
use data::game::timeline::{CameraAt, Who};
use data::scene::{AvatarSceneTransform, LEVEL_SCALE};
use egui::{Color32, Pos2, Rect, pos2};
use film::Film;
use glam::Vec3;
use render::camera::OrbitCamera;
use std::cell::Cell;
use std::sync::atomic::Ordering;

/// Metres ahead of the lens the studio camera turns about while it looks through the game's.
const AHEAD: f32 = 3.0;
/// Seconds the sound may run apart from the picture before it is put back in step.
const DRIFT: f64 = 0.25;
/// Studio units from a kid's feet to just over its head, at its own size.
const HEAD: f32 = 17.0;

pub struct Player {
    pub plan: Plan,
    /// Seconds into the timeline.
    pub t: f32,
    pub playing: bool,
    /// The user's camera, to go back to; follows the user while the timeline has no camera.
    before: OrbitCamera,
    /// The kid that plays the player, where it stood.
    kid: Option<(u64, AvatarSceneTransform)>,
    sounds: Film,
    sound: FilmSound,
    heard: bool,
    /// What the level was last told to show and light.
    forced: (Vec<(usize, bool)>, Vec<(usize, bool)>),
    drawn: Cell<Option<Rect>>,
}

impl Player {
    pub fn new(plan: Plan, cx: &Cx, stage: &mut Stage) -> Self {
        let kid = cx.session.project.scene().active_kid().map(|k| (k.id, k.at));
        stage.guests = plan.guests.iter().map(|g| g.kid.clone()).collect();
        let sounds = Film { sounds: plan.sounds.clone(), ..Film::default() };
        Self { plan, t: 0.0, playing: false, before: stage.camera.clone(), kid, sounds, sound: FilmSound::default(), heard: false, forced: Default::default(), drawn: Cell::new(None) }
    }

    pub fn secs(&self) -> f32 {
        self.plan.timeline.secs
    }

    pub fn play(&mut self) {
        if self.t >= self.secs() - 1e-3 {
            self.t = 0.0;
        }
        self.playing = true;
        self.heard = false;
    }

    pub fn pause(&mut self, cx: &Cx) {
        self.playing = false;
        self.hush(cx);
    }

    pub fn seek(&mut self, t: f32) {
        self.t = t.clamp(0.0, self.secs());
        self.heard = false;
    }

    /// Moves on by a frame and puts the stage where the timeline has it.
    pub fn frame(&mut self, cx: &mut Cx, stage: &mut Stage) {
        if self.playing {
            self.t += cx.dt;
            if self.t >= self.secs() {
                if self.plan.timeline.looping && self.secs() > 0.1 {
                    self.t %= self.secs();
                    self.heard = false;
                } else {
                    self.t = self.secs();
                    self.pause(cx);
                }
            }
            cx.ctx.request_repaint();
        }
        self.camera(stage);
        self.level(stage);
        self.kids(cx, stage);
        self.sound(cx);
    }

    fn camera(&mut self, stage: &mut Stage) {
        let start = self.kid.map_or_else(AvatarSceneTransform::default, |(_, at)| at);
        let player = self.plan.player_in_level(start, self.t);
        match self.plan.timeline.camera_at(&self.plan.shots, self.t, player).filter(|c| c.weight > 1e-3) {
            Some(c) => {
                let mut game = self.before.clone();
                aim(&mut game, &c, &self.plan);
                stage.camera = blend(&self.before, &game, c.weight);
            }
            // Between the game's cameras the view is the user's, to turn and move.
            None => self.before = stage.camera.clone(),
        }
    }

    fn level(&mut self, stage: &mut Stage) {
        let now = (self.plan.timeline.shown_at(self.t), self.plan.timeline.lit_at(self.t));
        if now != self.forced {
            stage.render.level.force(&now.0, &now.1);
            self.forced = now;
        }
    }

    fn kids(&self, cx: &mut Cx, stage: &mut Stage) {
        let t = self.t;
        let mut acting = Vec::new();
        if let Some((id, start)) = self.kid {
            let clip = self.plan.player.cue_at(t).map(|c| cue_clip(c, t, cx)).unwrap_or_else(|| idle(t, cx));
            acting.push(Acting { kid: id, clip, at: Some(self.plan.player.place_at(t, start)), hidden: self.plan.timeline.hides_player });
        }
        for g in &self.plan.guests {
            let clip = g.track.cue_at(t).map(|c| cue_clip(c, t, cx)).unwrap_or_else(|| idle(t, cx));
            acting.push(Acting { kid: g.kid.id, clip, at: Some(g.track.place_at(t, g.kid.at)), hidden: !g.track.there_at(t, g.there) });
        }
        stage.acting = acting;
    }

    fn sound(&mut self, cx: &mut Cx) {
        if self.sounds.sounds.is_empty() {
            return;
        }
        let Cx { audio, lib, jobs, ctx, .. } = cx;
        let changed = self.sound.follow(&self.sounds, audio, lib.sounds.as_ref(), jobs, ctx);
        // The mix is no longer the film's, nor an emote's of the Avatar section.
        audio.emote_mix.store(true, Ordering::Relaxed);
        if !self.playing {
            return;
        }
        let mix = &audio.player.mix;
        let at = f64::from(self.t);
        if !self.heard || changed || !mix.is_playing() || (mix.position() - at).abs() > DRIFT {
            mix.play(at, f64::from(self.secs()) + 1.0);
            self.heard = true;
        }
    }

    fn hush(&mut self, cx: &Cx) {
        if !self.sounds.sounds.is_empty() {
            cx.audio.player.mix.pause();
        }
        self.heard = false;
    }

    /// Gives the stage back as it was before the timeline played, and the plan for more.
    pub fn stop(mut self, cx: &Cx, stage: &mut Stage) -> Plan {
        self.hush(cx);
        stage.camera = self.before;
        stage.render.level.force(&[], &[]);
        stage.acting.clear();
        stage.guests.clear();
        self.plan
    }

    /// Paints the fades and the words over the picture, as seen through `camera`.
    pub fn overlay(&self, ui: &egui::Ui, rect: Rect, camera: &OrbitCamera) {
        self.drawn.set(Some(rect));
        let painter = ui.painter_at(rect);
        let (cover, white) = self.plan.timeline.fade_at(self.t);
        if cover > 0.0 {
            let c = if white { Color32::WHITE } else { Color32::BLACK };
            painter.rect_filled(rect, 0.0, c.gamma_multiply(cover.clamp(0.0, 1.0)));
        }
        if !self.plan.captions.iter().any(|c| c.at <= self.t && self.t < c.until) {
            return;
        }
        let head = |who: &Who| self.head(who, camera, rect);
        let place = |p: Vec3| screen(camera, rect, self.plan.to_studio.transform_point3(p));
        words::paint(&painter, &words::View { rect, place: &place, head: &head }, &self.plan.captions, self.t);
    }

    /// Where just over the head of someone is on the picture in `rect`, while they are there.
    pub fn head(&self, who: &Who, camera: &OrbitCamera, rect: Rect) -> Option<Pos2> {
        let t = self.t;
        let at = match who {
            Who::Player => {
                let (_, start) = self.kid?;
                self.plan.player.place_at(t, start)
            }
            Who::Npc { node, .. } => {
                let g = self.plan.guests.iter().find(|g| g.node == *node && g.track.there_at(t, g.there))?;
                g.track.place_at(t, g.kid.at)
            }
        };
        screen(camera, rect, Vec3::from(at.offset) + Vec3::Y * HEAD * at.scale)
    }

    /// Where the picture was last drawn.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn drawn_in(&self) -> Option<Rect> {
        self.drawn.get()
    }

    /// The timeline is playing music of its own, which the level's music gives way to.
    pub fn has_music(&self) -> bool {
        self.playing && self.plan.sounds.iter().any(|s| s.name == MUSIC)
    }
}

/// A point of the studio on the picture in `rect`; `None` behind the camera.
fn screen(camera: &OrbitCamera, rect: Rect, p: Vec3) -> Option<Pos2> {
    let c = camera.view_proj(rect.aspect_ratio().max(0.01)) * p.extend(1.0);
    (c.w > 1e-3).then(|| pos2(rect.center().x + c.x / c.w * rect.width() * 0.5, rect.center().y - c.y / c.w * rect.height() * 0.5))
}

/// The clip a cue plays at `t`.
fn cue_clip(c: &super::plan::Cue, t: f32, cx: &mut Cx) -> Option<clips::Playing> {
    let secs = (t - c.at).max(0.0) * CLIP_RATE * c.speed;
    clips::at(&c.clips, secs, c.looping, cx.lib).map(|p| p.with_effects(c.effects))
}

/// Standing, between the timeline's emotes.
fn idle(t: f32, cx: &mut Cx) -> Option<clips::Playing> {
    let idle = cx.lib.clips_of(&crate::core::Play::default());
    clips::at(&idle, t * CLIP_RATE, true, cx.lib)
}

/// Puts `camera` where the game's camera is, in a level placed by `plan`.
fn aim(camera: &mut OrbitCamera, c: &CameraAt, plan: &Plan) {
    let eye = plan.to_studio.transform_point3(c.pos);
    let look = c.look.normalize_or(Vec3::NEG_Z);
    camera.look(eye, eye + look * AHEAD * LEVEL_SCALE);
    camera.fov_deg = c.fov.clamp(8.0, 100.0);
    camera.roll_deg = 0.0;
    let (right, up, _) = camera.basis();
    camera.roll_deg = (-c.up.dot(right)).atan2(c.up.dot(up)).to_degrees();
    camera.auto_rotate = false;
}

/// Part of the way from the user's camera to the game's.
fn blend(from: &OrbitCamera, to: &OrbitCamera, w: f32) -> OrbitCamera {
    if w >= 1.0 - 1e-3 {
        return to.clone();
    }
    let mut c = to.clone();
    c.look(from.eye().lerp(to.eye(), w), from.target.lerp(to.target, w));
    c.fov_deg = from.fov_deg + (to.fov_deg - from.fov_deg) * w;
    c.roll_deg = from.roll_deg + (to.roll_deg - from.roll_deg) * w;
    c
}
