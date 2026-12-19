//! Plays: visualizers, quads that a fragment shader of their own draws
//! whole on the GPU (see `Window::paint_visualizer`).

use super::{DrawOrder, Primitive};
use crate::{Bounds, ContentMask, Hsla, ScaledPixels};

/// Plays: which fragment shader draws a visualizer, and what it's fed (see
/// `Window::paint_visualizer`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VisualizerShader {
    /// A speaker seen from the front, in the middle, as wide as fits: two
    /// thin rings, blurred a little, which move out with `level`, from 0 to
    /// 1: its basket's rim, a point wide, and inside it its cone's edge,
    /// two points wide, which moves twice as far.
    Speaker {
        /// How loud it plays, from 0 to 1.
        level: f32,
    },
}

impl VisualizerShader {
    /// Its number in the shaders, and the parameters they read, drawn at
    /// `scale_factor` device pixels a point.
    pub(crate) fn encode(self, scale_factor: f32) -> (VisualizerKind, [f32; 4]) {
        match self {
            Self::Speaker { level } => (
                VisualizerKind::Speaker,
                [level.clamp(0., 1.), scale_factor, 0., 0.],
            ),
        }
    }

    /// The visualizer `kind` and `params` came from.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn decode(kind: VisualizerKind, params: [f32; 4]) -> Self {
        match kind {
            VisualizerKind::Speaker => Self::Speaker { level: params[0] },
        }
    }
}

/// Plays: which fragment shader draws a `Visualizer`, as the shaders number
/// them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub(crate) enum VisualizerKind {
    #[default]
    Speaker = 0,
}

/// Plays: a quad drawn by a fragment shader of its own, which `kind` names,
/// in `color`, fed `params` (see `VisualizerShader`), such as a sound's
/// level; drawn as is, under what's drawn on it.
#[derive(Clone, Debug, Default)]
#[repr(C)]
pub(crate) struct Visualizer {
    pub order: DrawOrder,
    pub kind: VisualizerKind,
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub color: Hsla,
    pub params: [f32; 4],
}

// WGSL puts `bounds` on an 8-byte boundary, and so its size on a multiple
// of 8: 72 bytes, as blade checks on Linux.
const _: () = assert!(std::mem::offset_of!(Visualizer, bounds) % 8 == 0);
const _: () = assert!(std::mem::size_of::<Visualizer>() == 72);

impl From<Visualizer> for Primitive {
    fn from(visualizer: Visualizer) -> Self {
        Primitive::Visualizer(visualizer)
    }
}
