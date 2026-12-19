//! Plays: glyphs and images a window paints through projections, and how
//! the window says it drew them.

use std::{cell::Cell, rc::Rc, sync::Arc};

use image::{Frame, Rgba, RgbaImage};

use super::*;
use crate::{
    Context, Corners, IntoElement, Render, RenderImage, Styled, TestAppContext, VisualTestContext,
    canvas,
};

/// Moves the plane 10 across and 5 down, W at least a half.
const MOVED: Projection = Projection {
    matrix: [[1., 0., 10.], [0., 1., 5.], [0., 0., 1.]],
    floor: 0.5,
    stretch: 1.,
};

/// Shrinks the plane the farther right it is, W at least a quarter.
const TILTED: Projection = Projection {
    matrix: [[1., 0., 0.], [0., 1., 0.], [0.01, 0., 1.]],
    floor: 0.25,
    stretch: 2.,
};

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// Paints an image through `MOVED`, one through `TILTED` within it, and
/// one after both, and keeps whether the window said it was projected
/// within each and after.
struct Projected {
    image: Arc<RenderImage>,
    projected: Rc<Cell<[bool; 3]>>,
}

impl Render for Projected {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (image, projected) = (self.image.clone(), self.projected.clone());
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let corners = Corners::default();
                let mut seen = [false; 3];
                window.with_projection(MOVED, |window| {
                    window
                        .paint_image(rect(0., 0., 10., 10.), corners, image.clone(), 0, false)
                        .unwrap();
                    window.with_projection(TILTED, |window| {
                        window
                            .paint_image(rect(20., 0., 10., 10.), corners, image.clone(), 0, false)
                            .unwrap();
                        seen[1] = window.projected();
                    });
                    seen[0] = window.projected();
                });
                window
                    .paint_image(rect(40., 0., 10., 10.), corners, image, 0, false)
                    .unwrap();
                seen[2] = window.projected();
                projected.set(seen);
            },
        )
        .size_full()
    }
}

/// What's painted through a projection is drawn through it, and within
/// another, through that one after it; what's painted after is drawn
/// through none. The window says so: each projection in pixels and its
/// floor, and each image in pixels with the projection it's drawn through.
#[crate::test]
fn whats_painted_through_projections_is_drawn_through_them_and_the_window_says_so(
    cx: &mut TestAppContext,
) {
    let red = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255]));
    let image = Arc::new(RenderImage::new([Frame::new(red)]));
    let projected = Rc::new(Cell::new([false; 3]));
    let window = cx.add_window(|_, _| Projected {
        image,
        projected: projected.clone(),
    });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    assert_eq!(projected.get(), [true, true, false]);
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2.);
        let both = MOVED.after(&TILTED);
        assert_eq!(
            window.painted_projections(),
            [(MOVED.matrix, 0.5), (both.matrix, 0.5)]
        );
        let mut sprites = window.painted_sprites();
        sprites.sort_by(|a, b| a.0.origin.x.0.total_cmp(&b.0.origin.x.0));
        assert_eq!(
            sprites,
            [
                (rect(0., 0., 10., 10.), Some(0)),
                (rect(20., 0., 10., 10.), Some(1)),
                (rect(40., 0., 10., 10.), None),
            ]
        );
        // In device pixels.
        let scene = &window.rendered_frame.scene;
        assert_eq!(scene.projections[1].rows[0][2], 20.);
        assert_eq!(scene.projections[1].rows[2][0], 0.005);
    });
}

/// A window that painted through no projection says it drew none, and no
/// sprites.
#[crate::test]
fn a_window_that_painted_through_no_projection_drew_none(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| crate::Empty);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert!(window.painted_projections().is_empty());
        assert!(window.painted_sprites().is_empty());
    });
}
