//! The things the game lets players put down: furniture, lights, plants, toys and pictures, with
//! small arrangements made of them. No window. `docs/items.md` says where it comes from.

mod list;
pub mod sets;

pub use list::{Item, Items, Shelf};

/// Steps of the game's building grid in one level unit.
pub const GRID: f32 = 6.0;

/// The turn an item starts with, from degrees about X, Y and Z.
pub fn start([x, y, z]: [f32; 3]) -> glam::Quat {
    glam::Quat::from_euler(glam::EulerRot::YXZ, y.to_radians(), x.to_radians(), z.to_radians())
}
