use super::*;
use crate::player_window::arrangement::Part;

const ROOM: Size<Pixels> = size(px(1920.), px(1080.));

#[test]
fn one_video_at_its_own_size() {
    let cells = [size(px(1280.), px(720.))];
    assert_eq!(grid_size(&cells, 1, 1, ROOM), Some(cells[0]));
}

#[test]
fn too_big_for_the_screen_shrinks_to_fit() {
    let cells = [size(px(3840.), px(2160.))];
    assert_eq!(
        grid_size(&cells, 1, 1, ROOM),
        Some(size(px(1920.), px(1080.)))
    );
}

#[test]
fn several_share_the_biggest_cell() {
    let cells = [size(px(640.), px(360.)), size(px(480.), px(360.))];
    // Two side by side, with the gap between them.
    assert_eq!(
        grid_size(&cells, 2, 2, ROOM),
        Some(size(px(640. * 2.) + BLOCK_GAP, px(360.)))
    );
    // Four in two rows, one size unknown yet.
    let four = grid_size(&cells, 4, 2, ROOM).unwrap();
    assert_eq!(four.height, px(720.) + BLOCK_GAP);
}

#[test]
fn asked_a_zoomed_window_is_sized_too_but_never_one_in_full_screen() {
    use Sizing::{Asked, Opening};
    assert!(may_size(Opening, false, false));
    assert!(!may_size(Opening, false, true), "a zoomed window is let be");
    assert!(may_size(Asked, false, false));
    assert!(may_size(Asked, false, true), "asked, a zoomed one is sized");
    assert!(!may_size(Asked, true, false));
    assert!(!may_size(Opening, true, false));
}

#[test]
fn arranged_each_cell_fits_the_biggest_as_they_share_the_room() {
    let (a, b, c) = (EntityId::from(1), EntityId::from(2), EntityId::from(3));
    let part = |share, node| Part { share, node };
    let cells = [size(px(640.), px(360.)), size(px(320.), px(180.))];
    // a | b
    //   | c
    let stacked = Node::Split(
        Axis::Column,
        vec![part(1., Node::Block(b)), part(1., Node::Block(c))],
    );
    let arranged = Node::Split(Axis::Row, vec![part(1., Node::Block(a)), part(1., stacked)]);
    let gap = BLOCK_GAP;
    assert_eq!(
        arranged_size(&arranged, &cells, ROOM),
        Some(size(px(1280.) + gap, px(720.) + gap))
    );
    // A block with a third of a row's room has a cell as wide as the
    // biggest.
    let thirds = Node::Split(
        Axis::Row,
        vec![part(1., Node::Block(a)), part(2., Node::Block(b))],
    );
    assert_eq!(
        arranged_size(&thirds, &[size(px(320.), px(180.))], ROOM),
        Some(size(px(960.) + gap, px(180.)))
    );
    // Too big for the screen, scaled down.
    let wide = Node::Split(
        Axis::Row,
        vec![
            part(1., Node::Block(a)),
            part(1., Node::Block(b)),
            part(1., Node::Block(c)),
        ],
    );
    let fitted = arranged_size(&wide, &cells, ROOM).unwrap();
    assert!(fitted.width <= ROOM.width, "{fitted:?}");
    assert_eq!(arranged_size(&wide, &[], ROOM), None);
}

#[test]
fn nothing_known_leaves_the_window_be() {
    assert_eq!(grid_size(&[], 2, 2, ROOM), None);
}

#[gpui::test]
fn a_framed_window_is_sized_with_its_margins(cx: &mut gpui::TestAppContext) {
    use gpui::{Decorations, Tiling};

    use crate::testing;
    use ui::theme::frame::EDGE;

    let (_, mut cx) = testing::start(cx);
    let content = size(px(640.), px(360.));
    let sized = |cx: &mut gpui::VisualTestContext, tiling: Tiling| {
        cx.simulate_decorations(Decorations::Client { tiling });
        cx.update(|window, cx| screen::set_content_size(window, content, cx));
        cx.run_until_parked();
        cx.update(|window, _| window.bounds().size)
    };
    assert_eq!(
        sized(&mut cx, Tiling::default()),
        size(content.width + EDGE * 2., content.height + EDGE * 2.)
    );
    let left_half = Tiling {
        top: true,
        bottom: true,
        left: true,
        right: false,
    };
    assert_eq!(
        sized(&mut cx, left_half),
        size(content.width + EDGE, content.height)
    );
}

