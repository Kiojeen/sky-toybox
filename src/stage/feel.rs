//! What a kid on the move shows and sounds like: dust, wind and trails in the picture, and
//! footsteps, flaps and wind in the sound. `docs/movement.md` says where each comes from.

use super::play::{Beat, Walk};
use crate::core::audio::Audio;
use crate::core::jobs::{Job, Jobs};
use crate::core::{Library, Prefs};
use audio::moves::{Hands, Kit, Report, Sound};
use data::world::surface::Surface;
use glam::Vec3;
use render::movement_fx::{Burst, Motion};
use render::stage::AvatarRenderState;
use std::sync::Arc;

/// Speed at which the wind of flight is at its loudest, units a second. A dive is the fastest.
const LOUDEST: f32 = 105.0;
/// Climbing or falling this fast, units a second, is all of the wind of a climb or a dive: a
/// dive falls at 85.
const CLIMB: f32 = 85.0;

/// Which sounds of the kid may be heard this frame, and how loud.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub footsteps: bool,
    pub flight: bool,
    pub slides: bool,
    pub volume: f32,
}

impl Heard {
    pub const NONE: Heard = Heard { footsteps: false, flight: false, slides: false, volume: 0.0 };
    #[cfg(test)]
    pub const ALL: Heard = Heard { footsteps: true, flight: true, slides: true, volume: 1.0 };

    /// What the preferences say: the speaker of the walk over the switches of each kind.
    pub fn of(prefs: &Prefs) -> Heard {
        let m = prefs.move_sounds;
        if !prefs.movement_sounds {
            return Heard::NONE;
        }
        Heard { footsteps: m.footsteps, flight: m.flight, slides: m.slides, volume: m.volume.clamp(0.0, 1.0) }
    }

    pub fn any(&self) -> bool {
        (self.footsteps || self.flight || self.slides) && self.volume > 0.0
    }

    /// Whether the sound of a beat is to be heard.
    fn hears(&self, b: &Beat) -> bool {
        match b {
            Beat::Foot { .. } | Beat::Land { .. } | Beat::Jump => self.footsteps,
            Beat::Flap { .. } | Beat::Lift | Beat::Boost | Beat::Dive { .. } => self.flight,
            Beat::SlideStart | Beat::SlideCurve => self.slides,
        }
    }
}

#[derive(Default)]
pub struct Feel {
    hands: Option<Hands>,
    job: Option<Job<Kit>>,
    /// Reading the sounds was tried, so that a failure is not tried again every frame.
    tried: bool,
    /// What the game's events gave, once the recordings are read.
    pub report: Vec<Report>,
    /// Why there is no sound, when there is none.
    pub problem: Option<String>,
    wind: f32,
    /// What was heard last frame, so that a sound switched off is cut at once, and the volume
    /// the player was last told.
    heard: Option<Heard>,
}

impl Feel {
    /// Starts reading the sounds when they are wanted and the game's sound index is ready.
    pub fn prepare(&mut self, ctx: &egui::Context, jobs: &mut Jobs, lib: &Library, audio: &Audio, on: bool) {
        match crate::core::jobs::take(&mut self.job) {
            Some(Ok(kit)) => {
                self.report = kit.report.clone();
                self.hands = Some(Hands::new(&audio.player, Arc::new(kit)));
            }
            Some(Err(e)) => self.problem = Some(format!("The sounds of walking and flying could not be read: {e:#}")),
            None => {}
        }
        if self.job.is_none() && self.hands.is_none() && on && !self.tried
            && let Some(index) = &lib.sounds
        {
            self.tried = true;
            let index = Arc::clone(index);
            self.job = Some(Job::start(jobs, ctx, "Reading movement sounds", move |p| Kit::load(&index, p)));
        }
        if let Some(hands) = &self.hands {
            hands.tidy();
        }
    }

    /// Silences everything, as when the walk ends.
    pub fn stop(&mut self) {
        self.wind = 0.0;
        self.heard = None;
        if let Some(h) = &self.hands {
            h.hush();
        }
    }

