//! How many pixels the 3D picture is drawn with. A level at the size of a large window is more
//! than a small graphics chip can draw at a steady pace, so the picture is drawn smaller and
//! stretched while frames come too slowly. Pictures, recordings and films are not touched by it.

use serde::{Deserialize, Serialize};

/// What the user asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Detail {
    /// Every pixel while the machine keeps up, fewer while it does not.
    #[default]
    Auto,
    Full,
    Medium,
    Low,
}

/// The sizes Auto goes through, as shares of the view's width and height.
const STEPS: [f32; 4] = [1.0, 0.85, 0.7, 0.55];
/// Frames looked at before each decision: long enough that one hitch does not count.
const FRAMES: usize = 40;
/// Seconds a frame may take before the picture gets smaller: below 40 frames a second.
const SLOW: f32 = 1.0 / 40.0;
/// Seconds a frame takes at most when there may be room for a larger picture. The screen's own
/// pace hides how much room there is, so the larger size is tried and given up if it is slow.
const FAST: f32 = 1.0 / 54.0;
/// Seconds before a larger picture is tried, and the most this grows to after tries that failed.
const WAIT: (f32, f32) = (6.0, 120.0);
/// A smaller picture must save this share of a frame, or drawing is not what is slow.
const WORTH: f32 = 0.06;

/// Follows how long frames take, for [`Detail::Auto`].
#[derive(Debug)]
pub(super) struct Pace {
    step: usize,
    times: Vec<f32>,
    /// Seconds since the size changed, and until a larger one is tried.
    since: f32,
    wait: f32,
    /// The time of a frame before the picture last got smaller, until that is judged.
    before: Option<f32>,
    /// The last change was to a larger picture.
    tried: bool,
}

impl Default for Pace {
    fn default() -> Self {
        Self { step: 0, times: Vec::with_capacity(FRAMES), since: 0.0, wait: WAIT.0, before: None, tried: false }
    }
}

impl Pace {
    /// The share of the view's width and height to draw. `dt` is the time since the last frame;
    /// `steady` says that the last frame asked for this one at once, so that `dt` is how long a
    /// frame takes and not how long nothing happened.
    pub(super) fn scale(&mut self, want: Detail, dt: f32, steady: bool) -> f32 {
        match want {
            Detail::Full => return 1.0,
            Detail::Medium => return 0.75,
            Detail::Low => return 0.5,
            Detail::Auto => {}
        }
        if !steady {
            self.times.clear();
            return STEPS[self.step];
        }
        self.since += dt;
        self.times.push(dt);
        if self.times.len() >= FRAMES {
            self.times.sort_by(f32::total_cmp);
            let usual = self.times[FRAMES / 2];
            self.times.clear();
            self.judge(usual);
        }
        STEPS[self.step]
    }

    fn judge(&mut self, usual: f32) {
        if let Some(before) = self.before.take()
            && usual > before * (1.0 - WORTH)
        {
            // Fewer pixels did not help: something else is slow, so the sharper picture is kept.
            self.go(self.step - 1);
            self.wait = WAIT.1;
            self.since = 0.0;
            self.tried = false;
            return;
        }
        if usual > SLOW && self.step + 1 < STEPS.len() {
            // A picture found not worth making smaller is left alone for a while.
            if self.wait >= WAIT.1 && self.since < self.wait && !self.tried {
                return;
            }
            self.wait = if self.tried { (self.wait * 2.0).min(WAIT.1 * 0.5) } else { WAIT.0 };
            self.before = Some(usual);
            self.go(self.step + 1);
            self.tried = false;
        } else if usual < FAST && self.step > 0 && self.since > self.wait {
            self.go(self.step - 1);
            self.tried = true;
        }
    }

    fn go(&mut self, step: usize) {
        self.step = step;
        self.since = 0.0;
    }
}

/// `size` in pixels at a share of its width and height.
pub(crate) fn scaled(size: [u32; 2], share: f32) -> [u32; 2] {
    size.map(|v| ((v as f32 * share).round() as u32).max(64))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `secs` of frames that take `fixed` and `per_picture` times the share of pixels, no
    /// faster than a screen at 60.
    fn run(p: &mut Pace, secs: f32, fixed: f32, per_picture: f32) -> f32 {
        let mut t = 0.0;
        let mut s = STEPS[p.step];
        while t < secs {
            let dt = (fixed + per_picture * s * s).max(1.0 / 60.0);
            s = p.scale(Detail::Auto, dt, true);
            t += dt;
        }
        s
    }

    #[test]
    fn a_slow_card_gets_fewer_pixels_and_a_quick_one_all_of_them() {
        let mut p = Pace::default();
        assert_eq!(run(&mut p, 20.0, 0.002, 0.008), 1.0);
        let s = run(&mut p, 20.0, 0.002, 0.040);
        assert!((0.55..0.86).contains(&s), "{s}");
        // A lighter level brings the sharp picture back.
        assert_eq!(run(&mut p, 200.0, 0.002, 0.008), 1.0);
    }

    #[test]
    fn what_fewer_pixels_do_not_help_stays_sharp() {
        let mut p = Pace::default();
        let mut sharp = 0;
        for _ in 0..60 {
            sharp += usize::from(run(&mut p, 1.0, 0.050, 0.0005) == 1.0);
        }
        assert!(sharp > 50, "{sharp} of 60 s");
    }

    #[test]
    fn it_does_not_go_back_and_forth() {
        let mut p = Pace::default();
        run(&mut p, 10.0, 0.004, 0.024);
        let (mut was, mut changes) = (p.step, 0);
        for _ in 0..120 {
            run(&mut p, 1.0, 0.004, 0.024);
            changes += usize::from(p.step != was);
            was = p.step;
        }
        assert!(changes <= 12, "{changes} changes in two minutes");
    }

    #[test]
    fn pauses_are_not_slow_frames() {
        let mut p = Pace::default();
        for _ in 0..400 {
            assert_eq!(p.scale(Detail::Auto, 0.1, false), 1.0);
        }
        assert_eq!(scaled([1000, 100], 0.5), [500, 64]);
    }
}
