//! Subtitles' sizes. Sizes in `em` are shares of the subtitles' font size.

/// The font size at 100%, as a share of the picture's visible height,
/// and the least and most it is in pixels.
pub const FONT_SIZE: f32 = 0.05;
pub const MIN_FONT_SIZE: f32 = 13.;
pub const MAX_FONT_SIZE: f32 = 48.;
/// Line height, in em.
pub const LINE_HEIGHT: f32 = 1.2;
/// How much of the width lines wrap at.
pub const WRAP_WIDTH: f32 = 0.9;
/// The least room under subtitles at the bottom, in pixels.
pub const MIN_BOTTOM: f32 = 4.;
/// The room between subtitles and the controls when they show, in em.
pub const ABOVE_CONTROLS: f32 = 0.25;
/// The outline's or shadow's opacity and width (in em, at least a pixel),
/// and how far the shadow is down and right, in widths.
pub const EDGE_OPACITY: f32 = 0.85;
pub const EDGE_WIDTH: f32 = 0.075;
pub const SHADOW_OFFSET: f32 = 1.3;
/// The background box's padding either side and corner radius, in em.
pub const BACKGROUND_PADDING: f32 = 0.3;
pub const BACKGROUND_RADIUS: f32 = 0.12;
/// ASS and SSA lines wrap at least this much of the picture's width,
/// whatever their margins.
pub const MIN_WRAP: f32 = 0.25;
/// An outline is the text drawn around itself in rings this far apart
/// at most, in pixels, and no more rings than this.
pub const OUTLINE_RING: f32 = 3.;
pub const OUTLINE_RINGS: f32 = 3.;
/// Underlines and strikethroughs are this thick, in em (at least a
/// pixel); underlines this far below the baseline, in descents, and
/// strikethroughs this far above it, in ascents.
pub const RULE_WIDTH: f32 = 0.06;
pub const UNDERLINE_DEPTH: f32 = 0.6;
pub const STRIKEOUT_HEIGHT: f32 = 0.3;
/// Screenshots lay subtitles out as on a block showing just the picture,
/// this tall: tall enough that the font size isn't held to its least
/// or most, so it is `FONT_SIZE` of the picture.
pub const TEXT_HEIGHT: f32 = 720.;
