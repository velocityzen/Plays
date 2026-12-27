//! Dragging a block by its picture, as someone at the screen would: onto
//! the middle of another block or near its edge, in its window or another,
//! out of its window over none, into one of its own, or, with no other
//! block showing, the window with it; and an empty window, by anything but
//! its buttons and field.

use gpui::{
    Bounds, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
    size,
};
use serde_json::{Value, json};

use super::{lights_up, open, players};
use crate::player_window::arrangement::Side;
use crate::player_window::{PlayerWindow, PlayerWindowHandle, TOOLBAR};
use crate::screens::hooks::MouseAt;
use crate::testing::{
    self, click, double_click, drag, drag_by, drag_from, find, fixture, hold_from, shows,
    wait_until,
};
use ui::theme::layout::WINDOW_SIZE;

/// How many times each block's picture has moved the window.
fn window_moves(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<usize> {
    window
        .view()
        .read_with(cx, |view, cx| {
            view.grid
                .slots
                .iter()
                .map(|slot| slot.view.read(cx).hooks.window_moves)
                .collect()
        })
        .unwrap()
}

#[gpui::test]
fn a_block_dragged_onto_the_middle_of_another_swaps_places_with_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "clip.mp4"],
        true,
    );
    let blocks = |cx: &VisualTestContext| -> Vec<_> {
        players(window, cx)
            .iter()
            .map(|&(block, ..)| block)
            .collect()
    };
    let [a, b, c] = blocks(&cx)[..] else {
        panic!("three blocks");
    };

    drag(&mut cx, "block-0", "block-2");
    assert_eq!(blocks(&cx), [c, b, a], "each in the other's place");
    let (active, maximized) = window
        .read_with(&cx, |player_window, _| {
            let active = player_window.active_block().map(|view| view.entity_id());
            (active, player_window.maximized())
        })
        .unwrap();
    assert_eq!(active, Some(a), "the block dragged is the one in front");
    assert_eq!(maximized, None, "a drag is no double click");
    assert!(
        players(window, &cx).iter().all(|&(_, playing, _)| playing),
        "dragging mustn't pause"
    );

    drag(&mut cx, "block-2", "block-1");
    assert_eq!(blocks(&cx), [c, a, b]);

    // Let go over itself, it stays.
    drag_by(&mut cx, "block-0", point(px(20.), px(20.)));
    assert_eq!(blocks(&cx), [c, a, b]);
    assert_eq!(
        window_moves(window, &cx),
        [0, 0, 0],
        "blocks, not the window"
    );
}

