//! Plays: a Wayland window whose decorations the app draws, rounded
//! within its inset (see `Window::set_client_corner_radius`): the shape
//! its renderer clips what it draws on it to.

use super::{WaylandWindowState, inset_by_tiling};
use crate::{Bounds, Corners, Pixels, Point, ScaledPixels, Size, Tiling, WindowDecorations, px};

impl WaylandWindowState {
    /// The window's rounded rectangle, within its inset, and its
    /// corners' radii, in device pixels, where the app draws its own
    /// decorations. See `window_shape`.
    pub(super) fn window_shape(&self) -> (Bounds<ScaledPixels>, Corners<ScaledPixels>) {
        let radius = match self.decorations {
            WindowDecorations::Server => px(0.0),
            WindowDecorations::Client => self.client_corner_radius,
        };
        window_shape(
            self.bounds.size,
            self.inset(),
            self.tiling,
            radius,
            self.scale,
        )
    }
}

/// The rectangle within `inset` of a surface of `size`, on its sides
/// that aren't tiled, and `radius` for each corner neither side by which is,
/// scaled by `scale`.
fn window_shape(
    size: Size<Pixels>,
    inset: Pixels,
    tiling: Tiling,
    radius: Pixels,
    scale: f32,
) -> (Bounds<ScaledPixels>, Corners<ScaledPixels>) {
    let shape = inset_by_tiling(Bounds::new(Point::default(), size), inset, tiling);
    let round = |tiled: bool, beside: bool| {
        if tiled || beside { px(0.0) } else { radius }
    };
    let radii = Corners {
        top_left: round(tiling.top, tiling.left),
        top_right: round(tiling.top, tiling.right),
        bottom_right: round(tiling.bottom, tiling.right),
        bottom_left: round(tiling.bottom, tiling.left),
    };
    (shape.scale(scale), radii.scale(scale))
}

#[cfg(test)]
#[path = "tests/window_shape.rs"]
mod tests;
