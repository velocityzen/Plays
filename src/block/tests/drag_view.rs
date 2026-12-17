//! Dragging the window by a block's header, as by its title bar: where the
//! header is at the window's top, or anywhere on it with no other block
//! showing, as by the picture. Its buttons, meanwhile.

use gpui::{
    Background, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    point, px,
};

use crate::block::Block;
use crate::player_window::PlayerWindowHandle;
#[cfg(target_os = "macos")]
use crate::settings::OverVideo;
use crate::testing::{self, double_click, drag_from, find, fixture, hold_from, hover};
use crate::ui::theme::layout::WINDOW_DRAG_HEIGHT;
use crate::ui::theme::overlay;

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
        .map(|block| {
            testing::view_of(window, block, cx).read_with(cx, |view, _| view.hooks.window_moves)
        })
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

/// Whether the header's button tagged `id` is drawn lit, as the mouse
/// over it lights it.
fn lit(cx: &mut VisualTestContext, id: &'static str) -> bool {
    let button = find(cx, id);
    let hover = Background::from(overlay::hover());
    cx.update(|window, _| {
        window
            .painted_quads()
            .iter()
            .any(|&(at, background)| background == hover && button.contains(&at.center()))
    })
}

#[gpui::test]
fn its_buttons_stay_unlit_while_its_header_drags_the_window(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"]);
    hover(&mut cx, "close");
    assert!(lit(&mut cx, "close"), "the mouse over it lights it");
    hover(&mut cx, "block-0");
    let (header, close) = (find(&mut cx, "block-header"), find(&mut cx, "close"));
    let x = find(&mut cx, "block-0").center().x;
    assert!(!lit(&mut cx, "close"));

    hold_from(&mut cx, point(x, header.bottom() - px(2.)), BY);
    assert_eq!(window_moves(window, &cx), [1]);
    // The system has the mouse, which seems to go over Close.
    cx.simulate_mouse_move(close.center(), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(!lit(&mut cx, "close"), "not while the window moves");

    cx.simulate_mouse_up(close.center(), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(lit(&mut cx, "close"), "once the button is up");
    assert_eq!(blocks(window, &cx).len(), 1, "and the block is still open");
}

/// Elsewhere the toolbar is the window's title bar, over its blocks.
#[cfg(target_os = "macos")]
#[gpui::test]
fn among_others_without_its_header_a_blocks_top_moves_the_window(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    // Two columns:
    // 0 1
    // 2
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv", "clip.mp4"]);
    let opened = blocks(window, &cx);
    for block in &opened {
        block.update(&mut cx, |block, cx| {
            block.set_over_video(OverVideo::NONE, cx)
        });
    }
    hover(&mut cx, "block-0");
    assert!(!testing::shows(&mut cx, "block-header"));
    let x = find(&mut cx, "block-0").center().x;

    drag_from(&mut cx, point(x, px(4.)), BY);
    assert_eq!(window_moves(window, &cx), [1, 0, 0], "under the title bar");
    drag_from(&mut cx, point(x, WINDOW_DRAG_HEIGHT), BY);
    assert_eq!(
        window_moves(window, &cx),
        [2, 0, 0],
        "as far down as a header"
    );
    drag_from(&mut cx, point(x, WINDOW_DRAG_HEIGHT + px(2.)), BY);
    assert_eq!(window_moves(window, &cx), [2, 0, 0], "lower, the picture's");

    // Its top is lower than a header at the window's top would go.
    hover(&mut cx, "block-2");
    let lower = find(&mut cx, "block-2");
    assert!(lower.top() > WINDOW_DRAG_HEIGHT, "{lower:?}");
    drag_from(&mut cx, point(lower.center().x, lower.top() + px(4.)), BY);
    assert_eq!(window_moves(window, &cx), [2, 0, 0], "a lower block's top");
    assert_eq!(blocks(window, &cx), opened, "no block moved");
}
