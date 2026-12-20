//! Plays: what a window paints blurred, or as shapes, and how the window
//! says it drew them.

use super::*;
use crate::{
    Context, IntoElement, Render, Styled, TestAppContext, VisualTestContext, canvas, fill, point,
    red, size,
};

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

const BLURRED: Blur = Blur {
    sigma: [1., 0.5],
    passes: 0,
};

const SOFTENED: Blur = Blur {
    sigma: [0.5, 0.],
    passes: 1,
};

/// Paints a quad blurred within a content mask and a clip shape, then a
/// quad after it within the clip shape; a shape grown and cut out, not
/// blurred; and one blurred.
struct Blurred;

impl Render for Blurred {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            |_, (), window, _| {
                let mask = ContentMask {
                    bounds: rect(0., 0., 100., 100.),
                };
                window.with_content_mask(Some(mask), |window| {
                    let corners = [point(px(0.), px(0.)), point(px(0.), px(100.))];
                    let triangle = [corners, [corners[1], point(px(100.), px(0.))]];
                    window.with_clip_shape(triangle, false, |window| {
                        window.with_blur(BLURRED, |window| {
                            window.paint_quad(fill(rect(20., 20., 10., 10.), red()));
                        });
                        window.paint_quad(fill(rect(80., 20., 10., 10.), red()));
                    });
                });
                let grown = [px(2.), px(1.)];
                for (blur, x) in [(Blur::default(), 60.), (SOFTENED, 20.)] {
                    window.with_shape(grown, blur, |window, cutting| {
                        let quad = match cutting {
                            false => rect(x, 60., 10., 10.),
                            true => rect(x + 2., 62., 4., 4.),
                        };
                        window.paint_quad(fill(quad, red()));
                    });
                }
            },
        )
        .size_full()
    }
}

/// What's painted within a blur is drawn alone, neither clipped by the
/// content mask and clip shape the blur's painted within nor in them, and
/// laid over what's under it within them; what's painted after it is
/// clipped to them again. A shape is painted twice, the second time
/// cutting it out. The window says so: where each blur and shape is drawn,
/// grown by as far as it reaches, in pixels, how far a shape's grown, each
/// one's blur, and how many quads are drawn in each and cut each out. A
/// shape that isn't blurred isn't a blur.
#[crate::test]
fn whats_painted_within_blurs_and_shapes_is_drawn_alone_and_the_window_says_so(
    cx: &mut TestAppContext,
) {
    let window = cx.add_window(|_, _| Blurred);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2.);
        assert!(window.draws_shapes());
        let grown = [px(2.), px(1.)];
        // The blur reaches 6 device pixels across and 3 down, and the
        // shapes are grown by 4 and 2, then blurred by 4 and 1.
        let blurred = rect(17., 18.5, 16., 13.);
        let shape = rect(58., 59., 14., 12.);
        let softened = rect(16., 58.5, 18., 13.);
        assert_eq!(
            window.painted_blurs(),
            [(blurred, BLURRED, 1), (softened, SOFTENED, 1)]
        );
        assert_eq!(
            window.painted_shapes(),
            [
                (shape, grown, Blur::default(), 1, 1),
                (softened, grown, SOFTENED, 1, 1),
            ]
        );
        let scene = &window.rendered_frame.scene;
        let laid = &scene.blurs[0];
        assert_eq!(laid.content_mask.bounds, rect(0., 0., 100., 100.).scale(2.));
        assert_eq!(laid.clip_shape, 1);
        let viewport = Bounds::new(Point::default(), window.viewport_size()).scale(2.);
        let clipped: Vec<_> = (scene.quads.iter())
            .filter(|quad| quad.bounds.origin.y.0 == 40.)
            .map(|quad| {
                (
                    quad.bounds.origin.x.0,
                    quad.content_mask.bounds,
                    quad.clip_shape,
                )
            })
            .collect();
        let mask = rect(0., 0., 100., 100.).scale(2.);
        assert_eq!(clipped, [(40., viewport, 0), (160., mask, 1)]);
    });
}

/// A window that painted no blurs or shapes says it drew none.
#[crate::test]
fn a_window_that_painted_no_blurs_or_shapes_drew_none(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| crate::Empty);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert!(window.painted_blurs().is_empty());
        assert!(window.painted_shapes().is_empty());
    });
}
