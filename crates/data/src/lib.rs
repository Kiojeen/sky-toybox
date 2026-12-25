//! Everything Sky Toybox reads from a local install of *Sky: Children of the Light*, and the
//! plain data the sections share.
//!
//! * [`game`]: the game's file formats: install, levels, meshes, textures, atlases.
//! * [`kid`]: outfits, animation, posing, wind.
//! * [`scene`]: the scene file: kids, props, level, camera, light.
//! * [`level_look`]: a level's light, weather and running events.
//! * [`look`]: render styles, backdrops, light rigs.
//! * [`world`]: names, seasons, spirits, creatures, camera spots, star maps and sounds, joined up.
//! * [`paths`], [`cache`], [`image`], [`srgb`]: per-user folders, JSON prefs, cached tables, PNG, the colour curve.
//! * [`par`]: a parallel map.
//!
//! Parsers never panic on bad input: every read is bounds-checked and sizes from files are
//! validated before allocating.

mod bytes;
pub mod cache;
pub mod files;
pub mod game;
pub mod image;
pub mod kid;
pub mod level_look;
pub mod look;
pub mod par;
pub mod paths;
pub mod scene;
pub mod srgb;
#[doc(hidden)]
pub mod testing;
pub mod world;
