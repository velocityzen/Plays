use gpui::{
    Entity, EntityId, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};

use super::*;
use crate::api::{self, Invocation};
use crate::block::Block;
use crate::player_window::tests::{next_frame, open, run_on_block, settle};
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::testing::{
    self, click, double_click, drag_by, drag_from, find, hold_from, hover, shows, view_of,
};
use ui::theme::layout::WINDOW_SIZE;

/// What the mouse is held with to dock a block.
fn alt() -> Modifiers {
    Modifiers {
        alt: true,
        ..Modifiers::none()
    }
}

fn blocks(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<Entity<Block>> {
    window
        .read_with(cx, |player_window, _| player_window.blocks().to_vec())
        .unwrap()
}

/// `window`'s blocks that float, the lowest first, and where each is.
fn floating(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<(EntityId, Frame)> {
    window
        .read_with(cx, |player_window, _| {
            (player_window.floating().iter())
                .map(|float| (float.id, float.frame))
                .collect()
        })
        .unwrap()
}

/// How the blocks in the grid were arranged by hand, as told.
fn arranged(window: PlayerWindowHandle, cx: &VisualTestContext) -> serde_json::Value {
    window
        .read_with(cx, |player_window, cx| {
            player_window.arranged_told(cx).into()
        })
        .unwrap()
}

/// The API's name for `block`.
fn name(block: &Entity<Block>, cx: &VisualTestContext) -> String {
    block.read_with(cx, |block, _| block.id().to_string())
}

/// Float `block` with its left and top `x` and `y` percent of the way
/// across and down, a quarter of the window wide.
fn float(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
    block: &Entity<Block>,
    (x, y): (f64, f64),
) {
    window
        .update(cx, |player_window, _, cx| {
            let set = |frame: &mut Frame| {
                (frame.x, frame.y, frame.width) = (x, y, 25.);
            };
            assert!(player_window.float_block(block.entity_id(), set, cx));
        })
        .unwrap();
    cx.run_until_parked();
}

/// A window with one block, and another that floats in its middle:
/// "block-0" and "block-1".
fn one_over_another(
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, VisualTestContext, [Entity<Block>; 2]) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], true);
    let both: [Entity<Block>; 2] = blocks(window, &cx).try_into().expect("two blocks");
    float(window, &mut cx, &both[1], (50., 50.));
    (window, cx, both)
}

/// Whether `a` and `b` are where each other are, give or take a point.
#[track_caller]
fn assert_about(a: Bounds<Pixels>, b: Bounds<Pixels>) {
    let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(1.);
    assert!(
        near(a.left(), b.left())
            && near(a.top(), b.top())
            && near(a.right(), b.right())
            && near(a.bottom(), b.bottom()),
        "{a:?}, not {b:?}"
    );
}

#[gpui::test]
fn one_shows_over_the_others_where_its_frame_says(cx: &mut TestAppContext) {
    let (window, mut cx, [_, over]) = one_over_another(cx);
    float(window, &mut cx, &over, (100., 100.));
    for room in [WINDOW_SIZE, size(px(1600.), px(800.))] {
        cx.simulate_resize(room);
        cx.run_until_parked();
        let under = find(&mut cx, "block-0");
        assert_eq!(under.size.width, room.width, "all the room");
        let over = find(&mut cx, "block-1");
        assert_eq!(over.bottom_right(), under.bottom_right(), "in its corner");
        let wide = under.size.width / 4.;
        assert!((over.size.width - wide).abs() <= px(1.), "{over:?}");
        // As its picture is, 4:3.
        let high = over.size.width * 3. / 4.;
        assert!((over.size.height - high).abs() <= px(1.), "{over:?}");
    }
}

