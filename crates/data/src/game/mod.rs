//! Reading Sky's game data from a local install.
//!
//! * [`install`]: finding the install, indexing meshes/images, the level list.
//! * [`tgcl`]: the generic `TGCL` reflection container (`Objects.level.bin`).
//! * [`level`]: placed objects, terrain materials, water, spawns, environments.
//! * [`env`]: environment (sun, sky, fog) records and the derived lighting.
//! * [`baked`]: `BstBaked.meshes`: terrain, clouds and per-object baked light.
//! * [`meshopt`]: the meshoptimizer vertex codec used by `baked`.
//! * [`terrain`]: the engine's built-in terrain material table.
//! * [`mesh`]: `.mesh` geometry, skinning, skeletons and markers.
//! * [`plants`]: where grass blades and flowers grow.
//! * [`ktx`]: `.ktx` textures: GPU upload prep and CPU decoding.
//! * [`texture`]: every mip/layer of a `.ktx`, formats, channels, `ImageDefs`,
//!   UI atlas sprites, a texture catalog with usage, PNG export.
//! * [`shaders`]: `ShaderDefs.lua`, what each material shader is compiled to do.
//! * [`timeline`]: cut scenes and the other timelines of a level, step by step.
//! * [`progress`]: progress/cancel shared with a background loader.

pub mod apk;
pub mod baked;
pub mod env;
pub mod etc;
pub mod events;
pub mod flames;
pub mod install;
pub mod ktx;
pub mod level;
pub mod mesh;
pub mod meshopt;
pub mod plants;
pub mod progress;
pub mod shaders;
pub mod terrain;
pub mod texture;
pub mod tgcl;
pub mod timeline;

#[cfg(test)]
mod audit;

pub use install::{GameInstall, LevelInfo};
pub use progress::Progress;
