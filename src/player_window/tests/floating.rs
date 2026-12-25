use gpui::{Entity, EntityId, TestAppContext, VisualTestContext};

use super::*;
use crate::player_window::PlayerWindowHandle;
use crate::player_window::arrangement::{Axis, Node, Part, Side};
use crate::player_window::tests::open;
use crate::testing::{self, find, fixture, press, shows, wait_until};
use ui::theme::layout::WINDOW_SIZE;

/// Three blocks in a window: a video, another, and a sound.
const FILES: [&str; 3] = ["clip.mp4", "clip-ip.mkv", "tone.m4a"];

/// Run `f` on `window`'s `PlayerWindow`.
fn on<R>(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut PlayerWindow, &mut Context<PlayerWindow>) -> R,
) -> R {
    let done = window
        .update(cx, |player_window, _, cx| f(player_window, cx))
        .unwrap();
    cx.run_until_parked();
    done
}

fn see<R>(
    window: PlayerWindowHandle,
    cx: &VisualTestContext,
    f: impl FnOnce(&PlayerWindow) -> R,
) -> R {
    window
        .read_with(cx, |player_window, _| f(player_window))
        .unwrap()
}

/// `window`'s blocks, in order.
fn ids(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<EntityId> {
    see(window, cx, |player_window| {
        player_window.blocks.iter().map(Entity::entity_id).collect()
    })
}

/// Those that float, the lowest first.
fn floating(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<EntityId> {
    see(window, cx, |player_window| {
        player_window
            .floating
            .iter()
            .map(|float| float.id)
            .collect()
    })
}

fn arranged(window: PlayerWindowHandle, cx: &VisualTestContext) -> Option<Node> {
    see(window, cx, |player_window| player_window.arranged.clone())
}

fn in_front(window: PlayerWindowHandle, cx: &VisualTestContext) -> Option<EntityId> {
    see(window, cx, |player_window| {
        player_window.active_block().map(|block| block.entity_id())
    })
}

fn float(window: PlayerWindowHandle, cx: &mut VisualTestContext, id: EntityId) -> bool {
    on(window, cx, |player_window, cx| {
        player_window.float_block(id, |_| {}, cx)
    })
}

fn dock(window: PlayerWindowHandle, cx: &mut VisualTestContext, id: EntityId) {
    on(window, cx, |player_window, cx| {
        player_window.dock_block(id, cx)
    });
}

/// Where `id` floats: how far across and down.
fn at(window: PlayerWindowHandle, cx: &VisualTestContext, id: EntityId) -> Option<(f64, f64)> {
    see(window, cx, |player_window| {
        player_window
            .float_frame(id)
            .map(|frame| (frame.x, frame.y))
    })
}

/// `FILES` in a window, and its blocks.
fn three(cx: &mut TestAppContext) -> (PlayerWindowHandle, VisualTestContext, [EntityId; 3]) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &FILES, false);
    let blocks = ids(window, &cx).try_into().expect("three blocks");
    (window, cx, blocks)
}

/// `a` over `b`, as high as each other.
fn stacked(a: EntityId, b: EntityId) -> Node {
    let part = |id| Part {
        share: 1.,
        node: Node::Block(id),
    };
    Node::Split(Axis::Column, vec![part(a), part(b)])
}

#[gpui::test]
fn one_floats_in_a_corner_and_the_others_take_its_room(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    on(window, &mut cx, |player_window, cx| {
        player_window.activate(a, cx);
        player_window.maximized = Some(a);
    });
    assert!(float(window, &mut cx, b));

    assert_eq!(ids(window, &cx), [a, c, b], "last in their order");
    assert_eq!(floating(window, &cx), [b]);
    assert_eq!(at(window, &cx, b), Some((100., 100.)));
    let laid_out = window
        .read_with(&cx, |player_window, cx| {
            player_window.arrangement(cx).unwrap().blocks()
        })
        .unwrap();
    assert_eq!(laid_out, [a, c]);
    assert_eq!(see(window, &cx, PlayerWindow::maximized), None, "both show");
    assert_eq!(in_front(window, &cx), Some(a), "keys go where they went");

    // The next goes in the next corner; again, one stays where it is.
    assert!(float(window, &mut cx, c));
    assert_eq!(at(window, &cx, c), Some((0., 100.)));
    assert!(float(window, &mut cx, b));
    assert_eq!(floating(window, &cx), [b, c]);
    assert_eq!(at(window, &cx, b), Some((100., 100.)));
}