/// The mouse over one that floats is over it alone.
#[gpui::test]
fn the_mouse_reaches_the_highest_block_under_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "clip-subs.mkv"],
        true,
    );
    let [under, low, high] = &blocks(window, &cx)[..] else {
        panic!("three blocks");
    };
    // The one over the right half of the other.
    float(window, &mut cx, low, (40., 50.));
    float(window, &mut cx, high, (60., 50.));
    let front = |cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| player_window.active_block())
            .unwrap()
    };
    let order = |cx: &VisualTestContext| -> Vec<EntityId> {
        floating(window, cx).iter().map(|&(id, _)| id).collect()
    };
    // Each by the number it had: the last to float is the second still.
    let (a, b) = (find(&mut cx, "block-2"), find(&mut cx, "block-1"));
    assert!(a.left() < b.left() && b.left() < a.right(), "{a:?}, {b:?}");
    let both = point((b.left() + a.right()) / 2., a.center().y);
    let low_alone = point((a.left() + b.left()) / 2., a.center().y);

    cx.simulate_click(both, Modifiers::none());
    assert_eq!(front(&cx).as_ref(), Some(high));
    assert_eq!(order(&cx), [low.entity_id(), high.entity_id()]);
    // Clicked where it shows, the lower one comes over the other.
    cx.simulate_mouse_move(low_alone, None, Modifiers::none());
    assert_eq!(
        order(&cx),
        [low.entity_id(), high.entity_id()],
        "not as the mouse goes over it"
    );
    cx.simulate_click(low_alone, Modifiers::none());
    assert_eq!(front(&cx).as_ref(), Some(low));
    assert_eq!(order(&cx), [high.entity_id(), low.entity_id()]);
    cx.simulate_click(both, Modifiers::none());
    assert_eq!(front(&cx).as_ref(), Some(low), "over the other there now");
    // Beside them both, the one under.
    let beside = find(&mut cx, "block-0").origin + point(px(30.), px(60.));
    cx.simulate_mouse_move(beside, None, Modifiers::none());
    cx.simulate_click(beside, Modifiers::none());
    assert_eq!(front(&cx).as_ref(), Some(under));
}

#[gpui::test]
fn dragged_by_its_picture_one_moves_about_the_window(cx: &mut TestAppContext) {
    let (window, mut cx, [_, over]) = one_over_another(cx);
    let was = find(&mut cx, "block-1");
    let by = point(px(-60.), px(40.));
    let before = floating(window, &cx);

    let at = hold_from(&mut cx, was.center(), by);
    let to = Bounds::new(was.origin + by, was.size);
    assert_about(find(&mut cx, "block-1"), to);
    assert!(
        !shows(&mut cx, "drop-zone"),
        "it goes on no side of another"
    );
    assert_eq!(floating(window, &cx), before, "told once let go");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_about(find(&mut cx, "block-1"), to);
    let after = floating(window, &cx);
    assert!(after[0].1.x < before[0].1.x && after[0].1.y > before[0].1.y);
    assert_eq!(after[0].1.width, before[0].1.width);
    assert!(
        over.read_with(&cx, |block, _| block.player().is_playing()),
        "dragging mustn't pause"
    );

    // As far as the window goes, wherever the mouse does in it.
    let from = find(&mut cx, "block-1");
    let corner = find(&mut cx, "block-0").origin;
    let press = from.origin + point(px(40.), px(60.));
    let to = corner + point(px(2.), px(50.));
    drag_from(&mut cx, press, to - press);
    cx.run_until_parked();
    let after = find(&mut cx, "block-1");
    assert_eq!(after.left(), corner.x);
    assert_eq!((after.size, floating(window, &cx)[0].1.x), (from.size, 0.));
}

/// By its header too, which moves the window with any other block; and by
/// a button in it, not at all.
#[gpui::test]
fn dragged_by_its_header_one_moves_about_the_window(cx: &mut TestAppContext) {
    let (window, mut cx, [_, over]) = one_over_another(cx);
    let moves = |cx: &mut VisualTestContext| {
        view_of(window, &over, cx).read_with(cx, |view, _| view.hooks.window_moves)
    };
    // At the top, where the window's title bar is.
    float(window, &mut cx, &over, (50., 0.));
    hover(&mut cx, "block-1");
    let was = find(&mut cx, "block-1");
    let by = point(px(50.), px(30.));
    drag_from(
        &mut cx,
        was.origin + point(was.size.width / 2., px(10.)),
        by,
    );
    cx.run_until_parked();
    let now = find(&mut cx, "block-1");
    assert_about(now, Bounds::new(was.origin + by, was.size));
    assert_eq!(moves(&mut cx), 0, "not the window");

    hover(&mut cx, "block-1");
    let close = now.top_right() + point(px(-18.), px(18.));
    let at = hold_from(&mut cx, close, by);
    assert_about(find(&mut cx, "block-1"), now);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(blocks(window, &cx).len(), 2, "nor closed");
    assert_about(find(&mut cx, "block-1"), now);
}