/// The API's names for `window`'s blocks, in order.
fn names(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<String> {
    window
        .read_with(cx, |player_window, cx| {
            let blocks = player_window.blocks().iter();
            blocks
                .map(|block| block.read(cx).id().to_string())
                .collect()
        })
        .unwrap()
}

/// How `window`'s blocks were arranged, as `window.inspect` says.
fn arranged(window: PlayerWindowHandle, cx: &VisualTestContext) -> Value {
    window
        .read_with(cx, |player_window, cx| {
            json!(player_window.arranged_told(cx))
        })
        .unwrap()
}

/// Whether `a` and `b` are where each other are, give or take a pixel.
fn about(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(1.);
    near(a.left(), b.left())
        && near(a.top(), b.top())
        && near(a.right(), b.right())
        && near(a.bottom(), b.bottom())
}

/// Where in `cell` a block dropped `side` of it goes, lit: its half on
/// that side, or all of it.
fn lit(cell: Bounds<Pixels>, side: Option<Side>) -> Bounds<Pixels> {
    let half = size(cell.size.width / 2., cell.size.height / 2.);
    let (origin, size) = match side {
        Some(Side::Left) => (cell.origin, size(half.width, cell.size.height)),
        Some(Side::Right) => (
            point(cell.left() + half.width, cell.top()),
            size(half.width, cell.size.height),
        ),
        Some(Side::Above) => (cell.origin, size(cell.size.width, half.height)),
        Some(Side::Below) => (
            point(cell.left(), cell.top() + half.height),
            size(cell.size.width, half.height),
        ),
        None => (cell.origin, cell.size),
    };
    Bounds::new(origin, size)
}

/// A point just inside `cell` on `side`, level with its middle; its middle
/// for none.
fn near(cell: Bounds<Pixels>, side: Option<Side>) -> Point<Pixels> {
    let inset = px(4.);
    let center = cell.center();
    match side {
        Some(Side::Left) => point(cell.left() + inset, center.y),
        Some(Side::Right) => point(cell.right() - inset, center.y),
        Some(Side::Above) => point(center.x, cell.top() + inset),
        Some(Side::Below) => point(center.x, cell.bottom() - inset),
        None => center,
    }
}

/// A block dragged shows what it's called by the pointer while it's
/// held, and not once it's let go of.
#[gpui::test]
fn a_block_dragged_shows_its_title_by_the_pointer_while_held(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], true);
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[1].clone()
        })
        .unwrap();
    let title = block.read_with(&cx, |block, _| block.header_title());
    let drawn = |cx: &mut VisualTestContext| {
        (testing::painted(cx).iter())
            .filter(|(text, _)| *text == title)
            .count()
    };
    let from = find(&mut cx, "block-1").center();
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.run_until_parked();
    let before = drawn(&mut cx);

    let at = hold_from(&mut cx, from, point(px(-30.), px(-30.)));
    assert_eq!(drawn(&mut cx), before + 1, "by the pointer");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(drawn(&mut cx), before, "gone once let go of");
}

#[gpui::test]
fn a_block_dragged_near_the_edge_of_another_goes_on_that_side_lit_while_held(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], true);
    let [a, b] = &names(window, &cx)[..] else {
        panic!("two blocks");
    };
    let onto = find(&mut cx, "block-0");
    let from = find(&mut cx, "block-1").center();
    let sides = [
        Some(Side::Left),
        Some(Side::Right),
        Some(Side::Above),
        Some(Side::Below),
        None,
    ];

    hold_from(&mut cx, from, near(onto, sides[0]) - from);
    for side in sides {
        cx.simulate_mouse_move(near(onto, side), MouseButton::Left, Modifiers::none());
        let zone = find(&mut cx, "drop-zone");
        assert!(
            about(zone, lit(onto, side)),
            "{side:?}: {zone:?} in {onto:?}"
        );
    }
    cx.simulate_mouse_move(from, MouseButton::Left, Modifiers::none());
    assert!(!shows(&mut cx, "drop-zone"), "not over itself");
    cx.simulate_mouse_up(from, MouseButton::Left, Modifiers::none());
    assert_eq!(
        arranged(window, &cx),
        Value::Null,
        "let go over itself, it stays"
    );

    let below = near(onto, Some(Side::Below));
    drag_from(&mut cx, from, below - from);
    assert_eq!(arranged(window, &cx), json!({"column": [a, b]}));
    assert!(!shows(&mut cx, "drop-zone"), "not once let go");
    let to_the_left = near(find(&mut cx, "block-0"), Some(Side::Left));
    let from = find(&mut cx, "block-1").center();
    drag_from(&mut cx, from, to_the_left - from);
    assert_eq!(arranged(window, &cx), json!({"row": [b, a]}));
    assert_eq!(names(window, &cx), [b.clone(), a.clone()]);
    assert!(
        players(window, &cx).iter().all(|&(_, playing, _)| playing),
        "dragging mustn't pause"
    );
}

