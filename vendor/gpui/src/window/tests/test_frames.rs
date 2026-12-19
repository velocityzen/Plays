//! Plays: a window's frames as tests read them: the quads and paths it
//! drew last, and what it asked to do next frame.

use super::*;
use crate::{
    Context, Empty, IntoElement, PathBuilder, Render, Styled, TestAppContext, VisualTestContext,
    blue, canvas, fill, green, red,
};
use std::{cell::RefCell, rc::Rc};

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// Paints a red quad and a green one, and a blue triangle 20 wide and 30
/// high.
struct Painted;

impl Render for Painted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            |_, (), window, _| {
                window.paint_quad(fill(rect(10., 20., 30., 40.), red()));
                window.paint_quad(fill(rect(50., 20., 10., 10.), green()));
                let mut triangle = PathBuilder::fill();
                triangle.move_to(point(px(5.), px(70.)));
                triangle.line_to(point(px(25.), px(70.)));
                triangle.line_to(point(px(5.), px(100.)));
                triangle.close();
                window.paint_path(triangle.build().unwrap(), blue());
            },
        )
        .size_full()
    }
}

/// Paints nothing.
struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// The quads a window drew last are given in pixels, each one's bounds
/// and background, in the order it drew them.
#[crate::test]
fn the_quads_drawn_are_given_in_pixels_with_their_backgrounds(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Painted);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2.);
        let quads = [
            (rect(10., 20., 30., 40.), red().into()),
            (rect(50., 20., 10., 10.), green().into()),
        ];
        assert_eq!(window.painted_quads(), quads);
    });
}

/// The paths a window drew last are given in pixels, each one's bounds
/// and color.
#[crate::test]
fn the_paths_drawn_are_given_in_pixels_with_their_colors(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Painted);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2.);
        let paths = [(rect(5., 70., 20., 30.), blue().into())];
        assert_eq!(window.painted_paths(), paths);
    });
}

/// A window that drew nothing gives no quads and no paths.
#[crate::test]
fn a_window_that_drew_nothing_gives_none(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Blank);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx.update(|window, _| {
        assert_eq!(window.painted_quads(), []);
        assert_eq!(window.painted_paths(), []);
    });
}

/// What a window asked to do next frame is done once, in the order it
/// asked, and says it asked. With nothing asked, nothing is done, and it
/// says so.
#[crate::test]
fn what_a_window_asked_to_do_next_frame_is_done_once(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Blank);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let done = Rc::new(RefCell::new(Vec::new()));
    cx.update(|window, cx| {
        assert!(!window.run_next_frame(cx));
        for asked in [1, 2] {
            let done = done.clone();
            window.on_next_frame(move |_, _| done.borrow_mut().push(asked));
        }
        assert!(window.run_next_frame(cx));
        assert_eq!(*done.borrow(), [1, 2]);
        assert!(!window.run_next_frame(cx));
        assert_eq!(*done.borrow(), [1, 2]);
    });
}
