//! Plays: what a window paints clipped to shapes, and how the window says
//! it clipped them.

use std::sync::Arc;

use image::{Frame, Rgba, RgbaImage};

use super::*;
use crate::{
    Bounds, Context, Corners, IntoElement, Render, RenderImage, Styled, TestAppContext,
    VisualTestContext, canvas, fill, point, red, size,
};

fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(at(x, y), size(px(width), px(height)))
}

/// The edges of a triangle.
fn triangle(
    top: Point<Pixels>,
    left: Point<Pixels>,
    right: Point<Pixels>,
) -> Vec<[Point<Pixels>; 2]> {
    vec![[top, right], [right, left], [left, top]]
}

/// Paints a quad and an image within a triangle, a quad out of another
/// triangle within it, and a quad after both.
struct Clipped {
    image: Arc<RenderImage>,
}

impl Render for Clipped {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let image = self.image.clone();
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let outer = triangle(at(50., 0.), at(0., 100.), at(100., 100.));
                window.with_clip_shape(outer, false, |window| {
                    window.paint_quad(fill(rect(0., 0., 100., 100.), red()));
                    window
                        .paint_image(
                            rect(10., 10., 20., 20.),
                            Corners::default(),
                            image,
                            0,
                            false,
                        )
                        .unwrap();
                    let inner = triangle(at(50., 50.), at(40., 60.), at(60., 60.));
                    window.with_clip_shape(inner, true, |window| {
                        window.paint_quad(fill(rect(30., 30., 40., 40.), red()));
                    });
                });
                window.paint_quad(fill(rect(110., 0., 10., 10.), red()));
            },
        )
        .size_full()
    }
}

/// What's painted within a shape is clipped to it, and within another to
/// that one, which is within the first. The window says so: each shape's
/// edges, in pixels, but for the level one, whether it's inverse, how many
/// quads and images were clipped to it, and the one it's within. What's
/// painted after is clipped to none.
#[crate::test]
fn whats_painted_within_shapes_is_clipped_to_them_and_the_window_says_so(cx: &mut TestAppContext) {
    let red = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255]));
    let image = Arc::new(RenderImage::new([Frame::new(red)]));
    let window = cx.add_window(|_, _| Clipped { image });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2.);
        let level_left_out = |top, left, right| {
            let mut edges = triangle(top, left, right);
            edges.remove(1);
            edges
        };
        assert_eq!(
            window.painted_clip_shapes(),
            [
                (
                    level_left_out(at(50., 0.), at(0., 100.), at(100., 100.)),
                    false,
                    2,
                    None
                ),
                (
                    level_left_out(at(50., 50.), at(40., 60.), at(60., 60.)),
                    true,
                    1,
                    Some(0)
                ),
            ]
        );
        let scene = &window.rendered_frame.scene;
        let mut clipped: Vec<_> = (scene.quads.iter())
            .map(|quad| (quad.bounds.origin.x.0, quad.clip_shape))
            .collect();
        clipped.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(clipped, [(0., 1), (60., 2), (220., 0)]);
        assert_eq!(scene.polychrome_sprites[0].clip_shape, 1);
        // In device pixels.
        let top = scene.clip_edges[0].from;
        assert_eq!((top.x.0, top.y.0), (100., 0.));
    });
}

/// A window that painted within no shape says it drew none.
#[crate::test]
fn a_window_that_painted_within_no_shape_drew_none(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| crate::Empty);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| assert!(window.painted_clip_shapes().is_empty()));
}