#[gpui::test]
fn dragged_by_an_edge_one_is_resized(cx: &mut TestAppContext) {
    let (window, mut cx, [_, over]) = one_over_another(cx);
    let was = find(&mut cx, "block-1");
    let before = floating(window, &cx);

    // By a corner, its shape stays, as its far corner does.
    let corner = find_edge(&mut cx, "float-resize-top-left");
    let at = hold_from(&mut cx, corner, point(px(-40.), px(-30.)));
    let bigger = Bounds::from_corners(was.origin - point(px(40.), px(30.)), was.bottom_right());
    assert_about(find(&mut cx, "block-1"), bigger);
    assert_eq!(floating(window, &cx), before, "told once let go");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_about(find(&mut cx, "block-1"), bigger);
    assert!(floating(window, &cx)[0].1.width > before[0].1.width);

    // Told how high to be, a side moves alone.
    window
        .update(&mut cx, |player_window, _, cx| {
            let set = |frame: &mut Frame| frame.height = Some(40.);
            player_window.float_block(over.entity_id(), set, cx);
        })
        .unwrap();
    cx.run_until_parked();
    let was = find(&mut cx, "block-1");
    let right = find_edge(&mut cx, "float-resize-right");
    drag_from(&mut cx, right, point(px(30.), px(20.)));
    cx.run_until_parked();
    let now = find(&mut cx, "block-1");
    let wider = Bounds::new(was.origin, was.size + size(px(30.), px(0.)));
    assert_about(now, wider);

    // The next edge pressed starts from there; one pressed and let go does
    // nothing.
    let bottom = find_edge(&mut cx, "float-resize-bottom");
    drag_from(&mut cx, bottom, point(px(0.), px(20.)));
    cx.run_until_parked();
    let taller = Bounds::new(now.origin, now.size + size(px(0.), px(20.)));
    assert_about(find(&mut cx, "block-1"), taller);
    let still = floating(window, &cx);
    let bottom = find_edge(&mut cx, "float-resize-bottom");
    cx.simulate_click(bottom, Modifiers::none());
    assert_eq!(floating(window, &cx), still);
    // Nor does its picture hear of it.
    double_click(&mut cx, "float-resize-bottom");
    cx.run_until_parked();
    assert!(shows(&mut cx, "block-0"), "none fills the window");
}

/// A point on the edge or the corner tagged `selector`.
fn find_edge(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    find(cx, selector).center()
}

/// With ⌥ held, one goes back where it was, and where it goes in the grid
/// shows; let go of, it moves again.
#[gpui::test]
fn with_alt_held_one_is_dropped_beside_another(cx: &mut TestAppContext) {
    let (window, mut cx, [under, over]) = one_over_another(cx);
    let title = over.read_with(&cx, |block, _| block.header_title());
    let titles = |cx: &mut VisualTestContext| {
        (testing::painted(cx).iter())
            .filter(|(text, _)| *text == title)
            .count()
    };
    hover(&mut cx, "block-1");
    let was = find(&mut cx, "block-1");
    let before = titles(&mut cx);
    let grid = find(&mut cx, "block-0");
    let left = point(grid.left() + px(4.), grid.center().y);

    let at = hold_from(&mut cx, was.center(), left - was.center());
    assert_ne!(find(&mut cx, "block-1").origin, was.origin);
    assert_eq!(titles(&mut cx), before, "the block itself follows");
    cx.simulate_modifiers_change(alt());
    let zone = find(&mut cx, "drop-zone");
    assert_about(
        zone,
        Bounds::new(grid.origin, size(grid.size.width / 2., grid.size.height)),
    );
    assert_eq!(find(&mut cx, "block-1"), was, "where it was");
    assert_eq!(titles(&mut cx), before + 1, "its title by the pointer");
    cx.simulate_modifiers_change(Modifiers::none());
    assert!(!shows(&mut cx, "drop-zone"));
    assert_ne!(find(&mut cx, "block-1").origin, was.origin);

    cx.simulate_modifiers_change(alt());
    cx.simulate_mouse_up(at, MouseButton::Left, alt());
    cx.run_until_parked();
    assert_eq!(floating(window, &cx), []);
    assert!(!shows(&mut cx, "drop-zone"));
    let row = serde_json::json!({"row": [name(&over, &cx), name(&under, &cx)]});
    assert_eq!(arranged(window, &cx), row);
}

