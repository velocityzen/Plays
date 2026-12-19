//! Plays: a backdrop painted directly, the regions the system blurs or
//! glasses behind a see-through window under backdrops, and the backdrops
//! the window drew, for tests (see `BackdropStyle`).

use crate::{Backdrop, BackdropStyle, Bounds, Corners, Pixels, Window, WindowBackgroundAppearance};
#[cfg(any(test, feature = "test-support"))]
use crate::{ScaledPixels, point, px, size};

impl Window {
    /// Plays: paint a backdrop for an element of `bounds` and `corner_radii`
    /// (and `corner_smoothing`, see `Quad::corner_smoothing`), showing what
    /// is drawn under it as `style` says. See `BackdropStyle`.
    ///
    /// This method should only be called as part of the paint phase of element drawing.
    pub fn paint_backdrop(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        corner_smoothing: f32,
        style: BackdropStyle,
    ) {
        self.invalidator.debug_assert_paint();

        let backdrop = Backdrop::new(
            bounds,
            corner_radii,
            corner_smoothing,
            style,
            self.content_mask(),
            self.element_opacity(),
            self.scale_factor(),
        );
        self.next_frame.scene.insert_primitive(backdrop);
    }

    /// Plays: a see-through window has the system blur what's behind it, or
    /// lay glass over it, under backdrops that ask it to, from the frame
    /// just drawn, which is presented next.
    pub(super) fn update_behind_regions(&mut self) {
        let regions = if self.background_appearance == WindowBackgroundAppearance::Transparent {
            self.rendered_frame
                .scene
                .behind_regions(self.scale_factor())
        } else {
            Vec::new()
        };
        if self.behind_regions != regions {
            self.platform_window.set_behind_regions(&regions);
            self.behind_regions = regions;
        }
    }

    /// Plays: the backdrops the window drew last, for tests: each one's
    /// element bounds and style, its opacity the element's times the
    /// style's.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_backdrops(&self) -> Vec<(Bounds<Pixels>, BackdropStyle)> {
        let scale_factor = self.scale_factor();
        let unscale = |value: ScaledPixels| px(value.0 / scale_factor);
        self.rendered_frame
            .scene
            .backdrops
            .iter()
            .map(|backdrop| {
                let shape = backdrop.shape;
                let bounds = Bounds::new(
                    point(unscale(shape.origin.x), unscale(shape.origin.y)),
                    size(unscale(shape.size.width), unscale(shape.size.height)),
                );
                let style = BackdropStyle {
                    blur: unscale(backdrop.blur),
                    saturation: backdrop.saturation,
                    brightness: backdrop.brightness,
                    tint: backdrop.tint,
                    average: backdrop.average,
                    refraction: unscale(backdrop.refraction),
                    edge: unscale(backdrop.edge),
                    rim: backdrop.rim,
                    glow: backdrop.glow,
                    glow_color: backdrop.glow_color,
                    halo: unscale(backdrop.halo),
                    opacity: backdrop.opacity,
                    behind: backdrop.behind(),
                };
                (bounds, style)
            })
            .collect()
    }

    /// Plays: where each backdrop the window drew last is, as
    /// `painted_backdrops` has them, for tests: its element's bounds,
    /// where it draws, halo and all, and what that's clipped to.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_backdrop_clips(&self) -> Vec<[Bounds<Pixels>; 3]> {
        let scale_factor = self.scale_factor();
        let unscale = |bounds: Bounds<ScaledPixels>| {
            Bounds::new(
                point(
                    px(bounds.origin.x.0 / scale_factor),
                    px(bounds.origin.y.0 / scale_factor),
                ),
                size(
                    px(bounds.size.width.0 / scale_factor),
                    px(bounds.size.height.0 / scale_factor),
                ),
            )
        };
        self.rendered_frame
            .scene
            .backdrops
            .iter()
            .map(|backdrop| {
                [
                    unscale(backdrop.shape),
                    unscale(backdrop.bounds),
                    unscale(backdrop.content_mask.bounds),
                ]
            })
            .collect()
    }

    /// Plays: how round each backdrop the window drew last is at its
    /// corners, as `painted_backdrops` has them, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_backdrop_corners(&self) -> Vec<Corners<Pixels>> {
        let scale_factor = self.scale_factor();
        self.rendered_frame
            .scene
            .backdrops
            .iter()
            .map(|backdrop| {
                backdrop
                    .corner_radii
                    .map(|radius| px(radius.0 / scale_factor))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/backdrop.rs"]
mod tests;
