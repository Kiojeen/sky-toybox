//! The wing beats and swimming the game does in the vertex shader for crowds of creatures.
//!
//! Meshes such as `ButterflyA`, `BirdA` and `FishH` have no skeleton. Each instance carries a
//! phase that runs from 0 to 2 pi and the shader bends the rest pose by it. The same formulas work
//! on the skinned manta, bird and jellyfish meshes in their rest pose, which is how far-off ones
//! are drawn. Angles below are full rotation angles in radians, lengths are mesh units; meshes face
//! -Z with the wings along X.

use glam::{Quat, Vec3};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VertexMotion {
    Butterfly,
    Bird,
    Manta,
    Fish,
    Jellyfish,
}

/// Steering inputs of one instance. All zero is gentle idling.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MotionInput {
    /// 0 to 2 pi, wraps.
    pub phase: f32,
    /// Mantas: how steeply it climbs or dives, about -0.33 to 0.33; curls the body lengthwise.
    pub climb: f32,
    /// Jellyfish: -1 closed to 1 wide open.
    pub open: f32,
}

/// 0 inside `start`, rising to 1 over `1 / slope`, signed by the side of the body.
fn side(x: f32, start: f32, slope: f32) -> f32 {
    ((x.abs() - start) * slope).clamp(0.0, 1.0) * x.signum()
}

impl VertexMotion {
    /// The motion that suits a mesh, by resource name.
    pub fn for_mesh(mesh: &str) -> Option<Self> {
        Some(match mesh {
            "ButterflyA" | "AP16Butterfly_01" => Self::Butterfly,
            "BirdA" | "CharBirdAnim" | "CharBirdLowAnim" | "CharBirdDawnAnim" | "CharBlueBirdAnim"
            | "CharRavenAnim" => Self::Bird,
            "CharSkyRayCAnim" | "CharSkyRayMotherAnim" | "CharSkyRayMotherAnim2" | "CharSkyRayCNightAnim" => {
                Self::Manta
            }
            "FishB" | "FishE" | "FishF" | "FishG" | "FishH" | "CharFishSmallAnim" | "AP32_AeoliscusStrigatus" => {
                Self::Fish
            }
            "CharEnvJellyfishAnim" => Self::Jellyfish,
            _ => return None,
        })
    }

    /// Beats per second that look right. The game sets the phase from its flight code, so these
    /// are our own choice.
    pub fn beat(self) -> f32 {
        match self {
            Self::Butterfly => 2.2,
            Self::Bird => 1.6,
            Self::Manta => 0.35,
            Self::Fish => 1.1,
            Self::Jellyfish => 0.3,
        }
    }

    /// Phase after `seconds`, for an instance that started at `offset`.
    pub fn phase(self, seconds: f32, offset: f32) -> f32 {
        (seconds * self.beat() * TAU + offset).rem_euclid(TAU)
    }

