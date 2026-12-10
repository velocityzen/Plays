//! Arranging a window's blocks by hand: one put beside another, two
//! swapping places, one from another window put beside one or swapped
//! with one; and files opened, blocks closed and moved after.

use gpui::{Entity, EntityId, Pixels, Size, TestAppContext, VisualTestContext, px, size};

use super::*;
use crate::player_window::PlayerWindowHandle;
use crate::player_window::arrangement::{Axis, Node, Part, Side};
use crate::player_window::fit::FIT_POLL;
use crate::player_window::focus::Toward;
use crate::player_window::tests::open;
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture, wait_until};
use crate::ui::theme::layout::WINDOW_SIZE;

/// `window`'s blocks, in order.
fn ids(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<EntityId> {
    window
        .read_with(cx, |player_window, _| {
            player_window.blocks.iter().map(Entity::entity_id).collect()
        })
        .unwrap()
}

/// How `window`'s blocks were arranged by hand, if they were.
fn arranged(window: PlayerWindowHandle, cx: &VisualTestContext) -> Option<Node> {
    window
        .read_with(cx, |player_window, _| player_window.arranged.clone())
        .unwrap()
}

/// The block keys go to in `window`.
fn in_front(window: PlayerWindowHandle, cx: &VisualTestContext) -> Option<EntityId> {
    window
        .read_with(cx, |player_window, _| {
            player_window.active_block().map(|block| block.entity_id())
        })
        .unwrap()
}

fn block(id: EntityId) -> Node {
    Node::Block(id)
}

/// `parts`, each its share, along `axis`.
fn split(axis: Axis, parts: &[(f32, Node)]) -> Node {
    let parts = parts
        .iter()
        .map(|(share, node)| Part {
            share: *share,
            node: node.clone(),
        })
        .collect();
    Node::Split(axis, parts)
}

/// Make the window `room` big inside, once it's done sizing itself for
/// the files opened, and draw it so.
fn resize(window: PlayerWindowHandle, cx: &mut VisualTestContext, room: Size<Pixels>) {
    cx.executor().advance_clock(FIT_POLL * 4);
    cx.run_until_parked();
    cx.simulate_resize(room);
    cx.run_until_parked();
    let drawn = window
        .read_with(cx, |player_window, _| player_window.room)
        .unwrap();
    assert_eq!(drawn, room);
}

/// Open `file` into `window`, which has `count` blocks once it has.
fn open_another(window: PlayerWindowHandle, cx: &mut VisualTestContext, file: &str, count: usize) {
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture(file)], cx)
        })
        .unwrap();
    let opened = wait_until(cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks.len() == count
                    && (player_window.blocks.iter()).all(|block| block.read(cx).player().is_known())
            })
            .unwrap()
    });
    assert!(opened, "{file} didn't open");
}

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

#[gpui::test]
fn a_block_put_beside_another_splits_its_cell_and_files_opened_after_split_the_last(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.columns = 2));
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "tone.m4a"],
        false,
    );
    let [a, b, c] = ids(window, &cx)[..] else {
        panic!("three blocks");
    };
    assert_eq!(arranged(window, &cx), None, "in rows till arranged");

    on(window, &mut cx, |player_window, cx| {
        player_window.maximized = Some(b);
        player_window.place_block(c, a, Side::Left, cx)
    });
    let maximized = window
        .read_with(&cx, |player_window, _| player_window.maximized)
        .unwrap();
    assert_eq!(maximized, None, "both show");
    let row = |parts: &[(f32, Node)]| split(Axis::Row, parts);
    assert_eq!(
        arranged(window, &cx),
        Some(row(&[(1., block(c)), (1., block(a)), (1., block(b))])),
        "a cell each, as wide as each other, the row it left going to them all"
    );
    assert_eq!(
        ids(window, &cx),
        [c, a, b],
        "in the order they're arranged in"
    );
    assert_eq!(in_front(window, &cx), Some(c), "keys go to it");

    // A file opened goes beside the last block, along its cell's longer
    // side.
    resize(window, &mut cx, size(px(1200.), px(300.)));
    open_another(window, &mut cx, "clip-subs.mkv", 4);
    let d = ids(window, &cx)[3];
    let wide = [(1., block(c)), (1., block(a)), (1., block(b))];
    assert_eq!(
        arranged(window, &cx),
        Some(row(&[
            wide[0].clone(),
            wide[1].clone(),
            wide[2].clone(),
            (1., block(d))
        ])),
        "a wide cell splits side by side"
    );
    resize(window, &mut cx, size(px(300.), px(1200.)));
    open_another(window, &mut cx, "clip-opus.mkv", 5);
    let e = ids(window, &cx)[4];
    let stacked = split(Axis::Column, &[(1., block(d)), (1., block(e))]);
    assert_eq!(
        arranged(window, &cx),
        Some(row(&[
            wide[0].clone(),
            wide[1].clone(),
            wide[2].clone(),
            (1., stacked.clone())
        ])),
        "a tall one, one over another"
    );

    on(window, &mut cx, |player_window, cx| {
        player_window.close(a, cx)
    });
    assert_eq!(
        arranged(window, &cx),
        Some(row(&[(1., block(c)), (1., block(b)), (1., stacked)])),
        "those beside it take a closed block's room"
    );
    assert_eq!(ids(window, &cx), [c, b, d, e]);

    // Alone, there's nothing to arrange: files opened next go in rows.
    on(window, &mut cx, |player_window, cx| {
        player_window.close_others(c, cx)
    });
    assert_eq!(arranged(window, &cx), None);
    open_another(window, &mut cx, "clip-ip.mkv", 2);
    assert_eq!(arranged(window, &cx), None);
}

