//! What a frame takes from the ones before it: the jitter sequence, the history's camera, and
//! exposure adaptation. Nothing here reads a clock.

use glam::{Mat4, Vec2, Vec3};

use super::input::{FrameInput, FrameMode};

/// Weight of the newest frame against the history in a live view.
const LIVE_WEIGHT: f32 = 0.1;
/// Live jitter repeats after this many frames.
const JITTER_FRAMES: u32 = 8;

#[derive(Default)]
pub(super) struct Temporal {
    /// The history texture holds the last picture.
    picture: bool,
    /// The previous depth texture belongs to that picture.
    depth: bool,
    /// Exposure was measured at least once since the level came up.
    exposed: bool,
    frame_index: u32,
    prev_view_proj: Mat4,
    prev_eye: Vec3,
    /// Offset of the last drawn picture from where it belongs, in pixels (x right, y down).
    pub last_shift: Vec2,
}

/// One pass over the scene.
pub(super) struct Pass {
    /// Sub-pixel offset of the projection, in pixels (x right, y up).
    pub jitter: Vec2,
    /// `Frame::taa.w`: weight of this pass against the history; 1 = no history, negative = plain
    /// average of a still.
    pub weight: f32,
    /// Water may reflect the previous picture.
    pub reflect: bool,
}

/// The passes one frame is made of.
pub(super) struct Plan {
    pub passes: Vec<Pass>,
    /// Share of the new measurement in the adapted exposure; 0 holds it.
    pub exposure_rate: f32,
}

impl Temporal {
    /// The textures were recreated: there is no last picture.
    pub fn forget_picture(&mut self) {
        self.picture = false;
        self.depth = false;
    }

    /// `reflects`: clear water is drawn and may reflect the screen.
    pub fn plan(&mut self, input: &FrameInput, reflects: bool) -> Plan {
        let first = !std::mem::replace(&mut self.exposed, true);
        let measure = first || input.auto_exposure;
        match input.mode {
            FrameMode::Live => {
                self.frame_index = self.frame_index.wrapping_add(1);
                // The game blends 5% of the new measurement per frame (at 60 fps).
                let adapted = 1.0 - 0.95f32.powf(input.dt.clamp(0.0, 0.5) * 60.0);
                let pass = Pass {
                    jitter: if input.taa { halton_offset(self.frame_index % JITTER_FRAMES + 1) } else { Vec2::ZERO },
                    weight: if input.taa && self.picture { LIVE_WEIGHT } else { 1.0 },
                    reflect: reflects && self.picture && self.depth,
                };
                let exposure_rate = if first {
                    1.0
                } else if measure && input.exposure_at_once {
                    1.0
                } else if measure {
                    adapted
                } else {
                    0.0
                };
                Plan { passes: vec![pass], exposure_rate }
            }
            FrameMode::Still { samples } => {
                let samples = samples.clamp(1, 64);
                self.forget_picture();
                let lead_in = reflects.then_some(Pass { jitter: Vec2::ZERO, weight: 1.0, reflect: false });
                let averaged = (0..samples).map(|k| Pass {
                    // The last one is not shifted, so the depth it leaves is exact.
                    jitter: if k + 1 == samples { Vec2::ZERO } else { halton_offset(k + 1) },
                    weight: if k == 0 { 1.0 } else { -1.0 / (k + 1) as f32 },
                    reflect: reflects,
                });
                Plan { passes: lead_in.into_iter().chain(averaged).collect(), exposure_rate: if measure { 1.0 } else { 0.0 } }
            }
        }
    }

    /// The pixel of each two by two whose cloud is traced in this frame. Every one has its turn in
    /// four frames, the opposite corner next.
    pub fn traced_pixel(&self) -> Vec2 {
        [Vec2::ZERO, Vec2::ONE, Vec2::X, Vec2::Y][self.frame_index as usize % 4]
    }

    /// The camera the history was drawn with (`now` when there is none) and how far the eye
    /// moved since; then `now` becomes the last one. `kept`: this pass's picture stays as
    /// history, `depth`: so does its depth.
    pub fn advance(&mut self, now: Mat4, eye: Vec3, kept: bool, depth: bool) -> (Mat4, Vec3) {
        let before = if self.picture { (self.prev_view_proj, eye - self.prev_eye) } else { (now, Vec3::ZERO) };
        self.prev_view_proj = now;
        self.prev_eye = eye;
        self.picture = kept;
        self.depth = depth;
        before
    }
}

/// The `i`-th (from 1) point of the Halton(2, 3) sequence, centred on the pixel.
fn halton_offset(i: u32) -> Vec2 {
    Vec2::new(halton(i, 2) - 0.5, halton(i, 3) - 0.5)
}

/// Radical inverse of `i` in `base` (Halton sequence), in [0, 1).
fn halton(mut i: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0f32, 0.0f32);
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halton_points_are_spread_and_centred() {
        let p: Vec<Vec2> = (1..=8).map(halton_offset).collect();
        assert_eq!(p[0], Vec2::new(0.0, 1.0 / 3.0 - 0.5));
        let mean = p.iter().sum::<Vec2>() / 8.0;
        assert!(mean.abs().max_element() < 0.1, "{mean}");
        assert!(p.iter().all(|p| p.abs().max_element() <= 0.5));
    }
}
