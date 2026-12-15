//! Shared spaces without the interface: which items the game lets a player place, where, how
//! many, and the files a layout is kept in. `docs/spaces.md` says how the game does it.

pub mod compare;
pub mod design;
pub mod items;
pub mod layout;
pub mod limits;
pub mod memory;
pub mod message;
pub mod places;
pub mod sets;

pub use design::{Design, DesignItem};
pub use items::{Item, Items, Shelf};
pub use layout::{Layout, Placed};
pub use memory::{Memory, Step};
pub use message::{Message, Paper};
pub use places::{Area, Origin, Place};

/// Steps of the game's building grid in one level unit.
pub const GRID: f32 = 6.0;

/// Moves a level position to the game's building grid.
pub fn snap(p: glam::Vec3) -> glam::Vec3 {
    (p * GRID).round() / GRID
}
