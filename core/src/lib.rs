//! Silverfox engine: light -> film -> development -> print -> screen. No film names, no UI.
//! Section numbers in comments refer to docs/FILM_SIM_SPEC.md.

pub mod bake;
pub mod blur;
pub mod chemistry;
pub mod crystals;
pub mod export;
pub mod halo;
pub mod live;
pub mod microscope;
pub mod photo;
pub mod profile;
pub mod render;
pub mod spectra;
pub mod tables;
pub mod upsample;

pub use photo::Photo;
pub use live::{Live, Shot, Show};
pub use profile::{Library, Profile};
pub use chemistry::{Agitation, Lab};
pub use crystals::Crystals;
pub use render::{BlackMist, Filter, Params, PrintLight, Renderer, View};
