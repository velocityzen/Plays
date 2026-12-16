use gpui::{Modifiers, TestAppContext, VisualTestContext};
use serde_json::json;

use super::Toward::*;
use super::*;
use crate::api::{Error, Invocation};
use crate::player_window::tests::{in_front, open};
use crate::player_window::{PlayerWindowHandle, Side};
use crate::settings::Save;
use crate::testing::{self, find, hover, press, shows};

/// From each place, in order, where `toward` goes.
fn from_each(count: usize, columns: usize, toward: Toward) -> Vec<Option<usize>> {
    (0..count)
        .map(|index| neighbor(index, count, columns, toward))
        .collect()
}

#[test]
fn across_and_down_a_full_grid_stopping_at_its_edges() {
    // 0 1
    // 2 3
    assert_eq!(from_each(4, 2, Left), [None, Some(0), None, Some(2)]);
    assert_eq!(from_each(4, 2, Right), [Some(1), None, Some(3), None]);
    assert_eq!(from_each(4, 2, Up), [None, None, Some(0), Some(1)]);
    assert_eq!(from_each(4, 2, Down), [Some(2), Some(3), None, None]);
}

#[test]
fn down_into_a_short_last_row_goes_to_its_last_block() {
    // 0 1 2
    // 3 4
    assert_eq!(
        from_each(5, 3, Down),
        [Some(3), Some(4), Some(4), None, None]
    );
    assert_eq!(
        from_each(5, 3, Right),
        [Some(1), Some(2), None, Some(4), None]
    );
    assert_eq!(from_each(5, 3, Up), [None, None, None, Some(0), Some(1)]);
}

#[test]
fn previous_and_next_go_round_the_order() {
    assert_eq!(from_each(3, 2, Next), [Some(1), Some(2), Some(0)]);
    assert_eq!(from_each(3, 2, Previous), [Some(2), Some(0), Some(1)]);
}

#[test]
fn one_block_or_one_row_goes_nowhere_it_has_none() {
    for toward in [Left, Right, Up, Down, Previous, Next] {
        assert_eq!(from_each(1, 1, toward), [None], "{toward:?}");
    }
    // More columns than blocks: one row.
    assert_eq!(from_each(2, 4, Down), [None, None]);
    assert_eq!(from_each(2, 4, Right), [Some(1), None]);
    assert_eq!(neighbor(0, 0, 2, Next), None);
}

/// Which block the ring is round, if one is.
fn ringed(cx: &mut VisualTestContext) -> Option<usize> {
    if !shows(cx, "focus-ring") {
        return None;
    }
    let ring = find(cx, "focus-ring");
    ["block-0", "block-1", "block-2"]
        .iter()
        .position(|&block| shows(cx, block) && find(cx, block) == ring)
}

#[gpui::test]
fn where_the_block_clicked_is_in_front_its_ring_stays_till_a_click(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.block_focus = BlockFocus::Clicked);
    });
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "tone.m4a"],
        false,
    );
    press(&mut cx, "secondary-]");
    assert_eq!(ringed(&mut cx), Some(1));
    for other in ["block-0", "block-2"] {
        hover(&mut cx, other);
        assert_eq!(ringed(&mut cx), Some(1), "the mouse over {other}");
        assert_eq!(in_front(window, &cx), Some(1));
    }
    let at = find(&mut cx, "block-0").center();
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(ringed(&mut cx), None, "a click takes it");
    assert_eq!(in_front(window, &cx), Some(0));
}

/// The blocks of `window`, in its order.
fn ids(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<EntityId> {
    window
        .read_with(cx, |player_window, _| player_window.block_ids())
        .unwrap()
}

/// The block keys go to in `window`.
fn front(window: PlayerWindowHandle, cx: &VisualTestContext) -> Option<EntityId> {
    window
        .read_with(cx, |player_window, _| {
            player_window.active_block().map(|block| block.entity_id())
        })
        .unwrap()
}

/// Run `command` with `args` on the window in front.
fn run(command: &str, args: serde_json::Value, cx: &mut VisualTestContext) -> Result<(), Error> {
    let done = TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).with_args(args), cx)
    });
    cx.run_until_parked();
    done.map(drop)
}

#[gpui::test]
fn command_and_a_number_goes_to_the_block_read_so_far_into_the_window(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let files = ["clip.mp4", "clip-ip.mkv", "clip.mp4", "tone.m4a"];
    open(window, &mut cx, &files, false);
    let [a, b, c, d] = ids(window, &cx)[..] else {
        panic!("four blocks");
    };
    // In rows, as they're read:
    // a b
    // c d
    for (key, block) in [("secondary-4", d), ("secondary-2", b), ("secondary-3", c)] {
        press(&mut cx, key);
        assert_eq!(front(window, &cx), Some(block), "{key}");
    }
    assert_eq!(ringed(&mut cx), Some(2), "a ring round the block gone to");
    press(&mut cx, "secondary-5");
    assert_eq!(front(window, &cx), Some(c), "no fifth: it stays");

    // Arranged by hand, by where they are, not by their order:
    // a | b
    // d | c
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.place_block(c, b, Side::Below, cx);
            player_window.place_block(d, a, Side::Below, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(ids(window, &cx), [a, d, b, c], "their order");
    for (key, block) in [("secondary-2", b), ("secondary-3", d), ("secondary-4", c)] {
        press(&mut cx, key);
        assert_eq!(front(window, &cx), Some(block), "{key}");
    }
    press(&mut cx, "secondary-1");
    assert_eq!(front(window, &cx), Some(a));

    // One maximized, the one gone to fills the window instead.
    run("block.zoom", serde_json::Value::Null, &mut cx).unwrap();
    press(&mut cx, "secondary-4");
    let maximized = window
        .read_with(&cx, |player_window, _| player_window.maximized())
        .unwrap();
    assert_eq!((maximized, front(window, &cx)), (Some(c), Some(c)));
}

#[gpui::test]
fn a_block_number_past_the_last_or_below_one_is_none(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    let [_, b] = ids(window, &cx)[..] else {
        panic!("two blocks");
    };
    run("block.focus.number", json!({"number": 2}), &mut cx).unwrap();
    assert_eq!(front(window, &cx), Some(b));
    for number in [3, 1000] {
        let err = run("block.focus.number", json!({"number": number}), &mut cx).unwrap_err();
        assert!(
            matches!(&err, Error::NotFound { what, .. } if what == "block"),
            "{number}: {err:?}"
        );
    }
    for number in [json!(0), json!(-1), json!(1.5), json!("1")] {
        let err = run("block.focus.number", json!({"number": number}), &mut cx).unwrap_err();
        assert!(matches!(err, Error::BadArgs { .. }), "{number}: {err:?}");
    }
    assert_eq!(front(window, &cx), Some(b), "and keys stay where they went");
    assert_eq!(in_front(window, &cx), Some(1));
}
