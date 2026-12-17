//! Dolby Vision profile 7 (UHD Blu-ray): an HDR10 base layer, and an
//! enhancement layer that brings it back to the 12-bit master it was cut
//! from. The player shows the master, and a cast re-encodes it.
//!
//! - the enhancement layer decoded beside the base layer, from a track of
//!   its own or split out of the base layer's, and paired with its frames
//!   by time (`Layers`)
//! - the two composed by each frame's RPU into a plain HDR10 frame
//!   (`Composer`), its composing kept while the RPU says the same
//!   (`Composing`)
//! - whether the enhancement layer adds to the base layer, from the first
//!   picture (`adds_to`)

mod compose;
mod error;
mod layers;
mod probe;
mod rows;

pub use compose::{Composer, Composing};
pub use error::{Error, Layer, Result};
pub use layers::{Found, Layers, Stream};
pub use probe::adds_to;

#[cfg(any(test, feature = "testing"))]
pub mod testing;