#[gpui::test]
fn the_only_block_in_a_window_has_none_to_float_over(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let [a] = ids(window, &cx)[..] else {
        panic!("a block");
    };
    assert!(!float(window, &mut cx, a));
    assert_eq!(floating(window, &cx), []);
    // Nor does one that's not here.
    assert!(!float(window, &mut cx, EntityId::from(u64::MAX)));
}

#[gpui::test]
fn with_none_left_in_the_grid_the_lowest_floating_one_fills_it(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    for id in [a, b, c] {
        float(window, &mut cx, id);
    }
    assert_eq!(floating(window, &cx), [b, c]);
    assert_eq!(ids(window, &cx), [a, c, b], "numbered as they were");
    // Floated, the last there trades places with it.
    float(window, &mut cx, a);
    assert_eq!(floating(window, &cx), [c, a]);
    assert_eq!(ids(window, &cx)[0], b);
    // The last there closing.
    on(window, &mut cx, |player_window, cx| {
        player_window.close(b, cx)
    });
    assert_eq!(floating(window, &cx), [a]);
    // Or going to another window, where it's among the others.
    on(window, &mut cx, |player_window, cx| {
        player_window.release_block(c, cx)
    });
    assert_eq!(floating(window, &cx), []);
    assert_eq!(ids(window, &cx), [a]);
}

#[gpui::test]
fn one_goes_back_to_the_place_it_had(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    for id in [a, b, c] {
        float(window, &mut cx, id);
        dock(window, &mut cx, id);
        assert_eq!(ids(window, &cx), [a, b, c], "in rows");
        assert_eq!(arranged(window, &cx), None);
    }

    // Arranged by hand, the arrangement comes back as it was.
    on(window, &mut cx, |player_window, cx| {
        player_window.place_block(c, a, Side::Left, cx);
        player_window.place_block(b, c, Side::Below, cx);
    });
    let was = arranged(window, &cx);
    assert!(was.is_some());
    for id in [a, b, c] {
        float(window, &mut cx, id);
        assert_ne!(arranged(window, &cx), was);
        dock(window, &mut cx, id);
        assert_eq!(arranged(window, &cx), was);
    }
    // One among the others already stays.
    dock(window, &mut cx, b);
    assert_eq!(arranged(window, &cx), was);
}

#[gpui::test]
fn one_goes_back_among_others_that_changed_since(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    // In rows, one closed: at its place in their order, or last.
    float(window, &mut cx, b);
    on(window, &mut cx, |player_window, cx| {
        player_window.close(c, cx)
    });
    dock(window, &mut cx, b);
    assert_eq!(ids(window, &cx), [a, b]);

    // Arranged since it began to float: beside the last of them.
    float(window, &mut cx, a);
    on(window, &mut cx, |player_window, cx| {
        player_window.open_paths(vec![fixture("clip.mp4")], cx)
    });
    wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.blocks.len() == 3)
            .unwrap()
    });
    let [_, d, _] = ids(window, &cx)[..] else {
        panic!("the file opened goes in the grid, before the one that floats");
    };
    assert_eq!(floating(window, &cx), [a]);
    on(window, &mut cx, |player_window, cx| {
        player_window.place_block(d, b, Side::Above, cx)
    });
    assert_eq!(arranged(window, &cx), Some(stacked(d, b)));
    dock(window, &mut cx, a);
    let now = arranged(window, &cx).expect("still arranged");
    assert_eq!(now.blocks(), [d, b, a]);
    assert_eq!(
        now.without(a),
        Some(stacked(d, b)),
        "the others as they were"
    );
}

/// Those it was arranged with by hand stay as they were put meanwhile.
#[gpui::test]
fn one_goes_back_beside_others_arranged_anew(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    on(window, &mut cx, |player_window, cx| {
        player_window.place_block(b, a, Side::Below, cx);
    });
    float(window, &mut cx, c);
    assert_eq!(arranged(window, &cx), Some(stacked(a, b)));
    on(window, &mut cx, |player_window, cx| {
        player_window.place_block(a, b, Side::Right, cx)
    });
    let anew = arranged(window, &cx);
    assert_ne!(anew, Some(stacked(a, b)));
    dock(window, &mut cx, c);
    let now = arranged(window, &cx).expect("still arranged");
    assert_eq!(now.without(c), anew);
}