/// One that floats isn't in the way of what's under it as it's dropped.
#[gpui::test]
fn one_is_dropped_on_what_it_floated_over(cx: &mut TestAppContext) {
    let (window, mut cx, [under, over]) = one_over_another(cx);
    let middle = find(&mut cx, "block-0").center();
    assert!(find(&mut cx, "block-1").contains(&middle));
    cx.simulate_mouse_move(middle, None, Modifiers::none());
    cx.simulate_mouse_down(middle, MouseButton::Left, alt());
    let at = middle + point(px(12.), px(0.));
    cx.simulate_mouse_move(at - point(px(4.), px(0.)), MouseButton::Left, alt());
    cx.simulate_mouse_move(at, MouseButton::Left, alt());
    assert!(shows(&mut cx, "drop-zone"));
    cx.simulate_mouse_up(at, MouseButton::Left, alt());
    cx.run_until_parked();
    // In its place, which floats in turn.
    let floats: Vec<EntityId> = floating(window, &cx).iter().map(|&(id, _)| id).collect();
    assert_eq!(floats, [under.entity_id()]);
    assert_eq!(blocks(window, &cx), [over, under]);
}

/// A block of the grid dropped on one that floats takes its place, near
/// its edge too, as nothing goes beside it.
#[gpui::test]
fn a_block_dropped_on_one_that_floats_trades_places_with_it(cx: &mut TestAppContext) {
    let (window, mut cx, [under, over]) = one_over_another(cx);
    let from = find(&mut cx, "block-0").origin + point(px(40.), px(80.));
    let onto = find(&mut cx, "block-1");
    let edge = point(onto.left() + px(4.), onto.center().y);
    let at = hold_from(&mut cx, from, edge - from);
    assert_about(find(&mut cx, "drop-zone"), onto);
    let frame = floating(window, &cx)[0].1;
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(floating(window, &cx), [(under.entity_id(), frame)]);
    assert_eq!(blocks(window, &cx), [over, under]);
}

#[gpui::test]
fn over_two_that_float_a_block_is_dropped_on_the_higher(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let files = ["clip.mp4", "clip-ip.mkv", "clip-subs.mkv"];
    open(window, &mut cx, &files, true);
    let all = blocks(window, &cx);
    float(window, &mut cx, &all[1], (40., 50.));
    float(window, &mut cx, &all[2], (60., 50.));
    let from = find(&mut cx, "block-0").origin + point(px(40.), px(80.));
    // Each by the number it had: the last to float is the second.
    let (low, high) = (find(&mut cx, "block-2"), find(&mut cx, "block-1"));
    assert!(low.left() < high.left(), "{low:?}, {high:?}");
    let both = point((high.left() + low.right()) / 2., high.center().y);
    let at = hold_from(&mut cx, from, both - from);
    assert_about(find(&mut cx, "drop-zone"), high);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let floats: Vec<EntityId> = floating(window, &cx).iter().map(|&(id, _)| id).collect();
    assert_eq!(floats, [all[1].entity_id(), all[0].entity_id()]);
}

#[gpui::test]
fn let_go_outside_its_window_one_opens_in_its_own(cx: &mut TestAppContext) {
    let (window, mut cx, [under, over]) = one_over_another(cx);
    let from = find(&mut cx, "block-1").center();
    let room = cx.update(|window, _| window.viewport_size());
    // Held at the edge until then.
    let out = point(room.width + px(80.), from.y);
    let at = hold_from(&mut cx, from, out - from);
    assert_eq!(find(&mut cx, "block-1").right(), room.width);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(blocks(window, &cx), [under]);
    assert_eq!(floating(window, &cx), []);
    let new = (cx.windows().into_iter())
        .filter_map(PlayerWindowHandle::of)
        .find(|&other| other != window)
        .expect("a window of its own");
    assert_eq!(blocks(new, &cx), [over]);
    assert_eq!(floating(new, &cx), []);
}

/// One closed, or docked, while the mouse has it is let go of.
#[gpui::test]
fn one_gone_while_dragged_is_let_go_of(cx: &mut TestAppContext) {
    let (window, mut cx, [under, over]) = one_over_another(cx);
    let by = point(px(-60.), px(40.));
    let from = find(&mut cx, "block-1").center();
    let at = hold_from(&mut cx, from, by);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.dock_block(over.entity_id(), cx)
        })
        .unwrap();
    cx.run_until_parked();
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(floating(window, &cx), []);
    assert_eq!(blocks(window, &cx).len(), 2);

    float(window, &mut cx, &over, (50., 50.));
    let at = hold_from(&mut cx, from, by);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.close(over.entity_id(), cx)
        })
        .unwrap();
    cx.run_until_parked();
    cx.simulate_mouse_move(at + by, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at + by, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(blocks(window, &cx), [under]);
}

