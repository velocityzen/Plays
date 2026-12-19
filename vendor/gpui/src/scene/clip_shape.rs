//! Plays: shapes that quads, glyphs, emoji, images and SVGs are clipped to
//! (see `Window::with_clip_shape`): their edges, and the edges each band of
//! rows of a shape crosses, as the scene keeps them for the renderers.

use super::Scene;
use crate::{Bounds, Point, ScaledPixels, point};

impl Scene {
    /// Add a shape of `edges` to clip to, or (`inverse`) out of,
    /// within the `outer` one, numbered from 1, which it's clipped to as
    /// well, or 0 for none; it's numbered from 1, as primitives'
    /// `clip_shape`s name it.
    pub fn push_clip_shape(
        &mut self,
        edges: impl IntoIterator<Item = [Point<ScaledPixels>; 2]>,
        inverse: bool,
        outer: u32,
    ) -> u32 {
        debug_assert!(outer as usize <= self.clip_shapes.len());
        let start = self.clip_edges.len();
        let (mut min, mut max) = (
            point(ScaledPixels(f32::MAX), ScaledPixels(f32::MAX)),
            point(ScaledPixels(f32::MIN), ScaledPixels(f32::MIN)),
        );
        for [from, to] in edges {
            // Across, it covers nothing.
            if from.y == to.y {
                continue;
            }
            min = min.min(&from).min(&to);
            max = max.max(&from).max(&to);
            self.clip_edges.push(ClipEdge { from, to });
        }
        let count = self.clip_edges.len() - start;
        let bounds = if count == 0 {
            Bounds::default()
        } else {
            Bounds::from_corners(min, max)
        };
        let bands = self.push_clip_bands(start, bounds);
        self.clip_shapes.push(ClipShape {
            bounds,
            start: start as u32,
            count: count as u32,
            inverse: u32::from(inverse),
            outer,
            bands,
            rows: CLIP_BAND_ROWS,
        });
        self.clip_shapes.len() as u32
    }

    /// List the clip edges from `start` by the bands of `bounds`
    /// they cross, as `ClipShape::bands` says: where they start in
    /// `clip_bands`.
    fn push_clip_bands(&mut self, start: usize, bounds: Bounds<ScaledPixels>) -> u32 {
        let at = self.clip_bands.len();
        let rows = CLIP_BAND_ROWS as f32;
        let top = bounds.origin.y.0.floor();
        let bottom = (bounds.origin.y + bounds.size.height).0.ceil();
        let count = ((bottom - top) / rows).ceil() as usize;
        // The bands an edge crosses, some of each: one at least, none
        // being across.
        let crossed = |edge: &ClipEdge| {
            let (low, high) = (
                edge.from.y.0.min(edge.to.y.0),
                edge.from.y.0.max(edge.to.y.0),
            );
            let first = ((low - top) / rows).floor() as usize;
            let last = ((high - top) / rows).ceil() as usize;
            first..last.min(count)
        };
        let edges = &self.clip_edges[start..];
        // Where each band's edges start, and the last's end.
        let mut ends = vec![0; count + 1];
        for edge in edges {
            for band in crossed(edge) {
                ends[band + 1] += 1;
            }
        }
        ends[0] = (at + count + 1) as u32;
        for band in 0..count {
            ends[band + 1] += ends[band];
        }
        self.clip_bands.extend_from_slice(&ends);
        self.clip_bands.resize(ends[count] as usize, 0);
        for (index, edge) in edges.iter().enumerate() {
            for band in crossed(edge) {
                self.clip_bands[ends[band] as usize] = (start + index) as u32;
                ends[band] += 1;
            }
        }
        at as u32
    }

    /// `shape` of `prev_scene`, and those it's within, added again
    /// once each, as `shapes` numbers them now.
    pub(super) fn replay_clip_shape(
        &mut self,
        shape: u32,
        prev_scene: &Scene,
        shapes: &mut [u32],
    ) -> u32 {
        if shape == 0 {
            return 0;
        }
        let at = shape as usize - 1;
        if shapes[at] == 0 {
            let ClipShape {
                start,
                count,
                inverse,
                outer,
                ..
            } = prev_scene.clip_shapes[at];
            // One added before it, so this ends.
            let outer = self.replay_clip_shape(outer, prev_scene, shapes);
            let edges = &prev_scene.clip_edges[start as usize..][..count as usize];
            shapes[at] = self.push_clip_shape(
                edges.iter().map(|edge| [edge.from, edge.to]),
                inverse != 0,
                outer,
            );
        }
        shapes[at]
    }
}

/// A shape quads and sprites show only within, or (`inverse`) only
/// outside, and within the `outer` one too, numbered from 1, if it isn't
/// 0, which is always one before it: closed contours of straight edges,
/// `count` of `Scene::clip_edges` from `start`, in device pixels, filled
/// as libass fills a drawing. Each pixel shows as much of it as they cover: each
/// edge counts, with its direction, for how much of the pixel is right of
/// it, and their sum's size is no more than all of it, so what's covered
/// twice the same way is covered once, and twice opposite ways not at all.
/// `bounds` is around them, and nothing outside it is covered.
///
/// A pixel goes by the edges its band crosses alone, the others covering
/// none of its row: `bands` is where they're listed in `Scene::clip_bands`,
/// for each band of `rows` rows of pixels from the top of the row `bounds`
/// starts in, where its edges start there and, after them all, where the
/// last's end, then each band's edges, by where they are in
/// `Scene::clip_edges`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub(crate) struct ClipShape {
    pub bounds: Bounds<ScaledPixels>,
    pub start: u32,
    pub count: u32,
    pub inverse: u32,
    pub outer: u32,
    pub bands: u32,
    pub rows: u32,
}

/// How many rows of pixels each band of a `ClipShape` is.
const CLIP_BAND_ROWS: u32 = 4;

/// An edge of a `ClipShape`, from one point to another.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub(crate) struct ClipEdge {
    pub from: Point<ScaledPixels>,
    pub to: Point<ScaledPixels>,
}

#[cfg(test)]
#[path = "tests/clip_shape.rs"]
mod tests;
