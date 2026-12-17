//! The game's instruments and the sheets played on them, without any UI.
//!
//! * [`pad`]: the keys under the player's hands, their scale and their shapes.
//! * [`instrument`]: which instruments the install has, and their sounds made ready to play.
//! * [`sheet`]: notes in layers, and every edit of them.
//! * [`engine`]: plays sheets and hands, sample by sample, through [`audio::Player`] or into a file.
//! * [`record`], [`practice`]: from playing to a sheet, and from a sheet to playing.
//! * [`formats`]: the community's sheet files, MIDI files and note text, in and out.
//! * [`notation`]: a sheet as staff notation, engraved, and as MusicXML or PDF.
//! * [`midi`]: keyboards that are plugged in.
//! * [`autoplay`]: sending a sheet as key presses to the game, and seeing that its instrument is shown.
//! * [`tunes`]: a few old tunes to begin with.

pub mod autoplay;
pub mod engine;
pub mod formats;
pub mod instrument;
pub mod midi;
pub mod notation;
pub mod pad;
pub mod practice;
pub mod record;
pub mod sheet;
pub mod tunes;
mod voice;

pub use engine::Band;
pub use instrument::{Instrument, Instruments, Loaded};
pub use pad::{Face, Pad};
pub use sheet::{BEAT, Layer, Note, Sheet};