/// As when files are dragged into the window meanwhile.
#[gpui::test]
fn one_goes_back_as_its_drag_ends_before_the_mouse_lets_go(cx: &mut TestAppContext) {
    let (window, mut cx, _) = one_over_another(cx);
    let (was, before) = (find(&mut cx, "block-1"), floating(window, &cx));
    let at = hold_from(&mut cx, was.center(), point(px(-60.), px(40.)));
    assert_ne!(find(&mut cx, "block-1"), was);
    assert!(cx.update(|window, cx| cx.stop_active_drag(window)));
    cx.run_until_parked();
    assert_eq!(find(&mut cx, "block-1"), was);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(floating(window, &cx), before);
}

#[gpui::test]
fn with_one_maximized_none_floats_over_it(cx: &mut TestAppContext) {
    let (window, mut cx, [under, over]) = one_over_another(cx);
    let was = find(&mut cx, "block-1");
    let whole = find(&mut cx, "block-0");
    double_click(&mut cx, "block-1");
    cx.run_until_parked();
    assert_eq!(find(&mut cx, "block-1"), whole, "it fills the window");
    assert!(!shows(&mut cx, "block-0"));
    assert!(!shows(&mut cx, "float-resize-right"));
    let floats = view_of(window, &over, &cx).read_with(&cx, |view, _| view.layout().floating);
    assert!(!floats, "dragged, it moves the window");
    double_click(&mut cx, "block-1");
    cx.run_until_parked();
    assert_eq!(find(&mut cx, "block-1"), was, "floating again");

    let zoom = Invocation::new("block.zoom").on_block(name(&under, &cx));
    TestAppContext::update(&cx, |cx| api::run(zoom, cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(find(&mut cx, "block-0"), whole);
    assert!(!shows(&mut cx, "block-1"));
}

/// The traffic lights are over the block in the grid's corner, and over
/// one that floats there.
#[gpui::test]
fn one_in_the_top_left_corner_makes_room_for_the_traffic_lights(cx: &mut TestAppContext) {
    let (window, mut cx, [under, over]) = one_over_another(cx);
    let top_left = |cx: &VisualTestContext| {
        [&under, &over]
            .map(|block| view_of(window, block, cx).read_with(cx, |view, _| view.layout().top_left))
    };
    assert_eq!(top_left(&cx), [true, false]);
    float(window, &mut cx, &over, (100., 0.));
    assert_eq!(top_left(&cx), [true, false], "in the other corner");
    float(window, &mut cx, &over, (0., 0.));
    assert_eq!(top_left(&cx), [true, true]);
    // Dragged out of there, as it goes.
    let from = find(&mut cx, "block-1").center();
    let at = hold_from(&mut cx, from, point(px(0.), px(60.)));
    assert_eq!(top_left(&cx), [true, false]);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(top_left(&cx), [true, false]);
}

/// Paused, one isn't drawn again for the frames of the one under it.
#[gpui::test]
fn one_paused_rests_over_one_that_plays(cx: &mut TestAppContext) {
    let (window, mut cx, [under, over]) = one_over_another(cx);
    run_on_block(&under, "block.playback.loop.on", &mut cx);
    run_on_block(&over, "block.playback.pause", &mut cx);
    assert!(settle(window, &over, &mut cx), "the paused block rests");
    let renders = |cx: &VisualTestContext| {
        [&under, &over]
            .map(|block| view_of(window, block, cx).read_with(cx, |view, _| view.hooks.renders))
    };
    let before = renders(&cx);
    for frame in 0..10 {
        assert!(next_frame(&mut cx), "the one under asks for frame {frame}");
    }
    let after = renders(&cx);
    assert!(after[0] >= before[0] + 10, "{before:?}, then {after:?}");
    assert_eq!(after[1], before[1]);
}

/// A click on one is a click, not a drag: it picks it, and it stays.
#[gpui::test]
fn a_click_on_one_leaves_it_where_it_is(cx: &mut TestAppContext) {
    let (window, mut cx, [_, over]) = one_over_another(cx);
    let before = floating(window, &cx);
    click(&mut cx, "block-1");
    drag_by(&mut cx, "block-1", point(px(1.), px(1.)));
    cx.run_until_parked();
    assert_eq!(floating(window, &cx), before);
    let front = window
        .read_with(&cx, |player_window: &PlayerWindow, _| {
            player_window.active_block()
        })
        .unwrap();
    assert_eq!(front, Some(over));
}