#[gpui::test]
fn blocks_swap_places_and_move_by_how_theyre_arranged(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.columns = 2));
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "tone.m4a"],
        false,
    );
    let [a, b, c] = ids(window, &cx)[..] else {
        panic!("three blocks");
    };
    // a | b
    //   | c
    on(window, &mut cx, |player_window, cx| {
        player_window.place_block(c, b, Side::Below, cx)
    });
    let shape = |left: EntityId, top: EntityId, bottom: EntityId| {
        let stacked = split(Axis::Column, &[(1., block(top)), (1., block(bottom))]);
        Some(split(Axis::Row, &[(1., block(left)), (1., stacked)]))
    };
    assert_eq!(arranged(window, &cx), shape(a, b, c));

    on(window, &mut cx, |player_window, cx| {
        player_window.swap_blocks(a, c, cx)
    });
    assert_eq!(
        arranged(window, &cx),
        shape(c, b, a),
        "each in the other's place"
    );
    assert_eq!(ids(window, &cx), [c, b, a]);
    assert_eq!(in_front(window, &cx), Some(a));
    on(window, &mut cx, |player_window, cx| {
        player_window.swap_blocks(a, a, cx)
    });
    assert_eq!(
        arranged(window, &cx),
        shape(c, b, a),
        "with itself, it stays"
    );

    // Moved left from the bottom right, it goes where the one beside it
    // is, across the window's height.
    on(window, &mut cx, |player_window, cx| {
        player_window.move_front_block(Toward::Left, cx)
    });
    assert_eq!(arranged(window, &cx), shape(a, b, c));
    on(window, &mut cx, |player_window, cx| {
        player_window.move_front_block(Toward::Right, cx)
    });
    assert_eq!(
        arranged(window, &cx),
        shape(b, a, c),
        "level with its middle"
    );
    on(window, &mut cx, |player_window, cx| {
        player_window.move_front_block(Toward::Down, cx)
    });
    assert_eq!(arranged(window, &cx), shape(b, c, a));
    on(window, &mut cx, |player_window, cx| {
        player_window.move_front_block(Toward::Down, cx)
    });
    assert_eq!(arranged(window, &cx), shape(b, c, a), "nothing below");

    // Put at a place among them, they fill the same cells in that order.
    on(window, &mut cx, |player_window, cx| {
        player_window.move_block_to(a, 0, cx)
    });
    assert_eq!(arranged(window, &cx), shape(a, b, c));
    assert_eq!(ids(window, &cx), [a, b, c]);
}

#[gpui::test]
fn a_block_put_beside_itself_or_one_not_there_stays(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let [a, b] = ids(window, &cx)[..] else {
        panic!("two blocks");
    };
    on(window, &mut cx, |player_window, cx| {
        player_window.place_block(a, a, Side::Right, cx);
        player_window.place_block(a, EntityId::from(u64::MAX), Side::Right, cx);
    });
    assert_eq!(arranged(window, &cx), None);
    assert_eq!(ids(window, &cx), [a, b]);
}

