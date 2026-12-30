use std::net::TcpListener;

use gpui::{Decorations, Entity, TestAppContext, Tiling, VisualTestContext, px};

use super::*;
use crate::block::Block;
use crate::player_window::PlayerWindowHandle;
use crate::player_window::arrangement::Side;
use crate::player_window::fit::FIT_POLL;
use crate::player_window::tests::open;
use crate::settings::Save;
use crate::testing;
use media::Source;
use media::framing::{ASPECT_RATIOS, CROPS};
use ui::theme::frame::EDGE;

const START: Size<Pixels> = size(px(1000.), px(700.));

/// Lock windows to their media, or no longer, as Settings does.
fn lock(on: bool, cx: &mut VisualTestContext) {
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.lock_to_media = on));
    settle(cx);
}

/// Let the window go to the size it asked for, as a system would, and how
/// big it is then.
fn settle(cx: &mut VisualTestContext) -> Size<Pixels> {
    cx.run_until_parked();
    let size = cx.update(|window, _| window.bounds().size);
    cx.simulate_resize(size);
    cx.run_until_parked();
    size
}

/// How big the window's grid is, the window `size` big: under its toolbar,
/// where that takes up room.
fn grid(size: Size<Pixels>) -> Size<Pixels> {
    gpui::size(size.width, size.height - TOOLBAR_SPACE)
}

/// Whether the grids of windows `a` and `b` big take up about as much.
fn as_big(a: Size<Pixels>, b: Size<Pixels>) -> bool {
    (area(grid(a)) / area(grid(b)) - 1.).abs() < 0.01
}

/// The user drags the window to `to` and lets go: how big it is then.
fn drag(to: Size<Pixels>, cx: &mut VisualTestContext) -> Size<Pixels> {
    cx.simulate_drag_resize(&[to]);
    settle(cx)
}

fn blocks(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<Entity<Block>> {
    window
        .read_with(cx, |player_window, _| player_window.blocks.clone())
        .unwrap()
}

/// How wide each block's picture is to its height, then its cell as drawn.
fn shapes(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Vec<(f32, Size<Pixels>)> {
    let ratios: Vec<f32> = (blocks(window, cx).iter())
        .map(|block| block.read_with(cx, |block, _| picture(block).unwrap_or(1.)))
        .collect();
    let selectors = ["block-0", "block-1", "block-2"];
    (ratios.into_iter().zip(selectors))
        .map(|(ratio, selector)| (ratio, testing::find(cx, selector).size))
        .collect()
}

/// No picture shows bars a pixel wide or more in its cell.
#[track_caller]
fn no_bars(window: PlayerWindowHandle, cx: &mut VisualTestContext) {
    for (ratio, cell) in shapes(window, cx) {
        let (across, down) = (
            (cell.width - cell.height * ratio).abs(),
            (cell.height - cell.width / ratio).abs(),
        );
        assert!(across.min(down) < px(1.), "{ratio} in {cell:?}");
    }
}

/// A window with `files` open in it, `START` big, not locked.
fn with(files: &[&str], cx: &mut TestAppContext) -> (PlayerWindowHandle, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, files, false);
    cx.executor().advance_clock(FIT_POLL);
    settle(&mut cx);
    cx.simulate_resize(START);
    cx.run_until_parked();
    (window, cx)
}

fn change(
    window: PlayerWindowHandle,
    at: usize,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut Block, &mut Context<Block>),
) -> Size<Pixels> {
    let block = blocks(window, cx)[at].clone();
    block.update(cx, change);
    settle(cx)
}

#[gpui::test]
fn a_window_is_any_size_till_its_locked_and_again_after(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["clip.mp4"], cx);
    assert_eq!(cx.update(|window, _| window.bounds().size), START);
    let any = size(px(900.), px(800.));
    assert_eq!(drag(any, &mut cx), any, "not till it's turned on");

    lock(true, &mut cx);
    no_bars(window, &mut cx);
    let locked = cx.update(|window, _| window.bounds().size);
    assert!(as_big(locked, any), "{locked:?}");
    // By a side, the bottom, then a corner.
    let wide = drag(size(px(1200.), locked.height), &mut cx);
    assert_eq!(wide.width, px(1200.));
    no_bars(window, &mut cx);
    let low = drag(size(wide.width, px(450.)), &mut cx);
    assert_eq!(low.height, px(450.));
    no_bars(window, &mut cx);
    drag(size(px(700.), px(700.)), &mut cx);
    no_bars(window, &mut cx);
    let least = drag(size(px(10.), px(10.)), &mut cx);
    assert!(least.width >= WINDOW_MIN_SIZE.width && least.height >= WINDOW_MIN_SIZE.height);
    no_bars(window, &mut cx);

    lock(false, &mut cx);
    assert_eq!(cx.update(|window, _| window.bounds().size), least);
    assert_eq!(drag(any, &mut cx), any);
}

