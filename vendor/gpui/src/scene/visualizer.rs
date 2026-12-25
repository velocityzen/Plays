//! Plays: visualizers, quads that a fragment shader of their own draws
//! whole on the GPU (see `Window::paint_visualizer`).

use super::{DrawOrder, Primitive};
use crate::{Bounds, ContentMask, Hsla, Pixels, Rgba, ScaledPixels};

/// Plays: which fragment shader draws a visualizer, and what it's fed (see
/// `Window::paint_visualizer`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VisualizerShader {
    /// A speaker seen from the front, in the middle, as wide as fits: two
    /// thin rings that glow, blurred a little, which move out with `level`:
    /// its basket's rim, a point wide and half as bright, and inside it its
    /// cone's edge, two points wide, which moves twice as far. Less of the
    /// glow is in the cone, for text there. The color it's painted in is half
    /// of the rings', over the glow's.
    Speaker {
        /// How loud it plays, from 0 to 1: how far out its rings are, and
        /// how bright they glow.
        level: f32,
        /// The glow's colors, from its left to its right, each blended into
        /// the next.
        colors: [Rgba; 4],
        /// How much of the glow fills the cone, fading from its edge to the
        /// middle, from 0 to 1.
        fill: f32,
    },
    /// A line across its bounds, two points wide, that glows: a smooth curve
    /// by `heights`. The color it's painted in is half of the line's, over
    /// the glow's.
    Wave {
        /// How far up it is at each of as many places, from the left to the
        /// right edge, from 0, at rest, to 1.
        heights: [f32; 32],
        /// How far above the bottom it is at rest.
        rest: Pixels,
        /// How far below the top it is at 1: room for its glow, which is
        /// gone at the top.
        headroom: Pixels,
        /// The glow's colors, from the left to the right edge, each blended
        /// into the next.
        colors: [Rgba; 4],
        /// How much of the glow fills what's under the line, fading down to
        /// the bottom, from 0 to 1.
        fill: f32,
    },
}

/// Plays: which fragment shader draws a `Visualizer`, as the shaders number
/// them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub(crate) enum VisualizerKind {
    #[default]
    Speaker = 0,
    Wave = 1,
}

/// Plays: a quad drawn by a fragment shader of its own, which `kind` names,
/// in `color`, fed `params` (see `VisualizerShader`), such as a sound's
/// level, the `colors` it glows in, and for a wave its `heights`; drawn as
/// is, under what's drawn on it.
#[derive(Clone, Debug, Default)]
#[repr(C)]
pub(crate) struct Visualizer {
    pub order: DrawOrder,
    pub kind: VisualizerKind,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub params: [f32; 4],
    pub heights: [f32; 32],
    pub colors: [Rgba; 4],
}

// WGSL puts `bounds` on an 8-byte boundary, and so its size on a multiple
// of 8: 264 bytes, as blade checks on Linux.
const _: () = assert!(std::mem::offset_of!(Visualizer, bounds) % 8 == 0);
const _: () = assert!(std::mem::size_of::<Visualizer>() == 264);

impl Visualizer {
    /// `shader` over `bounds`, in `color`, at `scale_factor` device pixels a
    /// point.
    pub(crate) fn new(
        shader: VisualizerShader,
        bounds: Bounds<Pixels>,
        content_mask: ContentMask<Pixels>,
        color: Hsla,
        scale_factor: f32,
    ) -> Self {
        let drawn = Self {
            bounds: bounds.scale(scale_factor),
            content_mask: content_mask.scale(scale_factor),
            color,
            ..Self::default()
        };
        match shader {
            VisualizerShader::Speaker {
                level,
                colors,
                fill,
            } => Self {
                kind: VisualizerKind::Speaker,
                params: [level.clamp(0., 1.), scale_factor, fill.clamp(0., 1.), 0.],
                colors,
                ..drawn
            },
            VisualizerShader::Wave {
                heights,
                rest,
                headroom,
                colors,
                fill,
            } => Self {
                kind: VisualizerKind::Wave,
                params: [fill.clamp(0., 1.), scale_factor, rest.0, headroom.0],
                heights: heights.map(|height| height.clamp(0., 1.)),
                colors,
                ..drawn
            },
        }
    }

    /// The shader it was made with.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn shader(&self) -> VisualizerShader {
        match self.kind {
            VisualizerKind::Speaker => VisualizerShader::Speaker {
                level: self.params[0],
                colors: self.colors,
                fill: self.params[2],
            },
            VisualizerKind::Wave => VisualizerShader::Wave {
                heights: self.heights,
                rest: Pixels(self.params[2]),
                headroom: Pixels(self.params[3]),
                colors: self.colors,
                fill: self.params[0],
            },
        }
    }
}

impl From<Visualizer> for Primitive {
    fn from(visualizer: Visualizer) -> Self {
        Primitive::Visualizer(visualizer)
    }
}