#[gpui::test]
fn a_block_dragged_over_another_window_goes_where_it_shows_there(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    open(
        first,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "clip-subs.mkv"],
        true,
    );
    let first_bounds = cx.update(|window, _| window.bounds());
    // Beside it, and another beside that, empty.
    let beside = |left: Pixels| Bounds::new(point(left, first_bounds.top()), WINDOW_SIZE);
    let second = cx
        .update(|_, cx| {
            PlayerWindow::open_window_at(None, beside(first_bounds.right() + px(40.)), cx)
        })
        .unwrap();
    let mut second_cx = VisualTestContext::from_window(second.into(), &cx);
    open(second, &mut second_cx, &["tone.m4a"], true);
    let second_bounds = second_cx.update(|window, _| window.bounds());
    let third = cx
        .update(|_, cx| {
            PlayerWindow::open_window_at(None, beside(second_bounds.right() + px(40.)), cx)
        })
        .unwrap();
    let mut third_cx = VisualTestContext::from_window(third.into(), &cx);
    third_cx.run_until_parked();
    // On another screen, where the second is on this one, in front: each
    // window's place is as its own screen has it, so it's no other window
    // here.
    let elsewhere = cx.add_display(size(px(2560.), px(1440.)));
    let far = cx
        .update(|_, cx| PlayerWindow::open_window_at(Some(elsewhere), second_bounds, cx))
        .unwrap();
    let mut far_cx = VisualTestContext::from_window(far.into(), &cx);
    far_cx.update(|window, _| window.activate_window());
    far_cx.run_until_parked();
    assert_eq!(far_cx.update(|window, _| window.bounds()), second_bounds);
    let third_origin = third_cx.update(|window, _| window.bounds().origin);
    let [a, b, d] = &names(first, &cx)[..] else {
        panic!("three blocks");
    };
    let c = names(second, &cx)[0].clone();
    // Where `at` in the window `origin` is, in the first window.
    let from_first = |origin: Point<Pixels>, at: Point<Pixels>| origin + at - first_bounds.origin;

    // Near the right edge of the block there.
    let onto = find(&mut second_cx, "block-0");
    let from = find(&mut cx, "block-0").center();
    let to = from_first(second_bounds.origin, near(onto, Some(Side::Right)));
    let at = hold_from(&mut cx, from, to - from);
    let zone = find(&mut second_cx, "drop-zone");
    assert!(
        about(zone, lit(onto, Some(Side::Right))),
        "{zone:?} in {onto:?}"
    );
    assert!(!shows(&mut cx, "drop-zone"), "lit where it goes alone");
    assert!(!lights_up(&mut far_cx), "not on another screen");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(names(second, &cx), [c.clone(), a.clone()]);
    assert_eq!(arranged(second, &cx), json!({"row": [c, a]}));
    assert_eq!(names(first, &cx), [b.clone(), d.clone()]);
    assert!(!shows(&mut second_cx, "drop-zone"), "not once let go");
    assert!(
        players(second, &cx).iter().all(|&(_, playing, _)| playing),
        "it plays on there"
    );

    // Onto the middle of one there, they swap places.
    let onto = find(&mut second_cx, "block-0");
    let from = find(&mut cx, "block-0").center();
    let to = from_first(second_bounds.origin, onto.center());
    drag_from(&mut cx, from, to - from);
    cx.run_until_parked();
    assert_eq!(names(second, &cx), [b.clone(), a.clone()]);
    assert_eq!(names(first, &cx), [c.clone(), d.clone()]);

    // Into an empty window, which glows as files dragged over it do.
    let from = find(&mut cx, "block-1").center();
    let to = from_first(third_origin, point(px(100.), px(100.)));
    let at = hold_from(&mut cx, from, to - from);
    assert!(lights_up(&mut third_cx), "the empty window glows");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(names(third, &cx), [d.as_str()]);
    assert_eq!(names(first, &cx), [c.as_str()]);
    assert!(!lights_up(&mut third_cx), "and stops once let go");

    // Alone, a block drags its window, not itself into another.
    let from = find(&mut cx, "block-0").center();
    let to = from_first(
        second_bounds.origin,
        find(&mut second_cx, "block-0").center(),
    );
    drag_from(&mut cx, from, to - from);
    cx.run_until_parked();
    assert_eq!(names(first, &cx), [c]);
    assert_eq!(names(second, &cx), [b.clone(), a.clone()]);
    assert_eq!(window_moves(first, &cx), [1]);
}

