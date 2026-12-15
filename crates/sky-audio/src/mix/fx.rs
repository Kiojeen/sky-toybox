//! A sound with its effects worked out, for laying on a timeline.

use std::sync::Arc;

use anyhow::{Result, bail};
use sky_data::game::Progress;

use crate::bank::Pcm;
use crate::bank::decode::MAX_FRAMES;
use crate::dsp::engine::MAX_TAIL_S;
use crate::dsp::{Engine, FxSettings, render_with};

/// A sound after its effects, at the sound's own sample rate, in stereo.
#[derive(Clone, Debug)]
pub struct Processed {
    pub pcm: Arc<Pcm>,
    /// Where it goes round when looped.
    pub loop_points: Option<(u32, u32)>,
}

/// Runs the whole sound through `fx`.
///
/// Once through, echoes and reverb ring out after the end. With `looping` the result holds the
/// way in and then one round that repeats without a seam, echoes of the previous round included.
pub fn processed(pcm: &Arc<Pcm>, loop_points: Option<(u32, u32)>, fx: &FxSettings, looping: bool, progress: &Progress) -> Result<Processed> {
    if fx.is_clean() || pcm.frames() == 0 {
        return Ok(Processed { pcm: Arc::clone(pcm), loop_points });
    }
    if pcm.frames() as f64 / f64::from(fx.rate()) > f64::from(MAX_FRAMES) {
        bail!("the sound gets too long at this speed");
    }
    if looping { round(pcm, loop_points, fx, progress) } else { Ok(Processed { pcm: Arc::new(render_with(pcm, fx, None, true, progress)?), loop_points: None }) }
}

fn round(pcm: &Arc<Pcm>, loop_points: Option<(u32, u32)>, fx: &FxSettings, progress: &Progress) -> Result<Processed> {
    let sr = pcm.sample_rate.max(1);
    let have = pcm.frames();
    let (a, b) = match loop_points {
        Some((a, b)) if a < b && (a as usize) < have && !fx.reversed() => (a as usize, (b as usize).min(have)),
        _ => (0, have),
    };
    let mut fx = *fx;
    // A fade belongs to the sound's ends, which a loop does not have.
    (fx.level.fade_in_s, fx.level.fade_out_s) = (0.0, 0.0);
    // One round must last whole frames; the speed moves by less than a thousandth of a percent.
    let around = ((b - a) as f64 / f64::from(fx.rate())).round().max(1.0) as usize;
    if fx.speed.on {
        fx.speed.rate = ((b - a) as f64 / around as f64) as f32;
    }
    let rings = fx.delay.on || fx.reverb.on || fx.chorus.on || fx.pitch.on;
    let settle = (if rings { MAX_TAIL_S } else { 0.25 } * sr as f32) as usize;
    let start = (a as f64 / f64::from(fx.rate())).ceil() as usize + settle;
    let end = start + around;

    let mut e = Engine::new(sr as f32);
    e.set_source(Some(Arc::clone(pcm)), pcm.peak());
    e.set_settings(&fx);
    e.set_loop(Some((a as f64, b as f64)));
    e.play();
    let mut out = vec![[0.0f32; 2]; end];
    for block in out.chunks_mut(48_000) {
        progress.check_cancelled()?;
        e.render(block);
    }
    // The last moments lean over to what comes just before the round's start, so a tremolo or
    // chorus that is elsewhere in its swing does not click.
    let lean = (sr as usize / 100).min(around / 2).min(start);
    for i in 0..lean {
        let t = (i + 1) as f32 / lean as f32;
        let before = out[start - lean + i];
        let f = &mut out[end - lean + i];
        for c in 0..2 {
            f[c] += (before[c] - f[c]) * t;
        }
    }
    Ok(Processed { pcm: Arc::new(Pcm::new(sr, 2, out.into_flattened())), loop_points: Some((start as u32, end as u32)) })
}

/// Where source frames `a..b` of a sound end up after `fx`: `(trim, secs)` for a clip.
pub fn span_after(pcm: &Pcm, a: usize, b: usize, fx: &FxSettings) -> (f64, f64) {
    let per_sec = f64::from(pcm.sample_rate.max(1)) * f64::from(fx.rate());
    let a = a.min(pcm.frames());
    let b = b.clamp(a, pcm.frames());
    let from = if fx.reversed() { pcm.frames() - b } else { a };
    (from as f64 / per_sec, (b - a) as f64 / per_sec)
}
