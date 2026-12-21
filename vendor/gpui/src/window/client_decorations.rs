//! Plays: windows whose decorations the app draws, rounded within their
//! inset (see PLAYS.md), and what a window drew of such decorations, for
//! tests: its borders, its shadows, and the pointer's style where the
//! mouse is.

#[cfg(any(test, feature = "test-support"))]
use crate::{Bounds, Corners, CursorStyle, Edges, Hsla, ScaledPixels, point, px, size};
use crate::{Pixels, Window};

impl Window {
    /// When using client side decorations, round the window's
    /// corners within its inset by `radius`, where neither side by a corner
    /// is tiled: what's drawn on it is clipped to them, its shadows aren't
    /// (Wayland).
    pub fn set_client_corner_radius(&mut self, radius: Pixels) {
        self.client_corner_radius = Some(radius);
        self.platform_window.set_client_corner_radius(radius);
    }

    /// The radius given by [`Self::set_client_corner_radius`].
    pub fn client_corner_radius(&self) -> Option<Pixels> {
        self.client_corner_radius
    }

    /// The pointer's style where the mouse is, as the window last
    /// drew, for tests: what it gives the platform while it's hovered.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hovered_cursor_style(&self) -> Option<CursorStyle> {
        self.rendered_frame.cursor_style(self)
    }

    /// The quads with a border the window drew last, for tests: each
    /// one's bounds, its borders' widths and color, and its corners' radii.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_borders(&self) -> Vec<(Bounds<Pixels>, Edges<Pixels>, Hsla, Corners<Pixels>)> {
        let scale_factor = self.scale_factor();
        let unscale = |value: ScaledPixels| px(value.0 / scale_factor);
        self.rendered_frame
            .scene
            .quads
            .iter()
            .filter(|quad| {
                let widths = quad.border_widths;
                [widths.top, widths.right, widths.bottom, widths.left]
                    .iter()
                    .any(|width| width.0 > 0.)
            })
            .map(|quad| {
                let bounds = quad.bounds;
                let bounds = Bounds::new(
                    point(unscale(bounds.origin.x), unscale(bounds.origin.y)),
                    size(unscale(bounds.size.width), unscale(bounds.size.height)),
                );
                let widths = quad.border_widths;
                let widths = Edges {
                    top: unscale(widths.top),
                    right: unscale(widths.right),
                    bottom: unscale(widths.bottom),
                    left: unscale(widths.left),
                };
                let radii = quad.corner_radii;
                let radii = Corners {
                    top_left: unscale(radii.top_left),
                    top_right: unscale(radii.top_right),
                    bottom_right: unscale(radii.bottom_right),
                    bottom_left: unscale(radii.bottom_left),
                };
                (bounds, widths, quad.border_color, radii)
            })
            .collect()
    }

    /// The shadows the window drew last, for tests: each one's
    /// bounds, corners' radii, blur and color.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_shadows(&self) -> Vec<(Bounds<Pixels>, Corners<Pixels>, Pixels, Hsla)> {
        let scale_factor = self.scale_factor();
        let unscale = |value: ScaledPixels| px(value.0 / scale_factor);
        self.rendered_frame
            .scene
            .shadows
            .iter()
            .map(|shadow| {
                let bounds = shadow.bounds;
                let bounds = Bounds::new(
                    point(unscale(bounds.origin.x), unscale(bounds.origin.y)),
                    size(unscale(bounds.size.width), unscale(bounds.size.height)),
                );
                let radii = shadow.corner_radii;
                let radii = Corners {
                    top_left: unscale(radii.top_left),
                    top_right: unscale(radii.top_right),
                    bottom_right: unscale(radii.bottom_right),
                    bottom_left: unscale(radii.bottom_left),
                };
                (bounds, radii, unscale(shadow.blur_radius), shadow.color)
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/client_decorations.rs"]
mod tests;