    /// One frame: tells the picture and the sound what the kid does.
    pub fn step(&mut self, render: &mut AvatarRenderState, w: &mut Walk, level_surface: Surface, heard: Heard, dt: f32) {
        let beats = w.take_beats();
        if let Some(h) = &self.hands
            && self.heard != Some(heard)
        {
            // A kind switched off stops at once; the volume follows the slider.
            if self.heard.is_some_and(|was| was.any() && !heard.any()) {
                h.hush();
            }
            h.volume(heard.volume);
            self.heard = Some(heard);
        }
        let on = if w.icy() { Surface::Ice } else { w.surface.unwrap_or(level_surface) };
        let pos = w.pos;
        let joint = |render: &AvatarRenderState, name: &str| render.posed_joints.get(name).copied();
        let mut bursts = Vec::new();
        let m = w.motion();
        for b in &beats {
            match *b {
                Beat::Foot { left, run, loud } => {
                    // Where the foot is, put on the ground.
                    let at = joint(render, if left { "L_foot" } else { "R_foot" }).map_or(pos, |j| Vec3::new(j.x, pos.y, j.z));
                    bursts.push(Burst::Foot { at, run, strength: loud, on });
                }
                Beat::Land { loud, .. } => bursts.push(Burst::Land { at: pos, strength: loud, on }),
                Beat::Jump => bursts.push(Burst::Jump { at: pos, on }),
                Beat::Flap { power } => {
                    let at = joint(render, "M_capBRoot").unwrap_or(pos + Vec3::Y * 9.0);
                    bursts.push(Burst::Flap { at, strength: power, light: m.light });
                }
                Beat::Lift => bursts.push(Burst::Lift { at: pos + Vec3::Y * 8.0 }),
                Beat::Boost => bursts.push(Burst::Boost { at: pos + Vec3::Y * 7.0, back: -m.vel.normalize_or(Vec3::Z) }),
                Beat::Dive { .. } | Beat::SlideStart | Beat::SlideCurve => {}
            }
            if let (true, Some(h)) = (heard.hears(b), &mut self.hands) {
                let sound = match *b {
                    Beat::Foot { run, loud, .. } => Some(Sound::Foot { on, run, loud }),
                    Beat::Land { loud, .. } => Some(Sound::Land { on, loud }),
                    Beat::Jump => Some(Sound::Jump { on, loud: 0.6 }),
                    Beat::Flap { power } => Some(Sound::Flap { loud: power }),
                    Beat::Lift => Some(Sound::Lift { loud: 0.8 }),
                    Beat::Boost => Some(Sound::Boost { loud: 0.8 }),
                    Beat::Dive { down } => Some(Sound::Dive { down, loud: 0.8 }),
                    Beat::SlideStart => Some(Sound::SlideStart { loud: (m.vel.length() / 40.0).clamp(0.3, 1.0) }),
                    Beat::SlideCurve => Some(Sound::SlideCurve { loud: (m.vel.length() / 40.0).clamp(0.3, 1.0) }),
                };
                if let Some(s) = sound {
                    h.play(s);
                }
            }
        }
        // The kid in the air makes streaks and trails; its middle is where they are measured from.
        let flying = m.flying;
        render.movement.set(Some(Motion { at: pos + Vec3::Y * 7.0, vel: m.vel, flying, diving: m.diving, boosting: m.boosting, light: m.light, sliding: m.sliding, on }), &bursts);
        // Wind blows in flight and in a fast fall, and eases in and out so it never jumps; the
        // player mixes its loops by speed and by climbing or falling.
        let speed = m.vel.length();
        let want = if heard.flight && (flying || m.vel.y < -35.0) { 1.0 } else { 0.0 };
        self.wind += (want - self.wind) * (1.0 - (-3.0 * dt).exp());
        if let Some(h) = &self.hands {
            h.wind(self.wind, (speed / LOUDEST).clamp(0.0, 1.0), (m.vel.y / CLIMB).clamp(-1.0, 1.0));
            // The slide's own sound, which follows the pace and the ground.
            let slide = if heard.slides && m.sliding { (m.vel.length() / 34.0).clamp(0.0, 1.2) } else { 0.0 };
            h.slide(on, slide);
        }
    }
}
