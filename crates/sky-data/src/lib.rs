//! Everything Sky Toybox reads from a local install of *Sky: Children of the Light*, and the
//! plain data the sections share.
//!
//! * [`game`]: the game's file formats: install, levels, meshes, textures, atlases.
//! * [`kid`]: outfits, animation, posing, wind.
//! * [`scene`]: the scene file: kids, props, level, camera, light.
//! * [`look`]: render styles, backdrops, light rigs.
//! * [`paths`], [`image`]: per-user folders, JSON prefs, PNG.
//!
//! Parsers never panic on bad input: every read is bounds-checked and sizes from files are
//! validated before allocating.

pub mod game;
pub mod image;
pub mod kid;
pub mod look;
pub mod paths;
pub mod scene;
#[doc(hidden)]
pub mod testing;