#[gpui::test]
fn a_block_from_another_window_goes_beside_one_or_swaps_places_with_one(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    open(first, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let [a, b] = ids(first, &cx)[..] else {
        panic!("two blocks");
    };
    let second = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let mut second_cx = VisualTestContext::from_window(second.into(), &cx);
    open(second, &mut second_cx, &["tone.m4a"], false);
    let c = ids(second, &cx)[0];
    let entity = |window: PlayerWindowHandle, id: EntityId, cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| {
                let mut blocks = player_window.blocks.iter();
                blocks.find(|block| block.entity_id() == id).cloned()
            })
            .unwrap()
            .expect("the block")
    };

    let maximized = |window: PlayerWindowHandle, cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| player_window.maximized)
            .unwrap()
    };
    let moved = on(first, &mut cx, |player_window, cx| {
        player_window.release_block(a, cx)
    })
    .expect("let go of");
    on(second, &mut cx, |player_window, cx| {
        player_window.maximized = Some(c);
        player_window.take_block_beside(moved, c, Side::Above, cx)
    });
    assert_eq!(maximized(second, &cx), None, "both show");
    assert_eq!(
        arranged(second, &cx),
        Some(split(Axis::Column, &[(1., block(a)), (1., block(c))]))
    );
    assert_eq!(ids(second, &cx), [a, c]);
    assert_eq!(in_front(second, &cx), Some(a), "keys go to it there");
    assert_eq!(ids(first, &cx), [b]);

    // Swapped: each in the other's place, in the other window, keys and
    // filling the window going to it if they went to the other.
    on(second, &mut cx, |player_window, _| {
        player_window.active = Some(c);
        player_window.maximized = Some(c);
    });
    let incoming = entity(second, c, &cx);
    let out = on(first, &mut cx, |player_window, cx| {
        player_window.exchange_block(b, incoming, true, cx)
    })
    .expect("let go of");
    on(second, &mut cx, |player_window, cx| {
        player_window.exchange_block(c, out, false, cx)
    });
    assert_eq!(ids(first, &cx), [c]);
    assert_eq!(ids(second, &cx), [a, b]);
    assert_eq!(
        arranged(second, &cx),
        Some(split(Axis::Column, &[(1., block(a)), (1., block(b))]))
    );
    assert_eq!(in_front(first, &cx), Some(c), "keys go to the one dragged");
    let keys = second
        .read_with(&cx, |player_window, _| player_window.active)
        .unwrap();
    assert_eq!(keys, Some(b), "keys go to it, filling the window or not");
    assert_eq!(maximized(second, &cx), Some(b));
    assert_eq!(maximized(first, &cx), None);
    on(second, &mut cx, |player_window, _| {
        player_window.maximized = None
    });

    // Beside one not there, it goes last.
    let moved = on(first, &mut cx, |player_window, cx| {
        player_window.release_block(c, cx)
    })
    .expect("let go of");
    on(second, &mut cx, |player_window, cx| {
        player_window.take_block_beside(moved, EntityId::from(u64::MAX), Side::Left, cx)
    });
    assert_eq!(ids(second, &cx), [a, b, c]);
}

#[gpui::test]
fn blocks_dragged_about_over_and_over_each_keep_a_cell_as_big_as_the_others(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "clip-subs.mkv"],
        false,
    );
    let [a, b, c] = ids(window, &cx)[..] else {
        panic!("three blocks");
    };
    resize(window, &mut cx, size(px(1200.), px(400.)));
    // Each dragged beside another and back, as the report of blocks worn
    // to slivers had them.
    for _ in 0..8 {
        on(window, &mut cx, |player_window, cx| {
            player_window.place_block(c, b, Side::Right, cx);
            player_window.place_block(b, a, Side::Below, cx);
            player_window.place_block(a, c, Side::Left, cx);
            player_window.place_block(b, c, Side::Right, cx);
        });
    }
    assert_eq!(
        arranged(window, &cx),
        Some(split(
            Axis::Row,
            &[(1., block(a)), (1., block(c)), (1., block(b))]
        ))
    );
    let widths: Vec<f32> = (["block-0", "block-1", "block-2"].iter())
        .map(|&drawn| f32::from(testing::find(&mut cx, drawn).size.width))
        .collect();
    let even = widths.iter().all(|width| (width - widths[0]).abs() <= 1.);
    assert!(even, "as wide as each other: {widths:?}");
}