    /// Moves one vertex and its normal.
    pub fn apply(self, p: Vec3, n: Vec3, input: MotionInput) -> (Vec3, Vec3) {
        let phase = input.phase;
        let (s, c) = phase.sin_cos();
        match self {
            Self::Butterfly => {
                // Wings beat as stiff plates while the body nods.
                let flap = Quat::from_rotation_z(1.2 * s * side(p.x, 0.02, 10.0));
                let nod = Quat::from_rotation_x(0.7 + 0.2 * c + 0.4 * (phase - 2.0 * p.z).cos());
                let q = nod * flap;
                (q * p + Vec3::Y * (0.65 * (phase - 0.2).cos()), q * n)
            }
            Self::Bird => {
                let tip = side(p.x, 0.6, 0.6);
                // Nothing bends near the middle of the back.
                let free = p.distance(Vec3::new(0.0, 0.0, 1.25)).min(1.0).powi(3);
                let angle = (0.9 * s + 0.1) * side(p.x, 0.1, 4.0) - (0.7 * c + 0.3) * tip;
                let q = Quat::from_rotation_z(angle * free);
                let lag = (phase - 0.1).cos();
                (q * p + Vec3::new(0.0, 0.5 * lag, 0.75 * lag * tip.abs()), q * n)
            }
            Self::Manta => {
                let wave = phase - 0.1 * p.z;
                let curl = 2.0 * p.z * (-0.045 * input.climb).clamp(-0.015, 0.015);
                let body = Quat::from_rotation_y(0.04 * wave.sin()) * Quat::from_rotation_x(0.1 * wave.cos() + curl);
                // Root, middle and tip of the wing lag behind each other. The tail does not flap.
                let flap =
                    0.3 * s * side(p.x, 0.5, 1.0) - 0.8 * c * side(p.x, 4.0, 0.04) - 4.0 * s * side(p.x, 13.0, 0.01);
                let q = Quat::from_rotation_z(flap * (15.0 - p.z).clamp(0.0, 1.0)) * body;
                // The shader also shifts the model so it turns about its shoulders.
                (q * p + Vec3::new(0.0, 0.25 * (phase - 0.1).cos(), -2.6), q * n)
            }
            Self::Fish => {
                // A wave down the body, as a twist about the vertical. The normal is left alone.
                let q = Quat::from_rotation_y(0.2 * (phase - 0.2 * p.z).sin());
                (q * p, n)
            }
            Self::Jellyfish => {
                // 0 at the crown of the bell (y = 1), 1 at its rim, more along the tentacles.
                let down = (1.0 - p.y) / 6.0;
                let pulse = 0.2 * s / ((phase - std::f32::consts::PI).abs() + 0.5);
                let stretch = 1.0 + 0.2 * pulse;
                let open = input.open.clamp(-1.0, 1.0);
                let flare = 0.25 + 0.3 * open;
                let (x, z) = (p.x / stretch, p.z / stretch);
                let bell = Quat::from_axis_angle(Vec3::new(-z, 1e-6, x).normalize_or(Vec3::X), 2.0 * down * flare);
                let sway = Quat::from_rotation_x(0.2 * down * (2.0 * (p.y + phase)).sin())
                    * Quat::from_rotation_y(1.6 * down * s);
                let q = sway * bell;
                let moved = Vec3::new(x, p.y * stretch + pulse + down * flare - 0.5 * open, z);
                (q * moved, q * n)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [VertexMotion; 5] =
        [VertexMotion::Butterfly, VertexMotion::Bird, VertexMotion::Manta, VertexMotion::Fish, VertexMotion::Jellyfish];

    #[test]
    fn stays_finite_and_keeps_normals_unit() {
        for m in ALL {
            for i in 0..16 {
                let input = MotionInput { phase: TAU * i as f32 / 16.0, climb: 0.3, open: -0.5 };
                for p in [Vec3::ZERO, Vec3::new(2.0, 0.1, -1.0), Vec3::new(-18.0, 1.0, 12.0), Vec3::new(0.0, -4.0, 0.0)]
                {
                    let (q, n) = m.apply(p, Vec3::Y, input);
                    assert!(q.is_finite() && q.distance(p) < 60.0, "{m:?} {p} {q}");
                    assert!((n.length() - 1.0).abs() < 1e-4, "{m:?}");
                }
            }
        }
    }

    #[test]
    fn wings_mirror_and_the_cycle_closes() {
        for m in [VertexMotion::Butterfly, VertexMotion::Bird] {
            let input = MotionInput { phase: 1.0, ..Default::default() };
            let (l, _) = m.apply(Vec3::new(-1.5, 0.0, 0.2), Vec3::Y, input);
            let (r, _) = m.apply(Vec3::new(1.5, 0.0, 0.2), Vec3::Y, input);
            assert!((l - r * Vec3::new(-1.0, 1.0, 1.0)).length() < 1e-5, "{m:?}");
        }
        for m in ALL {
            let at = |phase| m.apply(Vec3::new(1.0, 0.2, 0.5), Vec3::Y, MotionInput { phase, ..Default::default() }).0;
            assert!(at(0.0).distance(at(TAU)) < 1e-4, "{m:?}");
            assert!(at(0.0).distance(at(2.0)) > 1e-3, "{m:?}");
        }
        assert!((VertexMotion::Fish.phase(100.0, 1.0)) < TAU);
    }
}
