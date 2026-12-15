//! Watertight kids on stands, ready to slice.
//!
//! [`Printer::build`] turns the posed scene into a [`Figure`]: one closed solid on a stand, with
//! the textures' colours, or a few pieces that plug together. [`check`] measures it and [`write()`]
//! saves it. Nothing here draws or needs a GPU.
//!
//! ```no_run
//! # fn scene() -> sky_exchange::scene::ExportSceneData { todo!() }
//! use sky_print::{ExportSettings, PrintSettings, Printer};
//! let progress = sky_data::game::Progress::default();
//! let mut settings = PrintSettings::default();
//! settings.text.text = "Juno".into();
//! let mut printer = Printer::default();
//! let figure = printer.build(&scene(), &settings, &progress)?;
//! // Another stand is ready in a fraction of a second: the body is kept.
//! settings.stand.shape = sky_print::StandShape::Cloud;
//! let figure = printer.build(&scene(), &settings, &progress)?;
//! let report = sky_print::check(&figure, &Default::default(), &progress)?;
//! assert!(report.watertight() && report.stands());
//! sky_print::write(&figure, "juno.3mf".as_ref(), &ExportSettings::default())?;
//! # anyhow::Ok(())
//! ```
//!
//! How the solid is made:
//!
//! * [`mod@source`]: the scene as clean surfaces, split into solids and sheets.
//! * [`mod@shape`]: all of them as one function, thickened where too thin.
//! * [`mod@field`]: which points of a sparse grid are solid; closed voids are filled.
//! * [`mod@extract`], [`mod@decimate`]: the surface, sharp where it should be, then simplified.
//! * [`mod@plane`], [`mod@slice`]: exact flat cuts, shared by the stand, the text and the joints.
#![allow(rustdoc::private_intra_doc_links)]

mod beds;
mod body;
mod bvh;
mod check;
mod color;
mod decimate;
mod export;
mod extract;
mod field;
mod glyphs;
mod hollow;
mod job;
mod mesh;
mod note;
mod outline;
mod par;
mod plane;
mod settings;
mod shape;
mod slice;
mod source;
mod split;
mod stand;

pub use beds::{BEDS, Bed, arrange};
pub use check::{Balance, BedFit, CheckSettings, Island, Material, PieceReport, Report, check};
pub use color::Palette;
pub use export::{ExportSettings, Format, bytes, write};
pub use job::{Figure, Printer, solidify};
pub use mesh::{Region, Topology, TriMesh};
pub use outline::outline;
pub use note::Note;
pub use settings::*;
pub use split::Piece;