#[gpui::test]
fn showing_video_only_a_window_is_sized_without_the_toolbar_which_it_takes_back_after(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::VisualTestContext;

    use crate::player_window::tests::open;
    use crate::testing;

    let (window, mut cx) = testing::start(cx);
    let video_only = |on: bool, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
    };
    let size_now = |cx: &mut VisualTestContext| cx.update(|window, _| window.bounds().size);
    // Near its least height, it sheds less than the toolbar's as it's
    // turned on; sized for its videos, all of it, which it takes back.
    cx.simulate_resize(size(px(900.), WINDOW_MIN_SIZE.height + px(10.)));
    video_only(true, &mut cx);
    open(window, &mut cx, &["tone.m4a"], false);
    cx.executor().advance_clock(FIT_POLL);
    cx.run_until_parked();
    let width = AUDIO_WINDOW_SIZE.width.max(WINDOW_MIN_SIZE.width);
    assert_eq!(size_now(&mut cx), size(width, AUDIO_WINDOW_SIZE.height));
    video_only(false, &mut cx);
    let with_toolbar = AUDIO_WINDOW_SIZE.height + TOOLBAR_SPACE;
    assert_eq!(size_now(&mut cx), size(width, with_toolbar));
}

#[gpui::test]
fn arranged_by_hand_a_window_is_sized_for_its_videos_as_they_are(cx: &mut gpui::TestAppContext) {
    use gpui::{Entity, VisualTestContext};

    use crate::player_window::arrangement::Side;
    use crate::player_window::tests::open;
    use crate::testing;

    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["tone.m4a", "tune.flac"], false);
    let (ids, cell) = window
        .read_with(&cx, |player_window, cx| {
            let ids: Vec<EntityId> = player_window.blocks.iter().map(Entity::entity_id).collect();
            (ids, shown_size(player_window.blocks[0].read(cx)))
        })
        .unwrap();
    assert_eq!(cell, Some(AUDIO_WINDOW_SIZE), "each its own window's size");
    let matched = |cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.match_video_size(window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        cx.update(|window, _| window.bounds().size)
    };
    let side_by_side = matched(&mut cx);
    assert!(
        side_by_side.width > side_by_side.height,
        "in a row: {side_by_side:?}"
    );
    // One that floats takes no room of the other's, here or by hand.
    let float = |cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, _, cx| {
                assert!(player_window.float_block(ids[1], |_| {}, cx));
            })
            .unwrap();
    };
    float(&mut cx);
    let alone = size(
        WINDOW_MIN_SIZE.width,
        AUDIO_WINDOW_SIZE.height + TOOLBAR_SPACE,
    );
    assert_eq!(matched(&mut cx), alone);

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.place_block(ids[1], ids[0], Side::Below, cx)
        })
        .unwrap();
    let stacked = matched(&mut cx);
    assert!(
        stacked.height > stacked.width,
        "one over the other: {stacked:?}"
    );
    float(&mut cx);
    assert_eq!(matched(&mut cx), alone);
}

/// A stream that says nothing, its server taking what's asked and never
/// answering, holds a window's sizing for a file opened with it as long
/// as the window waits by its clock, and not a moment longer: then it's
/// sized for the file it knows.
#[gpui::test]
fn a_window_waits_for_a_stream_saying_nothing_only_so_long(cx: &mut gpui::TestAppContext) {
    use std::net::TcpListener;

    use gpui::{AppContext, VisualTestContext};

    use crate::player_window::PlayerWindowHandle;
    use crate::testing;
    use media::Source;

    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/clip.mp4", silent.local_addr().unwrap());
    let (window, mut cx) = testing::start(cx);
    let size_now = |cx: &mut VisualTestContext| cx.update(|window, _| window.bounds().size);
    let before = size_now(&mut cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            let file = Source::File(testing::fixture("clip.mp4"));
            player_window.open_sources(vec![file, Source::Url(url)], cx)
        })
        .unwrap();
    // The blocks, and those that know their media.
    fn known(window: PlayerWindowHandle, cx: &impl AppContext) -> (usize, usize) {
        window
            .read_with(cx, |player_window, cx| {
                let blocks = &player_window.blocks;
                let known = blocks.iter().filter(|b| b.read(cx).player().is_known());
                (blocks.len(), known.count())
            })
            .unwrap()
    }
    testing::wait_until(&mut cx, |cx| known(window, cx) == (2, 1));

    cx.executor().advance_clock(FIT_WAIT - FIT_POLL * 2);
    cx.run_until_parked();
    assert_eq!(known(window, &cx), (2, 1));
    assert_eq!(size_now(&mut cx), before, "waiting for the stream");
    cx.executor().advance_clock(FIT_POLL * 2);
    cx.run_until_parked();
    assert_ne!(size_now(&mut cx), before, "sized for the file");
    drop(silent);
}
