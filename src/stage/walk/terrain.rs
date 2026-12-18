//! What the kid stands on and runs into.

use data::world::surface::Surface;
use glam::Vec3;

/// How tall the kid is for walls, and how wide: a step lower than `STEP` is walked over, and what
/// is higher than `HEIGHT` is over its head. Studio units, a kid being about 15 tall.
pub const STEP: f32 = 4.5;
pub const HEIGHT: f32 = 13.0;
pub const RADIUS: f32 = 2.6;

pub trait Terrain {
    /// The highest ground under `(x, z)` that is below `max_y`, and the kind of it when the
    /// scene says.
    fn ground(&self, x: f32, z: f32, max_y: f32) -> Option<(f32, Option<Surface>)>;

    /// Where a kid at `at` is pushed to by the walls it has gone into, if it has.
    fn push(&self, at: Vec3) -> Option<Vec3>;
}

/// Level ground with no walls.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Flat(pub f32);

#[cfg(test)]
impl Terrain for Flat {
    fn ground(&self, _: f32, _: f32, max_y: f32) -> Option<(f32, Option<Surface>)> {
        (self.0 <= max_y).then_some((self.0, None))
    }

    fn push(&self, _: Vec3) -> Option<Vec3> {
        None
    }
}
