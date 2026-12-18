//! Which clip a kid plays and how far along it is.
//!
//! An emote is a list of clips played one after the other: an intro, then its body. Places in it
//! are fractions of the whole list, so a scrubber runs over all of it.

use crate::core::Library;
use crate::core::project::Play;
use data::kid::anim::{AnimEntryMeta, AnimSequence, ClipSample};
use film::ClipRef;
use std::sync::Arc;

pub use data::kid::anim::CLIP_RATE;
/// How long one emote takes to hand over to the next, in seconds.
const FADE: f32 = 0.25;

/// A clip at a moment.
#[derive(Clone, Debug)]
pub struct Playing {
    pub entry: Arc<AnimEntryMeta>,
    /// Seconds into the clip at its stored pace.
    pub secs: f32,
    pub looping: bool,
    /// The clip's particle effects are shown. Off for the odd levels of an emote.
    pub effects: bool,
}

impl Playing {
    pub fn sample(&self) -> ClipSample<'_> {
        ClipSample { entry: &self.entry, secs: self.secs, looping: self.looping, held: None, effects: self.effects }
    }

    /// The same clip with its effects shown or not.
    pub fn with_effects(mut self, on: bool) -> Self {
        self.effects = on;
        self
    }
}

/// Finds the clip playing `secs` (stored pace) into `clips`. The last one repeats or holds its
/// final pose. `None` when the game has none of them.
pub fn at(clips: &[ClipRef], secs: f32, looping: bool, lib: &mut Library) -> Option<Playing> {
    let lens = lengths(clips, looping, lib);
    let t = film::eval::clip_at(clips, secs, |c| {
        clips.iter().position(|k| std::ptr::eq(k, c)).map_or(0.0, |i| lens[i])
    })?;
    let entry = lib.clip(t.clip)?.clone();
    Some(Playing { entry, secs: t.secs, looping: t.last && looping, effects: true })
}

/// Seconds each clip takes at its stored pace; 0 for one the game does not have.
pub fn lengths(clips: &[ClipRef], looping: bool, lib: &mut Library) -> Vec<f32> {
    let n = clips.len();
    let entries: Vec<_> = clips.iter().map(|c| lib.clip(c).cloned()).collect();
    let Some(anims) = lib.anims.as_mut() else { return vec![0.0; n] };
    entries
        .iter()
        .enumerate()
        .map(|(i, e)| e.as_ref().map_or(0.0, |e| anims.pass_secs(e, looping && i + 1 == n)))
        .collect()
}

/// Length of an emote in seconds as it plays at `speed`.
pub fn emote_secs(clips: &[ClipRef], looping: bool, speed: f32, lib: &mut Library) -> f32 {
    lengths(clips, looping, lib).iter().sum::<f32>() / (CLIP_RATE * speed.max(0.05))
}

/// The clips of an emote as the game chains them: its intro once, then its body.
pub fn of_sequence(seq: &AnimSequence) -> Vec<ClipRef> {
    seq.playback_parts().iter().map(of_entry).collect()
}

pub fn of_entry(e: &AnimEntryMeta) -> ClipRef {
    ClipRef { pack: e.pack_name.clone(), name: e.name.clone() }
}

/// A kid's place in its emote while the stage plays live.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    clips: Vec<ClipRef>,
    looping: bool,
    secs: f32,
    now: Option<Playing>,
    fading: Option<(Playing, f32)>,
    /// A clip the walk mode plays instead of the kid's own, and its pace.
    pub(crate) instead: Option<(ClipRef, f32)>,
    /// What the walk mode shows instead, as several clips mixed.
    pub(crate) mix: Vec<Part>,
}

/// One clip of a mix, and how much of the picture it makes.
#[derive(Clone, Debug)]
pub struct Part {
    pub clip: ClipRef,
    pub weight: f32,
    /// How far through its repeat it is (0 to 1), or `None` for a clip that is played once.
    pub phase: Option<f32>,
    /// Seconds into a clip played once, at its stored pace.
    pub secs: f32,
}

