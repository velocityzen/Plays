//! Sizes that the layout of subtitles uses.
//!
//! A size in em is a multiple of the font size of the subtitles.

/// Font size at a size setting of 1.0, as a fraction of the visible height of
/// the picture.
pub const FONT_SIZE: f32 = 0.05;
/// Smallest font size, in pixels.
pub const MIN_FONT_SIZE: f32 = 13.;
/// Largest font size, in pixels.
pub const MAX_FONT_SIZE: f32 = 48.;
/// Height of a row of text, in em.
pub const LINE_HEIGHT: f32 = 1.2;
/// Width at which rows wrap, as a fraction of the available width.
pub const WRAP_WIDTH: f32 = 0.9;
pub use crate::placing::{LAYOUT_HEIGHT, MIN_BOTTOM};
/// Space between the subtitles and the player controls, in em.
pub const ABOVE_CONTROLS: f32 = 0.25;
/// Opacity of the outline or the shadow.
pub const EDGE_OPACITY: f32 = 0.85;
/// Width of the outline, in em. The outline is at least one pixel wide.
pub const EDGE_WIDTH: f32 = 0.075;
/// Distance of the shadow down and to the right, as a multiple of the outline
/// width.
pub const SHADOW_OFFSET: f32 = 1.3;
/// Space between the text and the left and right sides of its background box,
/// in em.
pub const BACKGROUND_PADDING: f32 = 0.3;
/// Radius of the corners of the background box, in em.
pub const BACKGROUND_RADIUS: f32 = 0.12;
/// Smallest width at which ASS and SSA lines wrap, as a fraction of the
/// picture width.
///
/// It applies if the margins of a line leave less space.
pub const MIN_WRAP: f32 = 0.25;
/// Largest distance between two rings of an outline, in pixels.
///
/// An outline can consist of copies of the text, which are placed in rings
/// around it.
pub const MAX_OUTLINE_RING_DISTANCE: f32 = 3.;
/// Largest number of rings of an outline.
pub const MAX_OUTLINE_RINGS: f32 = 3.;
