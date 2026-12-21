//! Plays: holes painted in a window, as the window says it drew them, and,
//! on Metal, what they clear.

use super::*;
use crate::{ContentMask, Context, IntoElement, Render, TestAppContext, VisualTestContext, canvas};

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// Paints a hole 40 by 30 at 10 across and 20 down, its corners rounded
/// by 6, and one 20 square at 100 across and down, both in an element
/// faded to `opacity`, within what's 120 pixels square.
struct Holes {
    opacity: f32,
}

impl Render for Holes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let opacity = self.opacity;
        crate::Styled::size_full(canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                window.with_element_opacity(Some(opacity), |window| {
                    let mask = Some(ContentMask {
                        bounds: rect(0., 0., 120., 120.),
                    });
                    window.with_content_mask(mask, |window| {
                        window.paint_hole(rect(10., 20., 40., 30.), Corners::all(px(6.)));
                        window.paint_hole(rect(100., 100., 20., 20.), Corners::default());
                    })
                })
            },
        ))
    }
}

/// A window that drew `Holes` faded to `opacity`, at a scale of 2.
fn drawn(opacity: f32, cx: &mut TestAppContext) -> VisualTestContext {
    let window = cx.add_window(|_, _| Holes { opacity });
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx
}

/// Holes are drawn as they're painted, in device pixels, and the window
/// says where in pixels: each clears as much as its element is opaque,
/// rounded as it's painted, within what it's clipped to.
#[crate::test]
fn holes_are_drawn_as_painted_and_clear_as_much_as_their_element_is_opaque(
    cx: &mut TestAppContext,
) {
    let mut cx = drawn(0.5, cx);
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2.);
        assert_eq!(
            window.painted_holes(),
            [rect(10., 20., 40., 30.), rect(100., 100., 20., 20.)]
        );
        let holes = &window.rendered_frame.scene.holes;
        assert_eq!(holes[0].bounds, rect(10., 20., 40., 30.).scale(2.));
        assert_eq!(holes[0].corner_radii, Corners::all(px(6.)).scale(2.));
        assert_eq!(holes[1].corner_radii, Corners::default().scale(2.));
        for hole in holes {
            assert_eq!(hole.background.solid.a, 0.5);
            assert_eq!(hole.content_mask.bounds, rect(0., 0., 120., 120.).scale(2.));
        }
    });
}

/// A window with no holes painted says it drew none.
#[crate::test]
fn a_window_that_painted_no_holes_drew_none(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| crate::Empty);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| assert_eq!(window.painted_holes(), []));
}

/// On Metal, a hole clears what's drawn under it, rounded at its corners,
/// and leaves what's around it as drawn; one off screen clears nothing.
#[cfg(target_os = "macos")]
#[test]
fn a_hole_clears_whats_under_it_rounded_and_leaves_whats_around_it() {
    let (width, height) = (64, 32);
    let frame = crate::size(crate::DevicePixels(width), crate::DevicePixels(height));
    let red = [(
        rect(0., 0., 64., 32.),
        crate::Background::from(crate::red()),
    )];
    let at = |pixels: &[[f32; 4]], x: i32, y: i32| pixels[(y * width + x) as usize];
    let holed = crate::render_offscreen_holed(
        frame,
        &red,
        &[(rect(16., 8., 32., 16.), Corners::all(px(8.)))],
        &[],
        &[],
    );
    assert_eq!(at(&holed, 32, 16)[3], 0., "the middle is clear");
    assert_eq!(at(&holed, 16, 8)[3], 1., "the rounded corner isn't");
    assert_eq!(at(&holed, 4, 4), [1., 0., 0., 1.], "around is red");
    assert_eq!(at(&holed, 56, 28), [1., 0., 0., 1.], "around is red");
    let off_screen = crate::render_offscreen_holed(
        frame,
        &red,
        &[(rect(100., 40., 10., 10.), Corners::default())],
        &[],
        &[],
    );
    assert!(off_screen.iter().all(|pixel| *pixel == [1., 0., 0., 1.]));
}
