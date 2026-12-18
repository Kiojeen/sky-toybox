//! A film's wind from the start of the shot, so a frame looked at by itself has the wind an
//! export gives it.

use super::Stage;
use crate::core::{Library, Project};
use egui_wgpu::RenderState;
use film::Film;

/// Longest stretch played over, in seconds; a shot longer than that starts its wind later.
const LONGEST: f32 = 20.0;

impl Stage {
    /// Starts the film's wind afresh and plays it from the start of the shots shown at `t`, a
    /// film frame at a time as an export does, up to `t`. A [`Stage::film_at`] at `t` with no
    /// time passed then has the wind the file has there.
    pub fn film_replay(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, film: &Film, t: f32) {
        self.film_rewind();
        let Some(m) = film.at(t) else { return };
        let fps = film.fps.max(1) as f32;
        let begins = [Some(m.main), m.over.map(|o| o.0)].into_iter().flatten().map(|s| t - s.t).fold(t, f32::min);
        let mut frame = (begins.max(t - LONGEST).max(0.0) * fps).ceil() as u32;
        let mut was = None;
        while (frame as f32) / fps < t {
            let at = frame as f32 / fps;
            let dt = if frame == 0 { 0.0 } else { 1.0 / fps };
            self.film_at(gpu, lib, project, film, at, dt, None);
            (was, frame) = (Some(at), frame + 1);
        }
        let dt = match was {
            Some(at) => t - at,
            None if t > 0.0 => 1.0 / fps,
            None => 0.0,
        };
        self.film_at(gpu, lib, project, film, t, dt, None);
    }
}
