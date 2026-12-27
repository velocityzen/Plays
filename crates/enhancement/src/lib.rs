//! Decodes both layers of Dolby Vision profile 7 and combines them.
//!
//! UHD Blu-ray discs use profile 7. The video has two layers. The base layer
//! is a complete HDR10 picture. The enhancement layer contains the differences
//! to the 12-bit master. The RPU, which is the Dolby Vision metadata of each
//! picture, says how to combine the layers. This crate calls that step
//! composing. The result is a normal HDR10 picture that is closer to the
//! master.
//!
//! To compose a video:
//!
//! 1. Find the enhancement layer with [`Layers::of_input`], and decode the
//!    base layer with your own decoder.
//! 2. Give each packet that can contain the enhancement layer to
//!    [`Layers::decode`] or [`Layers::hold`].
//! 3. For each decoded picture of the base layer, get its enhancement layer
//!    with [`Layers::take`].
//! 4. Get the [`Composer`] for the RPU from [`Composing::of`], and call
//!    [`Composer::compose`].
//!
//! There are two kinds of enhancement layers. A full enhancement layer (FEL)
//! changes the picture. A minimal enhancement layer (MEL) changes nothing, so
//! composing is not necessary. Use [`changes_picture`] to find out which kind a
//! file has.
//!
//! # Examples
//!
//! ```no_run
//! use enhancement::{Composing, Found, Layers, Result};
//! use ffmpeg_next::frame;
//!
//! /// Composes `base` into `out`. Returns `false` if this is not possible.
//! fn compose(
//!     base: &frame::Video,
//!     layers: &mut Layers,
//!     composing: &mut Composing,
//!     out: &mut frame::Video,
//! ) -> Result<bool> {
//!     let Some(timestamp) = base.timestamp() else {
//!         return Ok(false);
//!     };
//!     let Found::Frame(layer) = layers.take(timestamp) else {
//!         return Ok(false);
//!     };
//!     // If the layers have separate tracks, the enhancement layer has the RPU.
//!     let in_base = ffmpeg_safe::rpu(base).is_some();
//!     let Some(composer) = composing.of(if in_base { base } else { &layer }) else {
//!         return Ok(false);
//!     };
//!     composer.compose(base, &layer, out)?;
//!     Ok(true)
//! }
//! ```

mod compose;
mod error;
mod layers;
mod probe;
mod rows;

pub use compose::{Composer, Composing};
pub use error::{Error, Layer, Result};
pub use layers::{Found, Layers, Stream};
pub use probe::changes_picture;

#[cfg(any(test, feature = "testing"))]
pub mod testing;