#[gpui::test]
fn each_video_gets_a_cell_of_its_own_shape(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["shapes/wide.mp4", "shapes/turned.mp4"], cx);
    lock(true, &mut cx);
    let [(wide, first), (tall, second)] = shapes(window, &mut cx)[..] else {
        panic!("two blocks");
    };
    assert!(wide > 1. && tall < 1., "one wide, one tall");
    assert!(first.width > second.width && first.height == second.height);
    no_bars(window, &mut cx);
    let size = cx.update(|window, _| window.bounds().size);
    drag(size + gpui::size(px(150.), px(0.)), &mut cx);
    no_bars(window, &mut cx);

    // Put one under the other, they're as wide as each other.
    let ids = blocks(window, &cx)
        .iter()
        .map(Entity::entity_id)
        .collect::<Vec<_>>();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.place_block(ids[1], ids[0], Side::Below, cx);
        })
        .unwrap();
    settle(&mut cx);
    no_bars(window, &mut cx);
    let cells = shapes(window, &mut cx);
    assert_eq!(cells[0].1.width, cells[1].1.width);

    // The one closed gives up its room.
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.close(ids[1], cx)
        })
        .unwrap();
    settle(&mut cx);
    assert_eq!(shapes(window, &mut cx).len(), 1);
    no_bars(window, &mut cx);
}

#[gpui::test]
fn a_picture_turned_or_cropped_reshapes_the_window_and_back_as_it_was(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["clip.mp4"], cx);
    lock(true, &mut cx);
    let screen = cx.update(|window, cx| screen::room(window, cx));
    // As tall as the screen, too tall for it turned: smaller then, but as
    // it was after.
    let before = drag(size(START.width, screen.height), &mut cx);
    let turned = change(window, 0, &mut cx, |block, cx| block.rotate(1, cx));
    assert!(turned.width < turned.height && turned.height <= screen.height);
    assert!(area(turned) < area(before), "{turned:?} of {before:?}");
    no_bars(window, &mut cx);
    let back = change(window, 0, &mut cx, |block, cx| block.rotate(-1, cx));
    assert!(same(back, before), "{back:?}, and {before:?} before");

    // Sized by the user meanwhile, it's about as big as that.
    change(window, 0, &mut cx, |block, cx| block.rotate(1, cx));
    let small = drag(size(px(480.), px(500.)), &mut cx);
    let back = change(window, 0, &mut cx, |block, cx| block.rotate(-1, cx));
    assert!(as_big(back, small), "{back:?}, and {small:?} before");

    let square = |block: &mut Block, cx: &mut Context<Block>| {
        block.set_aspect_ratio(Some(ASPECT_RATIOS[0]), cx);
    };
    let squared = change(window, 0, &mut cx, square);
    assert_eq!(grid(squared).width, grid(squared).height);
    for crop in CROPS {
        change(window, 0, &mut cx, |block, cx| {
            block.set_crop(Some(crop), cx)
        });
        no_bars(window, &mut cx);
    }
}

#[gpui::test]
fn turned_and_back_before_it_got_there_it_goes_back(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["clip.mp4"], cx);
    lock(true, &mut cx);
    let before = cx.update(|window, _| window.bounds().size);
    let block = blocks(window, &cx)[0].clone();
    block.update(&mut cx, |block, cx| block.rotate(1, cx));
    cx.run_until_parked();
    // On its way still, near where it was.
    cx.simulate_resize(before);
    block.update(&mut cx, |block, cx| block.rotate(-1, cx));
    assert!(same(settle(&mut cx), before));
    let taken = window
        .read_with(&cx, |player_window, _| player_window.lock.taken.unwrap())
        .unwrap();
    assert!(taken.shape.has(taken.size) && same(taken.size, grid(before)));
}