#[gpui::test]
fn one_among_them_and_one_floating_trade_places(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    on(window, &mut cx, |player_window, cx| {
        player_window.float_block(c, |frame| (frame.x, frame.y) = (20., 30.), cx);
        player_window.swap_blocks(a, c, cx);
    });
    assert_eq!(ids(window, &cx), [c, b, a]);
    assert_eq!(floating(window, &cx), [a]);
    assert_eq!(at(window, &cx, a), Some((20., 30.)), "where the other was");
    // Back where that one came from, last.
    dock(window, &mut cx, a);
    assert_eq!(ids(window, &cx), [c, b, a]);

    // Two that float trade places too, and which is over which.
    float(window, &mut cx, a);
    float(window, &mut cx, b);
    let (was_a, was_b) = (at(window, &cx, a), at(window, &cx, b));
    on(window, &mut cx, |player_window, cx| {
        player_window.swap_blocks(a, b, cx)
    });
    assert_eq!(floating(window, &cx), [b, a]);
    assert_eq!((at(window, &cx, b), at(window, &cx, a)), (was_a, was_b));
}

/// Arranged by hand, the one that floats in another's place goes back to
/// where that one was, too.
#[gpui::test]
fn one_goes_back_to_the_place_of_the_one_it_traded_with(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    on(window, &mut cx, |player_window, cx| {
        player_window.place_block(b, a, Side::Below, cx);
    });
    let was = arranged(window, &cx).expect("arranged");
    float(window, &mut cx, c);
    on(window, &mut cx, |player_window, cx| {
        player_window.swap_blocks(a, c, cx)
    });
    assert_eq!(arranged(window, &cx), Some(stacked(c, b)));
    dock(window, &mut cx, a);
    assert_eq!(arranged(window, &cx), Some(was.swapped(a, c)));
}

#[gpui::test]
fn one_from_another_window_floats_in_the_place_of_one_that_did(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    float(window, &mut cx, c);
    let other = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let mut other_cx = VisualTestContext::from_window(other.into(), &cx);
    open(other, &mut other_cx, &FILES[..2], false);
    let d = ids(other, &cx)[0];
    let incoming = on(other, &mut cx, |player_window, cx| {
        player_window.release_block(d, cx)
    })
    .expect("let go of");
    let out = on(window, &mut cx, |player_window, cx| {
        player_window.exchange_block(c, incoming, false, cx)
    })
    .expect("let go of");
    assert_eq!(floating(window, &cx), [d]);
    assert_eq!(at(window, &cx, d), Some((100., 100.)));
    assert_eq!(ids(window, &cx), [a, b, d]);

    // Beside one that floats there's no place: it goes after those in the
    // grid.
    on(window, &mut cx, |player_window, cx| {
        player_window.take_block_beside(out, d, Side::Left, cx)
    });
    assert_eq!(arranged(window, &cx), None);
    assert_eq!(floating(window, &cx), [d]);
    assert_eq!(ids(window, &cx), [a, b, c, d]);
}

#[gpui::test]
fn one_put_beside_another_or_at_a_place_floats_no_longer(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    float(window, &mut cx, a);
    on(window, &mut cx, |player_window, cx| {
        assert_eq!(player_window.places_for(a), 3, "its own too");
        assert_eq!(player_window.places_for(b), 2);
        player_window.move_block_to(a, 1, cx);
    });
    assert_eq!(ids(window, &cx), [b, a, c]);
    assert_eq!(floating(window, &cx), []);

    float(window, &mut cx, c);
    // None goes beside one that floats, over nothing of its own.
    on(window, &mut cx, |player_window, cx| {
        player_window.place_block(a, c, Side::Left, cx)
    });
    assert_eq!(arranged(window, &cx), None);
    on(window, &mut cx, |player_window, cx| {
        player_window.place_block(c, b, Side::Above, cx)
    });
    assert_eq!(floating(window, &cx), []);
    assert_eq!(ids(window, &cx), [c, b, a]);
}

