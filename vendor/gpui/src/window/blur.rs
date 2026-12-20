//! Plays: what a window paints drawn alone and blurred, or as one shape,
//! grown, cut out and blurred (see `BlurLayer`), and the blurs and shapes
//! it last drew, for tests.

#[cfg(any(test, feature = "test-support"))]
use crate::px;
use crate::{Blur, Bounds, ContentMask, Pixels, Point, Window};

impl Window {
    /// Invoke `f`, all it paints drawn apart, blurred as `blur` says,
    /// in window coordinates, and laid over what's under it once, within
    /// the content mask and clip shape it's painted within, which don't
    /// clip what `f` paints. Within another blur, it's blurred with that
    /// one only. Windows draws it as it is. This method should only be
    /// called as part of the paint phase of element drawing.
    pub fn with_blur<R>(&mut self, blur: Blur, f: impl FnOnce(&mut Self) -> R) -> R {
        self.with_effect(blur, None, f)
    }

    /// Invoke `paint` twice. All it paints first (`cutting` false)
    /// is drawn apart as one shape, each pixel the most of what's painted
    /// over it, its color premultiplied; grown by an ellipse `grown` wide
    /// across and down, each pixel the most of those within it, those just
    /// past its edge as far as it reaches them. All it paints then
    /// (`cutting` true) cuts that out as far as it covers it. The shape's
    /// then blurred as `blur` says and laid over what's under it once, as
    /// `with_blur` lays it. Within another blur, it's drawn as it is and
    /// what cuts it out is left out; Windows draws it as it is too (see
    /// `draws_shapes`). Quads and sprites are drawn as one shape; other
    /// primitives are drawn over what's under them as ever. This method
    /// should only be called as part of the paint phase of element drawing.
    pub fn with_shape(
        &mut self,
        grown: [Pixels; 2],
        blur: Blur,
        mut paint: impl FnMut(&mut Self, bool),
    ) {
        self.with_effect(blur, Some(grown), |window| {
            paint(window, false);
            window.next_frame.scene.cut_shape();
            paint(window, true);
        });
    }

    /// Whether `with_shape` grows and cuts out what's in it, and
    /// `with_blur` blurs it: not on Windows, which draws what's in them as
    /// it is, and nothing that cuts it out.
    pub fn draws_shapes(&self) -> bool {
        cfg!(not(target_os = "windows"))
    }

    /// `with_blur`, or `with_shape` if it's `grown`.
    fn with_effect<R>(
        &mut self,
        blur: Blur,
        grown: Option<[Pixels; 2]>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.invalidator.debug_assert_paint();
        let (content_mask, scale_factor) = (self.content_mask(), self.scale_factor());
        crate::painter::push_effect(
            &mut self.next_frame.scene,
            blur,
            grown,
            &content_mask,
            self.clip_shape,
            scale_factor,
        );
        let all = ContentMask {
            bounds: Bounds::new(Point::default(), self.viewport_size),
        };
        self.content_mask_stack.push(all);
        let clip_shape = std::mem::replace(&mut self.clip_shape, 0);
        let result = f(self);
        self.clip_shape = clip_shape;
        self.content_mask_stack.pop();
        self.next_frame.scene.pop_blur();
        result
    }

    /// The blurs the window drew last, shapes' that blur too, for
    /// tests: where each is drawn, grown by as far as it reaches, in
    /// logical pixels, its blur, and how many quads and sprites are drawn
    /// in it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_blurs(&self) -> Vec<(Bounds<Pixels>, Blur, usize)> {
        self.painted_effects()
            .into_iter()
            .filter(|(_, grown, blur, ..)| grown.is_none() || *blur != Blur::default())
            .map(|(bounds, _, blur, drawn, _)| (bounds, blur, drawn))
            .collect()
    }

    /// The shapes the window drew last (see `with_shape`), for
    /// tests: where each is drawn, grown by as far as it and its blur
    /// reach, how far it's grown, in logical pixels, its blur, and how many
    /// quads and sprites are drawn in it, and cut it out.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_shapes(&self) -> Vec<(Bounds<Pixels>, [Pixels; 2], Blur, usize, usize)> {
        self.painted_effects()
            .into_iter()
            .filter_map(|(bounds, grown, blur, drawn, cut)| {
                Some((bounds, grown?, blur, drawn, cut))
            })
            .collect()
    }

    /// Each blur and shape the window drew last, as
    /// `painted_shapes` gives them.
    #[cfg(any(test, feature = "test-support"))]
    #[allow(clippy::type_complexity)]
    fn painted_effects(&self) -> Vec<(Bounds<Pixels>, Option<[Pixels; 2]>, Blur, usize, usize)> {
        let scale_factor = self.scale_factor();
        let scene = &self.rendered_frame.scene;
        let quads = scene.quads.iter().map(|quad| quad.order);
        let glyphs = scene.monochrome_sprites.iter().map(|sprite| sprite.order);
        let images = scene.polychrome_sprites.iter().map(|sprite| sprite.order);
        let orders: Vec<_> = quads.chain(glyphs).chain(images).collect();
        let at = |order| orders.iter().filter(|at| **at == order).count();
        scene
            .blurs
            .iter()
            .map(|layer| {
                let bounds = layer.bounds;
                let bounds = Bounds::new(
                    crate::point(
                        px(bounds.origin.x.0 / scale_factor),
                        px(bounds.origin.y.0 / scale_factor),
                    ),
                    crate::size(
                        px(bounds.size.width.0 / scale_factor),
                        px(bounds.size.height.0 / scale_factor),
                    ),
                );
                let grown = (layer.grown).map(|grown| grown.0.map(|by| px(by / scale_factor)));
                let blur = Blur {
                    sigma: layer.blur.sigma.map(|sigma| sigma / scale_factor),
                    ..layer.blur
                };
                let cut = if grown.is_some() {
                    at(layer.order + 1)
                } else {
                    0
                };
                (bounds, grown, blur, at(layer.order), cut)
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/blur.rs"]
mod tests;
