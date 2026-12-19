//! Plays: windows whose decorations the app draws, and what a window drew
//! of them, as the window says.

use super::*;
use crate::{
    BorderStyle, BoxShadow, Context, HitboxBehavior, IntoElement, Modifiers, Render, Styled,
    TestAppContext, VisualTestContext, blue, canvas, fill, green, quad, red,
};

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn corners(top_left: f32, top_right: f32, bottom_right: f32, bottom_left: f32) -> Corners<Pixels> {
    Corners {
        top_left: px(top_left),
        top_right: px(top_right),
        bottom_right: px(bottom_right),
        bottom_left: px(bottom_left),
    }
}

/// Paints nothing.
struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        canvas(|_, _, _| {}, |_, (), _, _| {}).size_full()
    }
}

/// A window keeps the radius its corners are rounded by, the last one
/// given, and has none till it's given one.
#[crate::test]
fn a_window_keeps_the_last_radius_its_corners_are_rounded_by(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Empty);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, _| {
        assert_eq!(window.client_corner_radius(), None);
        window.set_client_corner_radius(px(8.));
        assert_eq!(window.client_corner_radius(), Some(px(8.)));
        window.set_client_corner_radius(px(0.));
        assert_eq!(window.client_corner_radius(), Some(px(0.)));
    });
}

/// A pointing hand over the square at 0, 0, 10 wide, and a resizing
/// pointer over the one at 20, 0.
struct Pointers;

impl Render for Pointers {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        canvas(
            |_, window, _| {
                [rect(0., 0., 10., 10.), rect(20., 0., 10., 10.)]
                    .map(|bounds| window.insert_hitbox(bounds, HitboxBehavior::Normal))
            },
            |_, [hand, resize], window, _| {
                window.set_cursor_style(CursorStyle::PointingHand, &hand);
                window.set_cursor_style(CursorStyle::ResizeLeftRight, &resize);
            },
        )
        .size_full()
    }
}

/// The pointer's style is the one asked for where the mouse is, and none
/// where none is asked for.
#[crate::test]
fn the_pointers_style_is_the_one_asked_for_where_the_mouse_is(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Pointers);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    let styles = [
        (point(px(5.), px(5.)), Some(CursorStyle::PointingHand)),
        (point(px(25.), px(5.)), Some(CursorStyle::ResizeLeftRight)),
        (point(px(15.), px(5.)), None),
        (point(px(5.), px(15.)), None),
    ];
    for (at, style) in styles {
        cx.simulate_mouse_move(at, None, Modifiers::default());
        let hovered = cx.update(|window, _| window.hovered_cursor_style());
        assert_eq!(hovered, style, "at {at:?}");
    }
}

/// Paints a quad with a border of each width, red, with each corner
/// rounded, a quad with no border, and two shadows of a quad, one blue
/// and moved, one green and spread.
struct Decorations;

impl Render for Decorations {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            |_, (), window, _| {
                let widths = Edges {
                    top: px(1.),
                    right: px(2.),
                    bottom: px(3.),
                    left: px(4.),
                };
                let radii = corners(5., 6., 7., 8.);
                let solid = BorderStyle::Solid;
                window.paint_quad(quad(
                    rect(10., 20., 30., 40.),
                    radii,
                    blue(),
                    widths,
                    red(),
                    solid,
                ));
                window.paint_quad(fill(rect(50., 20., 10., 10.), green()));
                let shadows = [
                    BoxShadow {
                        color: blue(),
                        offset: point(px(1.), px(2.)),
                        blur_radius: px(3.),
                        spread_radius: px(0.),
                    },
                    BoxShadow {
                        color: green(),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(4.),
                    },
                ];
                window.paint_shadows(rect(70., 20., 10., 10.), corners(1., 2., 3., 4.), &shadows);
            },
        )
        .size_full()
    }
}

/// The borders a window drew are given in pixels, each quad's that has a
/// border: its bounds, its borders' widths, their color and its corners'
/// radii. A quad with no border has none.
#[crate::test]
fn the_borders_drawn_are_given_in_pixels_with_their_widths_color_and_corners(
    cx: &mut TestAppContext,
) {
    let window = cx.add_window(|_, _| Decorations);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2.);
        let widths = Edges {
            top: px(1.),
            right: px(2.),
            bottom: px(3.),
            left: px(4.),
        };
        let border = (
            rect(10., 20., 30., 40.),
            widths,
            red(),
            corners(5., 6., 7., 8.),
        );
        assert_eq!(window.painted_borders(), [border]);
    });
}

/// The shadows a window drew are given in pixels, each one's bounds,
/// moved and spread as it says, its corners' radii, its blur and its
/// color.
#[crate::test]
fn the_shadows_drawn_are_given_in_pixels_with_their_corners_blur_and_color(
    cx: &mut TestAppContext,
) {
    let window = cx.add_window(|_, _| Decorations);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2.);
        let radii = corners(1., 2., 3., 4.);
        let moved = (rect(71., 22., 10., 10.), radii, px(3.), blue());
        let spread = (rect(66., 16., 18., 18.), radii, px(0.), green());
        assert_eq!(window.painted_shadows(), [moved, spread]);
    });
}