#[gpui::test]
fn one_clicked_or_gone_to_comes_over_the_others(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    float(window, &mut cx, b);
    float(window, &mut cx, c);
    let order = ids(window, &cx);
    assert_eq!(floating(window, &cx), [b, c], "the last over the first");
    on(window, &mut cx, |player_window, cx| {
        player_window.press_block(b, cx)
    });
    assert_eq!(floating(window, &cx), [c, b]);
    on(window, &mut cx, |player_window, cx| {
        player_window.bring_block(c, cx)
    });
    assert_eq!(floating(window, &cx), [b, c]);
    assert_eq!(
        ids(window, &cx),
        order,
        "each by the number it had, whichever is over which"
    );
    // The mouse going over one is no click.
    on(window, &mut cx, |player_window, cx| {
        player_window.activate(b, cx);
        assert!(!player_window.raise(a), "in the grid");
        assert!(!player_window.raise(c), "over them already");
    });
    assert_eq!(floating(window, &cx), [b, c]);
}

/// The blocks a, b over c, which floats: from the keyboard, it goes about
/// the window, and the keys go from it to those beside it.
#[gpui::test]
fn from_the_keyboard_one_moves_about_the_window_and_is_gone_to_in_turn(cx: &mut TestAppContext) {
    let (window, mut cx, [a, b, c]) = three(cx);
    float(window, &mut cx, c);
    on(window, &mut cx, |player_window, cx| {
        player_window.bring_block(c, cx)
    });
    let moved = |keys: &str, cx: &mut VisualTestContext| {
        press(cx, keys);
        cx.run_until_parked();
        at(window, cx, c)
    };
    assert_eq!(
        moved("secondary-alt-shift-left", &mut cx),
        Some((50., 100.))
    );
    assert_eq!(moved("secondary-alt-shift-left", &mut cx), Some((0., 100.)));
    assert_eq!(moved("secondary-alt-shift-left", &mut cx), Some((0., 100.)));
    assert_eq!(moved("secondary-alt-shift-up", &mut cx), Some((0., 50.)));
    assert_eq!(ids(window, &cx), [a, b, c], "none trades places with it");
    assert!(shows(&mut cx, "focus-ring"));
    assert_eq!(find(&mut cx, "focus-ring"), find(&mut cx, "block-2"));

    // Over the first, at the left: the second's past its right edge, and
    // nothing past its left.
    on(window, &mut cx, |player_window, cx| {
        player_window.float_block(c, |frame| frame.width = 50., cx);
        player_window.focus_block(Toward::Left, cx);
    });
    assert_eq!(in_front(window, &cx), Some(c));
    on(window, &mut cx, |player_window, cx| {
        player_window.focus_block(Toward::Right, cx)
    });
    assert_eq!(in_front(window, &cx), Some(b));
    // From there, the arrows go about the grid alone, and the order comes
    // to it last.
    for (toward, to) in [
        (Toward::Right, b),
        (Toward::Down, b),
        (Toward::Left, a),
        (Toward::Next, b),
        (Toward::Next, c),
        (Toward::Next, a),
        (Toward::Previous, c),
    ] {
        on(window, &mut cx, |player_window, cx| {
            player_window.focus_block(toward, cx)
        });
        assert_eq!(in_front(window, &cx), Some(to), "{toward:?}");
    }
    // By its number, as they're read, after those in the grid.
    press(&mut cx, "secondary-1");
    assert_eq!(in_front(window, &cx), Some(a));
    press(&mut cx, "secondary-3");
    assert_eq!(in_front(window, &cx), Some(c));
    // Arranged by hand too.
    on(window, &mut cx, |player_window, cx| {
        player_window.place_block(b, a, Side::Left, cx)
    });
    for (keys, to) in [("secondary-1", b), ("secondary-2", a), ("secondary-3", c)] {
        press(&mut cx, keys);
        assert_eq!(in_front(window, &cx), Some(to), "{keys}");
    }
}

#[gpui::test]
fn closing_every_file_leaves_none_floating(cx: &mut TestAppContext) {
    let (window, mut cx, [_, b, c]) = three(cx);
    float(window, &mut cx, b);
    float(window, &mut cx, c);
    on(window, &mut cx, PlayerWindow::close_all);
    assert_eq!(floating(window, &cx), []);
    assert!(shows(&mut cx, "empty"));
}

/// How wide one floats goes by what it plays: its picture as it's turned
/// and cropped, or a square for a sound.
#[gpui::test]
fn one_is_shaped_as_what_it_plays(cx: &mut TestAppContext) {
    let (window, cx, _) = three(cx);
    let shapes = window
        .read_with(&cx, |player_window, cx| {
            (player_window.blocks.iter())
                .map(|block| shape(block.read(cx)))
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(shapes, [4. / 3., 4. / 3., 1.]);
}