#[gpui::test]
fn a_block_let_go_out_of_its_window_over_no_other_moves_into_one_of_its_own_there(
    cx: &mut TestAppContext,
) {
    let (first, mut cx) = testing::start(cx);
    open(
        first,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "clip-subs.mkv", "clip.mp4"],
        true,
    );
    // Near the screen's top left, with room to its right.
    let origin = point(px(40.), px(60.));
    cx.update(|window, _| window.set_frame(Bounds::new(origin, WINDOW_SIZE)));
    let (here, room) = cx.update(|window, cx| {
        let screen = window.display(cx).unwrap();
        (screen.id(), screen.bounds())
    });
    // The system says the mouse is on another screen, which it is only
    // when let go off this one.
    let elsewhere = cx.add_display(size(px(2560.), px(1440.)));
    let mouse = point(px(300.), px(200.));
    cx.update(|_, cx| cx.set_global(MouseAt(elsewhere.into(), mouse)));
    let [a, b, c, d] = &names(first, &cx)[..] else {
        panic!("four blocks");
    };
    let others = |cx: &mut VisualTestContext| -> Vec<PlayerWindowHandle> {
        let windows = cx.windows().into_iter().filter_map(PlayerWindowHandle::of);
        windows.filter(|&window| window != first).collect()
    };
    let new = |cx: &mut VisualTestContext, old: &[PlayerWindowHandle]| {
        let new: Vec<_> = (others(cx).into_iter())
            .filter(|window| !old.contains(window))
            .collect();
        let [new] = new[..] else {
            panic!("a window of its own: {new:?}");
        };
        new
    };
    let bounds = |window: PlayerWindowHandle, cx: &mut VisualTestContext| {
        window
            .update(cx, |_, window, cx| {
                (window.display(cx).unwrap().id(), window.bounds())
            })
            .unwrap()
    };

    // Over its own window's toolbar, where it has one, it stays.
    if TOOLBAR {
        let from = find(&mut cx, "block-1").center();
        let to = find(&mut cx, "drag-area").center();
        drag_from(&mut cx, from, to - from);
        cx.run_until_parked();
        assert_eq!(others(&mut cx), []);
        assert_eq!(names(first, &cx), [a.as_str(), b, c, d]);
    }

    // Where on the screen each is let go.
    let to = point(px(1600.), px(540.));
    let from = find(&mut cx, "block-1").center();
    let at = hold_from(&mut cx, from, to - origin - from);
    assert!(!shows(&mut cx, "drop-zone"), "nothing lit");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let own = new(&mut cx, &[]);
    assert_eq!(names(own, &cx), [b.as_str()]);
    assert_eq!(names(first, &cx), [a.as_str(), c, d]);
    assert!(
        players(own, &cx).iter().all(|&(_, playing, _)| playing),
        "it plays on there"
    );
    let (screen, own_bounds) = bounds(own, &mut cx);
    assert_eq!(screen, here, "where it's let go, not the mouse");
    assert_eq!(own_bounds.center(), to, "{own_bounds:?}, where let go");

    // At the screen's corner, on it.
    let to = room.bottom_right() - point(px(4.), px(4.));
    let from = find(&mut cx, "block-1").center();
    drag_from(&mut cx, from, to - origin - from);
    cx.run_until_parked();
    let corner = new(&mut cx, &[own]);
    assert_eq!(names(corner, &cx), [c.as_str()]);
    let (screen, corner_bounds) = bounds(corner, &mut cx);
    assert_eq!(screen, here);
    assert_eq!(
        corner_bounds.bottom_right(),
        room.bottom_right(),
        "{corner_bounds:?}"
    );

    // Off it, on the screen with the mouse, there.
    let to = point(room.right() + px(200.), px(400.));
    let from = find(&mut cx, "block-1").center();
    drag_from(&mut cx, from, to - origin - from);
    cx.run_until_parked();
    let there = new(&mut cx, &[own, corner]);
    assert_eq!(names(there, &cx), [d.as_str()]);
    assert_eq!(names(first, &cx), [a.as_str()]);
    let (screen, there_bounds) = bounds(there, &mut cx);
    assert_eq!(screen, elsewhere);
    assert_eq!(there_bounds.center(), mouse, "{there_bounds:?}");
}