#[gpui::test]
fn sound_alone_leaves_a_window_any_size_and_beside_video_is_square(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["tone.m4a"], cx);
    lock(true, &mut cx);
    assert_eq!(cx.update(|window, _| window.bounds().size), START);
    let any = size(px(900.), px(500.));
    assert_eq!(drag(any, &mut cx), any);

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip.mp4")], cx);
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        let known = |block: &Entity<Block>| block.read_with(cx, |b, _| b.player().is_known());
        let blocks = window
            .read_with(cx, |player_window, _| player_window.blocks.clone())
            .unwrap();
        blocks.len() == 2 && blocks.iter().all(known)
    });
    cx.executor().advance_clock(FIT_POLL);
    settle(&mut cx);
    no_bars(window, &mut cx);
    let (_, sound) = shapes(window, &mut cx)[0];
    assert!((sound.width - sound.height).abs() < px(1.), "{sound:?}");
}

#[gpui::test]
fn opened_locked_a_window_shows_its_videos_at_their_own_size(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    lock(true, &mut cx);
    open(
        window,
        &mut cx,
        &["shapes/wide.mp4", "shapes/turned.mp4"],
        false,
    );
    cx.executor().advance_clock(FIT_POLL);
    let opened = settle(&mut cx);
    no_bars(window, &mut cx);
    let own = |at: usize, cx: &VisualTestContext| {
        blocks(window, cx)[at].read_with(cx, |block, _| shown_size(block).unwrap())
    };
    let cells = shapes(window, &mut cx);
    for (at, (_, cell)) in cells.iter().enumerate() {
        let own = own(at, &cx);
        assert!(cell.height + px(1.) >= own.height, "{cell:?} of {own:?}");
    }
    let least = drag(size(px(10.), px(10.)), &mut cx);
    assert_eq!(least, opened, "small as they are, as small as it can be");

    // The user's to size then, till Match Video Size.
    drag(opened + size(px(200.), px(0.)), &mut cx);
    window
        .update(&mut cx, |player_window, window, cx| {
            player_window.match_video_size(window, cx);
        })
        .unwrap();
    assert_eq!(settle(&mut cx), opened);
}

#[gpui::test]
fn resized_while_its_file_opens_a_window_takes_its_shape_as_big_as_it_is(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    lock(true, &mut cx);
    open(window, &mut cx, &["clip.mp4"], false);
    // No shape is known yet: it's as the user drags it.
    let wide = size(px(1200.), px(500.));
    assert_eq!(drag(wide, &mut cx), wide);
    cx.executor().advance_clock(FIT_POLL);
    let taken = settle(&mut cx);
    assert!(as_big(taken, wide), "{taken:?}");
    no_bars(window, &mut cx);
    // And holds it.
    let taller = drag(taken + size(px(0.), px(90.)), &mut cx);
    assert!(taller.width > taken.width, "{taller:?}");
    no_bars(window, &mut cx);
}

#[gpui::test]
fn the_next_file_reshapes_the_window_once_its_known(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["clip.mp4"], cx);
    lock(true, &mut cx);
    let before = change(window, 0, &mut cx, |block, cx| block.rotate(1, cx));
    let block = blocks(window, &cx)[0].clone();
    let known = |cx: &mut TestAppContext| block.read_with(cx, |b, _| b.player().is_known());

    // As it was, till it says what it is.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/clip.mp4", silent.local_addr().unwrap());
    block.update(&mut cx, |block, cx| {
        block.open_in_place(Source::Url(url), Default::default(), cx);
    });
    assert_eq!(settle(&mut cx), before);
    let wider = drag(before + size(px(60.), px(0.)), &mut cx);
    assert!(wider.height > before.height, "{wider:?} of {before:?}");
    assert!(!known(&mut cx));

    let next = Source::File(testing::fixture("shapes/wide.mp4"));
    block.update(&mut cx, |block, cx| {
        block.open_in_place(next, Default::default(), cx)
    });
    testing::wait_until(&mut cx, known);
    testing::tick(window, &mut cx);
    let after = settle(&mut cx);
    assert!(after.width > after.height, "wide again: {after:?}");
    no_bars(window, &mut cx);
}

#[gpui::test]
fn a_window_full_screen_or_zoomed_takes_the_shape_once_its_out(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["clip.mp4"], cx);
    let toggles: [fn(&Window); 2] = [Window::toggle_fullscreen, Window::zoom_window];
    for toggle in toggles {
        lock(false, &mut cx);
        cx.simulate_resize(START);
        cx.update(|window, _| toggle(window));
        lock(true, &mut cx);
        change(window, 0, &mut cx, |block, cx| block.rotate(1, cx));
        assert_eq!(cx.update(|window, _| window.bounds().size), START);
        cx.update(|window, _| {
            toggle(window);
            window.refresh();
        });
        settle(&mut cx);
        assert_ne!(cx.update(|window, _| window.bounds().size), START);
        no_bars(window, &mut cx);
        change(window, 0, &mut cx, |block, cx| block.rotate(-1, cx));
    }
}

