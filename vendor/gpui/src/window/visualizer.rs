//! Plays: a window's visualizers (see `Visualizer`): painting them, and,
//! for tests, those it drew last.

use crate::{Bounds, Hsla, Pixels, Visualizer, VisualizerShader, Window};
#[cfg(any(test, feature = "test-support"))]
use crate::{point, px, size};

impl Window {
    /// Plays: paint a visualizer over `bounds`, in `color`: a fragment
    /// shader of its own, which `shader` names, fed what it says. See
    /// `VisualizerShader`.
    ///
    /// This method should only be called as part of the paint phase of element drawing.
    pub fn paint_visualizer(
        &mut self,
        bounds: Bounds<Pixels>,
        shader: VisualizerShader,
        color: Hsla,
    ) {
        self.invalidator.debug_assert_paint();

        let scale_factor = self.scale_factor();
        let content_mask = self.content_mask();
        let opacity = self.element_opacity();
        let (kind, params) = shader.encode(scale_factor);
        self.next_frame.scene.insert_primitive(Visualizer {
            order: 0,
            kind,
            bounds: bounds.scale(scale_factor),
            content_mask: content_mask.scale(scale_factor),
            color: color.opacity(opacity),
            params,
        });
    }

    /// Plays: the visualizers the window drew last, for tests: each one's
    /// bounds, shader and color, its opacity the element's times the
    /// color's.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted_visualizers(&self) -> Vec<(Bounds<Pixels>, VisualizerShader, Hsla)> {
        let scale_factor = self.scale_factor();
        self.rendered_frame
            .scene
            .visualizers
            .iter()
            .map(|visualizer| {
                let bounds = visualizer.bounds;
                let bounds = Bounds::new(
                    point(
                        px(bounds.origin.x.0 / scale_factor),
                        px(bounds.origin.y.0 / scale_factor),
                    ),
                    size(
                        px(bounds.size.width.0 / scale_factor),
                        px(bounds.size.height.0 / scale_factor),
                    ),
                );
                let shader = VisualizerShader::decode(visualizer.kind, visualizer.params);
                (bounds, shader, visualizer.color)
            })
            .collect()
    }
}