#[gpui::test]
fn with_no_other_block_showing_the_picture_drags_the_window(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let by = point(px(40.), px(30.));

    drag_by(&mut cx, "block-0", by);
    assert_eq!(window_moves(window, &cx), [1]);
    drag_by(&mut cx, "block-0", point(px(1.), px(1.)));
    assert_eq!(window_moves(window, &cx), [1], "a press that barely moves");

    // Full screen, the window stays put.
    cx.update(|window, _| window.toggle_fullscreen());
    drag_by(&mut cx, "block-0", by);
    assert_eq!(window_moves(window, &cx), [1]);
    cx.update(|window, _| window.toggle_fullscreen());

    // Maximized, among others hidden.
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip-ip.mkv")], cx);
        })
        .unwrap();
    wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks().len() == 2
                    && player_window.blocks()[1].read(cx).player().is_known()
            })
            .unwrap()
    });
    double_click(&mut cx, "block-1");
    assert!(!shows(&mut cx, "block-0"));
    drag_by(&mut cx, "block-1", by);
    assert_eq!(window_moves(window, &cx), [1, 1]);
    assert_eq!(players(window, &cx).len(), 2, "no block moved");
}

#[gpui::test]
fn an_empty_window_drags_by_anything_but_what_is_in_its_ring(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let moves = |cx: &VisualTestContext| {
        window
            .view()
            .read_with(cx, |view, _| view.hooks.window_moves)
            .unwrap()
    };
    let corner = find(&mut cx, "empty").origin + point(px(20.), px(20.));
    // Down, off the buttons, so letting go there clicks none.
    let by = point(px(0.), px(80.));

    drag_from(&mut cx, corner, by);
    assert_eq!(moves(&cx), 1);
    drag_from(&mut cx, corner, point(px(1.), px(1.)));
    assert_eq!(moves(&cx), 1, "a press that barely moves");

    // A press let go, then one on a button where the mouse already was:
    // the first is forgotten.
    cx.simulate_click(corner, Modifiers::none());
    let button = find(&mut cx, "open-empty").center();
    cx.simulate_mouse_down(button, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(button + by, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(button + by, MouseButton::Left, Modifiers::none());
    assert_eq!(moves(&cx), 1, "not by a press let go");
    // Let go where the window didn't hear of it, then moved.
    cx.simulate_mouse_down(corner, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(corner + by, None, Modifiers::none());
    assert_eq!(moves(&cx), 1, "not with the button up");

    // On a button, or in the URL field, a press is theirs.
    drag_by(&mut cx, "open-empty", by);
    assert_eq!(moves(&cx), 1, "not by a button");
    click(&mut cx, "open-url-empty");
    assert!(shows(&mut cx, "text-input"), "Open URL is up");
    drag_by(&mut cx, "text-input", point(px(60.), px(0.)));
    assert_eq!(moves(&cx), 1, "not by the field, where it selects");
    testing::press(&mut cx, "escape");

    // Full screen, the window stays put.
    cx.update(|window, _| window.toggle_fullscreen());
    drag_from(&mut cx, corner, by);
    assert_eq!(moves(&cx), 1);
    cx.update(|window, _| window.toggle_fullscreen());
    let corner = find(&mut cx, "empty").origin + point(px(20.), px(20.));
    drag_from(&mut cx, corner, by);
    assert_eq!(moves(&cx), 2, "and out of it, again");
}