#[gpui::test]
fn videos_too_wide_for_the_screen_in_any_size_leave_the_window_any(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["clip.mp4"; 4], cx);
    // Side by side, each as wide as can be.
    let all = blocks(window, &cx);
    for pair in all.windows(2) {
        let (left, right) = (pair[0].entity_id(), pair[1].entity_id());
        window
            .update(&mut cx, |player_window, _, cx| {
                player_window.place_block(right, left, Side::Right, cx);
            })
            .unwrap();
    }
    let widest = ASPECT_RATIOS.last().copied();
    for at in 0..all.len() {
        change(window, at, &mut cx, |block, cx| {
            block.set_aspect_ratio(widest, cx);
        });
    }
    lock(true, &mut cx);
    assert_eq!(cx.update(|window, _| window.bounds().size), START);
    let any = size(px(900.), px(600.));
    assert_eq!(drag(any, &mut cx), any);

    // Fewer, one of them square, fit.
    let last = all[3].entity_id();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.close(last, cx)
        })
        .unwrap();
    change(window, 0, &mut cx, |block, cx| {
        block.set_aspect_ratio(Some(ASPECT_RATIOS[0]), cx);
    });
    no_bars(window, &mut cx);
}

#[gpui::test]
fn a_block_maximized_alone_gives_the_window_its_shape(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["shapes/wide.mp4", "shapes/turned.mp4"], cx);
    lock(true, &mut cx);
    let both = cx.update(|window, _| window.bounds().size);
    let id = blocks(window, &cx)[0].entity_id();
    let maximize = |id: Option<EntityId>, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, _, cx| {
                player_window.maximized = id;
                player_window.blocks_changed(cx);
            })
            .unwrap();
        settle(cx)
    };
    let alone = maximize(Some(id), &mut cx);
    let cell = testing::find(&mut cx, "block-0").size;
    let ratio = blocks(window, &cx)[0].read_with(&cx, |block, _| picture(block).unwrap());
    assert!((cell.width - cell.height * ratio).abs() < px(ratio.max(1.)));
    assert_ne!(alone, both);
    let back = maximize(None, &mut cx);
    assert!(same(back, both), "{back:?}, and {both:?} before");
}

#[gpui::test]
fn a_window_drawing_its_own_frame_holds_the_shape_inside_it(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["clip.mp4"], cx);
    cx.simulate_decorations(Decorations::Client {
        tiling: Tiling::default(),
    });
    lock(true, &mut cx);
    no_bars(window, &mut cx);
    let now = cx.update(|window, _| window.bounds().size);
    let wide = drag(size(now.width + px(100.), now.height), &mut cx);
    assert_eq!(wide.width, now.width + px(100.));
    no_bars(window, &mut cx);
    let cell = testing::find(&mut cx, "block-0").size;
    assert_eq!(cell.width, wide.width - EDGE * 2.);
    lock(false, &mut cx);
    lock(true, &mut cx);
    let again = cx.update(|window, _| window.bounds().size);
    assert!(same(again, wide), "{again:?}, and {wide:?} before");

    // Tiled, its size is the compositor's.
    let tiling = Tiling {
        left: true,
        ..Tiling::default()
    };
    cx.simulate_decorations(Decorations::Client { tiling });
    change(window, 0, &mut cx, |block, cx| block.rotate(1, cx));
    assert_eq!(cx.update(|window, _| window.bounds().size), wide);
}

#[gpui::test]
fn showing_video_only_and_back_its_grid_stays_as_big(cx: &mut TestAppContext) {
    let (window, mut cx) = with(&["clip.mp4"], cx);
    lock(true, &mut cx);
    let video_only = |on: bool, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx);
            })
            .unwrap();
        settle(cx)
    };
    // As small as it goes too, where it can't shed the toolbar's height.
    for to in [size(px(1000.), px(600.)), size(px(10.), px(10.))] {
        let before = drag(to, &mut cx);
        video_only(true, &mut cx);
        no_bars(window, &mut cx);
        let after = video_only(false, &mut cx);
        no_bars(window, &mut cx);
        assert!(same(after, before), "{after:?}, and {before:?} before");
    }
}