impl Clock {
    /// Moves on by `dt` seconds and returns the clip to show with the one fading out under it.
    pub fn step(&mut self, play: &Play, lib: &mut Library, dt: f32) -> (Option<Playing>, Option<(Playing, f32)>, Vec<(Playing, f32)>) {
        if !self.mix.is_empty() {
            let (now, layers) = self.mixed(lib);
            self.now = now.clone();
            self.fading = None;
            return (now, None, layers);
        }
        let own = lib.clips_of(play);
        let walk = self.instead.clone();
        let (clips, looping, rate, paused) = match &walk {
            Some((c, pace)) => (std::slice::from_ref(c), true, *pace, None),
            None => (own.as_slice(), play.looping, play.speed.max(0.0), play.paused),
        };
        if self.clips != clips {
            self.clips = clips.to_vec();
            self.secs = 0.0;
            // A held pose is picked, not passed through: show it at once.
            self.fading = self.now.take().filter(|_| paused.is_none()).map(|p| (p, 1.0));
        }
        self.looping = looping;
        match paused {
            Some(at) => self.secs = at.clamp(0.0, 1.0) * lengths(clips, looping, lib).iter().sum::<f32>(),
            None => self.secs += dt * CLIP_RATE * rate,
        }
        if let Some((p, left)) = &mut self.fading {
            p.secs += dt * CLIP_RATE;
            *left -= dt / FADE;
        }
        if self.fading.as_ref().is_some_and(|(_, left)| *left <= 0.0) {
            self.fading = None;
        }
        self.now = at(clips, self.secs, looping, lib).map(|p| p.with_effects(walk.is_some() || play.effects));
        (self.now.clone(), self.fading.clone(), Vec::new())
    }

    /// The mix as one clip with the rest laid over it. The heaviest is the one underneath, and
    /// each of the others takes its share of what is already there.
    fn mixed(&self, lib: &mut Library) -> (Option<Playing>, Vec<(Playing, f32)>) {
        let mut parts: Vec<(Playing, f32)> = Vec::new();
        for p in &self.mix {
            let Some(entry) = lib.clip(&p.clip).cloned() else { continue };
            let secs = match p.phase {
                Some(phase) => lib.anims.as_mut().map_or(0.0, |a| a.pass_secs(&entry, true)) * phase,
                None => p.secs,
            };
            parts.push((Playing { entry, secs, looping: p.phase.is_some(), effects: true }, p.weight));
        }
        parts.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut parts = parts.into_iter();
        let Some((base, first)) = parts.next() else { return (None, Vec::new()) };
        let mut total = first.max(1e-3);
        let mut layers = Vec::new();
        for (p, w) in parts {
            total += w;
            layers.push((p, w / total));
        }
        (Some(base), layers)
    }

    /// Place in the whole emote (0 to 1) and its length in seconds at its own speed.
    pub fn progress(&self, play: &Play, lib: &mut Library) -> (f32, f32) {
        let lens = lengths(&lib.clips_of(play), play.looping, lib);
        let total: f32 = lens.iter().sum();
        if total <= 0.0 {
            return (0.0, 0.0);
        }
        let secs = total / (CLIP_RATE * play.speed.max(0.05));
        if let Some(p) = play.paused {
            return (p, secs);
        }
        let last = lens.last().copied().unwrap_or(0.0);
        let before = total - last;
        // Once past the intro the last clip goes round and round.
        let at = if self.secs <= total || last <= 0.0 {
            self.secs.min(total)
        } else if play.looping {
            before + (self.secs - before).rem_euclid(last)
        } else {
            total
        };
        (at / total, secs)
    }

    /// Continues from `place`, after scrubbing ends with the emote running.
    pub fn seek(&mut self, play: &Play, place: f32, lib: &mut Library) {
        self.secs = place.clamp(0.0, 1.0) * lengths(&lib.clips_of(play), play.looping, lib).iter().sum::<f32>();
        self.fading = None;
    }
}
