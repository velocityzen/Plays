//! Dragging the window by a block's header, as by its title bar: where the
//! header is at the window's top, or anywhere on it with no other block
//! showing, as by the picture.

use gpui::{Entity, Pixels, Point, TestAppContext, VisualTestContext, point, px};

use crate::block::Block;
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, double_click, drag_from, find, fixture, hover};
use crate::ui::theme::layout::WINDOW_DRAG_HEIGHT;

/// Far further than a click goes, and along the header, which only hears
/// of the mouse moving while it's over it.
const BY: Point<Pixels> = point(px(40.), px(0.));

/// Open `files` into `window` beside its blocks, and wait till all play.
fn open(window: PlayerWindowHandle, cx: &mut VisualTestContext, files: &[&str]) {
    let count = blocks(window, cx).len() + files.len();
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(cx, |cx| testing::all_started(window, count, cx));
}

fn blocks(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<Entity<Block>> {
    window
        .read_with(cx, |player_window, _| player_window.players())
        .unwrap()
}

/// How many times each of `window`'s blocks has moved it.
fn window_moves(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<usize> {
    blocks(window, cx)
        .iter()
        .map(|block| testing::view_of(window, block, cx).read_with(cx, |view, _| view.window_moves))
        .collect()
}

/// Elsewhere the toolbar is the window's title bar, over its blocks.
#[cfg(target_os = "macos")]
#[gpui::test]
fn among_others_a_header_moves_the_window_from_its_top_down_past_its_buttons(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"]);
    let opened = blocks(window, &cx);
    hover(&mut cx, "block-0");
    let (header, close) = (find(&mut cx, "block-header"), find(&mut cx, "close"));
    assert_eq!(
        close.bottom() + close.top(),
        WINDOW_DRAG_HEIGHT,
        "as far below the buttons as they are below the top"
    );
    // On the names, off the buttons.
    let x = find(&mut cx, "block-0").center().x;

    drag_from(&mut cx, point(x, px(4.)), BY);
    assert_eq!(window_moves(window, &cx), [1, 0], "under the title bar");
    drag_from(&mut cx, point(x, WINDOW_DRAG_HEIGHT), BY);
    assert_eq!(window_moves(window, &cx), [2, 0], "past the buttons");
    drag_from(&mut cx, point(x, WINDOW_DRAG_HEIGHT), point(px(1.), px(1.)));
    assert_eq!(
        window_moves(window, &cx),
        [2, 0],
        "a press that barely moves"
    );

    // Lower, on the header still, a press is the header's: neither the
    // window's nor the picture's, to drag the block.
    let lower = point(x, WINDOW_DRAG_HEIGHT + px(2.));
    assert!(lower.y < header.bottom(), "{header:?}");
    drag_from(&mut cx, lower, BY);
    assert_eq!(window_moves(window, &cx), [2, 0]);
    assert_eq!(blocks(window, &cx), opened, "no block moved");

    // Full screen, the window stays put.
    cx.update(|window, _| window.toggle_fullscreen());
    hover(&mut cx, "block-0");
    drag_from(&mut cx, point(x, px(20.)), BY);
    assert_eq!(window_moves(window, &cx), [2, 0]);
}

#[gpui::test]
fn alone_or_maximized_its_whole_header_moves_the_window_not_in_full_screen(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"]);
    hover(&mut cx, "block-0");
    let header = find(&mut cx, "block-header");
    let x = find(&mut cx, "block-0").center().x;
    let low = point(x, header.bottom() - px(2.));
    assert!(low.y > WINDOW_DRAG_HEIGHT, "{header:?}");

    drag_from(&mut cx, low, BY);
    assert_eq!(window_moves(window, &cx), [1]);
    drag_from(&mut cx, low, point(px(1.), px(1.)));
    assert_eq!(window_moves(window, &cx), [1], "a press that barely moves");

    cx.update(|window, _| window.toggle_fullscreen());
    hover(&mut cx, "block-0");
    let header = find(&mut cx, "block-header");
    drag_from(&mut cx, point(x, header.bottom() - px(2.)), BY);
    assert_eq!(window_moves(window, &cx), [1], "not in full screen");
    cx.update(|window, _| window.toggle_fullscreen());

    // Maximized, among others hidden.
    open(window, &mut cx, &["clip-ip.mkv"]);
    double_click(&mut cx, "block-1");
    hover(&mut cx, "block-1");
    let header = find(&mut cx, "block-header");
    drag_from(&mut cx, point(x, header.bottom() - px(2.)), BY);
    assert_eq!(window_moves(window, &cx), [1, 1]);
}
