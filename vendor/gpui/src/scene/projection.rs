//! Plays: projective transforms of the plane that glyphs and images are
//! drawn through (see `Window::with_projection`), and the scene's list of
//! them, in device pixels, as the shaders read them.

use super::Scene;
use crate::{Bounds, ScaledPixels, point};

/// A projective transform of the plane that glyphs and images are
/// drawn through (see `Window::with_projection`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    /// By rows: a point (x, y) shows at (X / W, Y / W), where (X, Y, W) is
    /// this times (x, y, 1).
    pub matrix: [[f32; 3]; 3],
    /// The least W, past 0, so what would be behind the eye shows far off
    /// in front of it.
    pub floor: f32,
    /// How many times as wide glyphs are drawn first, about their origins.
    pub stretch: f32,
}

impl Projection {
    /// Drawn as it is.
    pub const IDENTITY: Self = Self {
        matrix: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        floor: f32::MIN_POSITIVE,
        stretch: 1.,
    };

    /// Where `point` shows.
    pub fn apply(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [across, down, w] = self.matrix.map(|[a, b, c]| a * x + b * y + c);
        let w = w.max(self.floor);
        [across / w, down / w]
    }

    /// `inner`, then this, its floor the greater, its stretch both.
    pub fn after(&self, inner: &Self) -> Self {
        let (a, b) = (self.matrix, inner.matrix);
        Self {
            matrix: std::array::from_fn(|row| {
                std::array::from_fn(|column| (0..3).map(|k| a[row][k] * b[k][column]).sum())
            }),
            floor: self.floor.max(inner.floor),
            stretch: self.stretch * inner.stretch,
        }
    }

    /// The same, in units `scale` times as many: device pixels for logical
    /// ones.
    pub(crate) fn scaled(&self, scale: f32) -> Self {
        let [[a, b, c], [d, e, f], [g, h, i]] = self.matrix;
        Self {
            matrix: [
                [a, b, c * scale],
                [d, e, f * scale],
                [g / scale, h / scale, i],
            ],
            ..*self
        }
    }
}

impl Scene {
    /// Add `projection`, in device pixels, for sprites to be drawn
    /// through, numbered from 1, as their `projection`s name it.
    pub(crate) fn push_projection(&mut self, projection: &Projection) -> u32 {
        let [r0, r1, r2] = projection.matrix;
        let row = |[a, b, c]: [f32; 3]| [a, b, c, 0.];
        self.projections.push(ProjectionMatrix {
            rows: [row(r0), row(r1), row(r2)],
            least: projection.floor,
            pad: [0; 3],
        });
        self.projections.len() as u32
    }
}

/// A `Projection`, in device pixels, as shaders read it: its
/// matrix's rows, each padded to four, and its floor, the least W.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub(crate) struct ProjectionMatrix {
    pub rows: [[f32; 4]; 3],
    pub least: f32,
    pub pad: [u32; 3],
}

impl ProjectionMatrix {
    /// Around where `bounds` shows through it.
    pub(crate) fn bounds(&self, bounds: &Bounds<ScaledPixels>) -> Bounds<ScaledPixels> {
        let (min, max) = (bounds.origin, bounds.bottom_right());
        let corners = [
            (min.x, min.y),
            (max.x, min.y),
            (min.x, max.y),
            (max.x, max.y),
        ];
        let [r0, r1, r2] = self.rows;
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        for (x, y) in corners {
            let at = |[a, b, c, _]: [f32; 4]| a * x.0 + b * y.0 + c;
            let w = at(r2).max(self.least);
            for (axis, row) in [r0, r1].into_iter().enumerate() {
                let shown = at(row) / w;
                low[axis] = low[axis].min(shown);
                high[axis] = high[axis].max(shown);
            }
        }
        Bounds::from_corners(
            point(ScaledPixels(low[0]), ScaledPixels(low[1])),
            point(ScaledPixels(high[0]), ScaledPixels(high[1])),
        )
    }
}

#[cfg(test)]
#[path = "tests/projection.rs"]
mod tests;
