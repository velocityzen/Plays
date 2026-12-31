use std::time::Duration;

use gpui::{
    ExternalPaths, FileDropEvent, ResizeEdge, Task, TestAppContext, Tiling, VisualTestContext,
    WindowAppearance, WindowBackgroundAppearance, point, px,
};

use super::super::tests::{in_front, next_frame, open, run_on_block, settle};
use super::{TICK_OFTEN, Ticking, keep_ticking};
use crate::api::events::{self, Scope};
use crate::player_window::{PlayerWindow, PlayerWindowHandle, TOOLBAR_SPACE};
use crate::settings::{Save, Settings, ThemeMode};
use crate::testing::{self, click, press, view_of, wait_until};
use crate::time::Seconds;
use media::chapters::Chapter;
use ui::theme::Theme;
use ui::theme::frame::{CORNER, EDGE};
use ui::theme::layout::WINDOW_SIZE;

/// With nothing in it changing by itself, a window doesn't tick, however
/// long it waits: empty, or with its block paused. A file opening or a
/// block played wakes it, to tick often again.
#[gpui::test]
fn a_window_with_nothing_changing_in_it_ticks_only_once_something_does(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let ticks = |cx: &VisualTestContext| {
        window
            .view()
            .read_with(cx, |view, _| view.hooks.ticks)
            .unwrap()
    };
    let ticking = |cx: &mut TestAppContext| {
        window
            .read_with(cx, |player_window, cx| player_window.ticking(cx))
            .unwrap()
    };
    let a_minute_on = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
    };
    cx.executor().advance_clock(TICK_OFTEN);
    cx.run_until_parked();
    assert_eq!(ticking(&mut cx), Ticking::Not, "empty");
    let empty = ticks(&cx);
    a_minute_on(&mut cx);
    assert_eq!(ticks(&cx), empty, "empty, it waits");

    open(window, &mut cx, &["clip.mp4"], true);
    assert!(ticks(&cx) > empty, "a file opening wakes it");
    assert_eq!(ticking(&mut cx), Ticking::Often, "playing");
    click(&mut cx, "block-0");
    press(&mut cx, "space");
    wait_until(&mut cx, |cx| {
        testing::tick(window, cx);
        ticking(cx) == Ticking::Not
    });
    // The tick it set while it played comes, then no more.
    a_minute_on(&mut cx);
    let paused = ticks(&cx);
    a_minute_on(&mut cx);
    assert_eq!(ticks(&cx), paused, "paused, it waits");

    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    block.update(&mut cx, |block, _| block.seek(Seconds(0.5)));
    cx.run_until_parked();
    assert!(ticks(&cx) > paused, "sent to a time, it ticks");
    wait_until(&mut cx, |cx| {
        testing::tick(window, cx);
        ticking(cx) == Ticking::Not
    });
    // Played at once, its decoder awake as it sought, nothing but playing
    // wakes it.
    let sought = ticks(&cx);
    press(&mut cx, "space");
    assert!(ticks(&cx) > sought, "played, it ticks");
    assert_eq!(ticking(&mut cx), Ticking::Often);
}

/// What a player's threads find out is taken in at once, playing or paused,
/// with no wait for the window's next tick by its timer: also as the window
/// ticks, right after the block did.
#[gpui::test]
fn a_window_takes_in_what_its_player_finds_out_without_waiting_for_its_timer(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    let setting = |count: usize, cx: &VisualTestContext| {
        let chapter = Chapter {
            start: 0.0,
            end: 1.0,
            title: None,
        };
        block.read_with(cx, |block, _| {
            (block.player()).setting_chapters(vec![chapter; count])
        })
    };
    let chapters = |cx: &VisualTestContext| {
        block.read_with(cx, |block, _| {
            block.player().info().map(|info| info.chapters.len())
        })
    };
    for (playing, count) in [(true, 1), (false, 3)] {
        block.update(&mut cx, |block, _| match playing {
            true => block.play(),
            false => block.pause(),
        });
        // What that changed is ticked for.
        cx.run_until_parked();
        setting(count, &cx)();
        assert_ne!(chapters(&cx), Some(count), "not taken in yet");
        cx.run_until_parked();
        assert_eq!(chapters(&cx), Some(count), "playing: {playing}");

        let set = setting(count + 1, &cx);
        window
            .view()
            .update(&mut cx, |view, _, _| {
                view.hooks.once_ticked = Some(Box::new(set));
            })
            .unwrap();
        // It ticks: by its timer as it plays, and nudged as it's paused.
        cx.executor().advance_clock(TICK_OFTEN);
        block.read_with(&cx, |block, _| block.player().nudge());
        cx.run_until_parked();
        assert_eq!(
            chapters(&cx),
            Some(count + 1),
            "as it ticked, playing: {playing}"
        );
    }
}

/// The events told once a clip opened in a window, `playing` or not, fails:
/// from a decoder thread, as the window waits, or right after the block ticked
/// if it plays.
fn told_as_it_fails(playing: bool, cx: &mut TestAppContext) -> Vec<&'static str> {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    if !playing {
        block.update(&mut cx, |block, _| block.pause());
    }
    let ticking = move |cx: &mut TestAppContext| {
        testing::tick(window, cx);
        window
            .read_with(cx, |player_window, cx| player_window.ticking(cx))
            .unwrap()
    };
    wait_until(&mut cx, |cx| playing || ticking(cx) == Ticking::Not);
    // The tick it set as it opened comes, then no more by its timer.
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();

    let mut heard = TestAppContext::update(&cx, |cx| events::listen(Scope::All, false, cx));
    let fail = block.read_with(&cx, |block, _| block.player().failing("the drive went"));
    if playing {
        window
            .view()
            .update(&mut cx, |view, _, _| {
                view.hooks.once_ticked = Some(Box::new(fail));
            })
            .unwrap();
        cx.executor().advance_clock(TICK_OFTEN);
    } else {
        fail();
    }
    cx.run_until_parked();
    std::iter::from_fn(|| heard.try_recv().ok())
        .map(|event| event.kind)
        .collect()
}

/// A paused file that fails is told of at once: its window doesn't tick by
/// itself, nor is it drawn.
#[gpui::test]
fn a_window_that_waits_tells_of_a_file_that_fails(cx: &mut TestAppContext) {
    assert_eq!(told_as_it_fails(false, cx), ["block.playback.failed"]);
}

/// A file that fails right after its block ticked is told of too, though its
/// window ticks no more by itself then.
#[gpui::test]
fn a_window_tells_of_a_file_that_fails_as_it_ticks(cx: &mut TestAppContext) {
    let told = told_as_it_fails(true, cx);
    assert!(told.contains(&"block.playback.failed"), "{told:?}");
}

/// What a player finds out before its window first waits for that, as one's
/// file can be known while the window still opens, is taken in as it starts to
/// wait, though the window isn't drawn again.
#[gpui::test]
fn a_new_window_hears_what_its_player_found_out_before_it_waited(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let view = window.view();
    let chapter = Chapter {
        start: 0.0,
        end: 1.0,
        title: None,
    };
    let chapters = |cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, cx| {
                let info = player_window.blocks()[0].read(cx).player().info();
                info.unwrap().chapters.len()
            })
            .unwrap()
    };
    view.update(&mut cx, |view, _, _| view._ticks = Task::ready(()))
        .unwrap();
    cx.run_until_parked();
    // Found out with nothing waiting for it, then the window starts to wait.
    view.update(&mut cx, |view, window, cx| {
        let block = view.player_window.read(cx).blocks()[0].clone();
        (block.read(cx).player()).setting_chapters(vec![chapter; 5])();
        view._ticks = keep_ticking(window, cx);
    })
    .unwrap();
    let before = chapters(&cx);
    cx.run_until_parked();
    assert_eq!((before, chapters(&cx)), (0, 5));
}

/// A window that isn't drawn, as one that's covered, still takes in what its
/// players found out, and says that there was something.
#[gpui::test]
fn a_window_that_isnt_drawn_hears_what_its_players_found_out(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip.mp4"], true);
    cx.run_until_parked();
    let chapter = Chapter {
        start: 0.0,
        end: 1.0,
        title: None,
    };
    // In one step, which it isn't drawn in.
    let heard = window.update(&mut cx, |player_window, _, cx| {
        let last = player_window.blocks().last().unwrap().clone();
        let set = (last.read(cx).player()).setting_chapters(vec![chapter; 5]);
        set();
        let heard = player_window.hear(cx);
        let info = last.read(cx).player().info();
        (heard, info.map(|info| info.chapters.len()))
    });
    assert_eq!(heard.unwrap(), (true, Some(5)));
}

#[gpui::test]
fn the_palette_over_a_playing_block_isnt_drawn_again_for_its_frames(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    run_on_block(&block, "block.playback.loop.on", &mut cx);
    press(&mut cx, "secondary-shift-p");
    cx.run_until_parked();
    let palette = window
        .view()
        .read_with(&cx, |view, cx| view.palette(cx))
        .unwrap()
        .expect("the palette is up");
    next_frame(&mut cx);

    let before = palette.read_with(&cx, |palette, _| palette.hooks.renders);
    for frame in 0..10 {
        assert!(next_frame(&mut cx), "the block asks for frame {frame}");
    }
    assert_eq!(
        palette.read_with(&cx, |palette, _| palette.hooks.renders),
        before
    );

    // It's drawn again as it changes.
    cx.simulate_input("p");
    next_frame(&mut cx);
    assert!(palette.read_with(&cx, |palette, _| palette.hooks.renders) > before);
}

#[gpui::test]
fn a_block_resting_is_drawn_again_as_the_system_changes_its_look(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    run_on_block(&block, "block.playback.pause", &mut cx);
    assert!(settle(window, &block, &mut cx), "the block rests");
    let view = view_of(window, &block, &cx);
    let before = view.read_with(&cx, |view, _| view.hooks.renders);

    cx.simulate_appearance(WindowAppearance::Dark);
    cx.run_until_parked();
    assert!(view.read_with(&cx, |view, _| view.hooks.renders) > before);
}

/// Drop `paths` on the middle of `window` as the system does: dragged in,
/// then let go.
fn drop_on(window: PlayerWindowHandle, cx: &TestAppContext, paths: Vec<std::path::PathBuf>) {
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let size = cx.update(|window, _| window.viewport_size());
    let position = point(size.width / 2., size.height / 2.);
    let paths = ExternalPaths::for_test(paths);
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
}

#[gpui::test]
fn what_s_dropped_on_a_window_plays_there_where_settings_open_in_new_windows(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.open_in_new_window = true);
    });

    drop_on(window, &cx, vec![testing::fixture("tone.m4a")]);
    let count = window
        .read_with(&cx, |player_window, _| player_window.block_count())
        .unwrap();
    assert_eq!(count, 2, "beside the other");
    let windows = cx.update(|_, cx| cx.windows().len());
    assert_eq!(windows, 1, "no new window");
}

#[gpui::test]
fn what_s_dropped_comes_in_front_its_window_and_plays_too(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    // Another window in front, then something else, as Finder is.
    let other = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    other
        .update(&mut cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    let front = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.active_window().map(|window| window.window_id()))
    };
    assert_eq!(front(&mut cx), Some(other.window_id()));
    let activations = cx.app_activations();

    drop_on(window, &cx, vec![testing::fixture("clip-ip.mkv")]);
    testing::wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.block_count() == 2)
            .unwrap()
    });
    assert_eq!(front(&mut cx), Some(window.window_id()));
    assert_eq!(cx.app_activations(), activations + 1);
    assert_eq!(in_front(window, &cx), Some(1));

    // Nothing to open: the window comes in front, its blocks as they were.
    other
        .update(&mut cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    let empty = crate::files::test_folder("dropped-nothing");
    std::fs::create_dir_all(&empty).unwrap();
    drop_on(window, &cx, vec![empty]);
    cx.run_until_parked();
    assert_eq!(front(&mut cx), Some(window.window_id()));
    assert_eq!(cx.app_activations(), activations + 2);
    assert_eq!(in_front(window, &cx), Some(1));
    assert_eq!(
        window
            .read_with(&cx, |player_window, _| player_window.block_count())
            .unwrap(),
        2
    );
}

/// Whether `window` is still open.
fn is_open(window: PlayerWindowHandle, cx: &mut TestAppContext) -> bool {
    cx.run_until_parked();
    cx.update(|cx| cx.windows().contains(&window.into()))
}

/// Close the block at `place` in `window`, as its close button does.
fn close_block(window: PlayerWindowHandle, place: usize, cx: &mut TestAppContext) {
    window
        .update(cx, |player_window, _, cx| {
            let id = player_window.blocks()[place].entity_id();
            player_window.close(id, cx);
        })
        .unwrap();
}

/// Settings with Plays running on with no window, or not.
fn quitting_with_last_window(quits: bool, cx: &mut TestAppContext) {
    cx.update(|cx| {
        Settings::update(cx, Save::Later, |s| s.quit_with_last_window = quits);
    });
}

/// A window of its own playing `files`, behind the one in front.
fn another_window(files: &[&str], cx: &mut TestAppContext) -> PlayerWindowHandle {
    let other = cx
        .update(|cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let mut other_cx = VisualTestContext::from_window(other.into(), cx);
    open(other, &mut other_cx, files, false);
    other
}

#[gpui::test]
fn where_plays_runs_on_with_no_window_a_window_closes_with_its_last_file(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    quitting_with_last_window(false, &mut cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let other = another_window(&["tone.m4a", "clip-subs.mkv"], &mut cx);

    close_block(window, 0, &mut cx);
    assert!(is_open(window, &mut cx), "a file still in it");
    close_block(window, 0, &mut cx);
    assert!(!is_open(window, &mut cx), "closed with its last file");

    // All its files at once.
    other
        .update(&mut cx, |player_window, _, cx| player_window.close_all(cx))
        .unwrap();
    assert!(!is_open(other, &mut cx), "closed with all its files");
}

#[gpui::test]
fn a_window_stays_empty_where_plays_quits_with_its_last_file_closed(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let other = another_window(&["tone.m4a", "clip-subs.mkv"], &mut cx);

    // Quitting with the last window, as Plays starts out.
    close_block(window, 0, &mut cx);
    assert!(is_open(window, &mut cx), "empty, as Plays would quit");
    other
        .update(&mut cx, |player_window, _, cx| player_window.close_all(cx))
        .unwrap();
    assert!(is_open(other, &mut cx), "empty, all its files closed");

    // Running on with none: closing nothing in an empty window leaves it be.
    quitting_with_last_window(false, &mut cx);
    window
        .update(&mut cx, |player_window, _, cx| player_window.close_all(cx))
        .unwrap();
    assert!(is_open(window, &mut cx), "nothing closed in it");
}

/// Move `window`'s block at `place` to `to`, as Move Block to Window does.
fn move_block(
    window: PlayerWindowHandle,
    place: usize,
    to: PlayerWindowHandle,
    cx: &mut TestAppContext,
) {
    let block = window
        .update(cx, |player_window, _, cx| {
            let id = player_window.blocks()[place].entity_id();
            player_window.release_block(id, cx)
        })
        .unwrap()
        .expect("its block");
    to.update(cx, |player_window, _, cx| {
        player_window.take_block(block, cx)
    })
    .unwrap();
}

#[gpui::test]
fn a_window_closes_with_its_last_block_moved_to_another_whether_plays_quits_or_not(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-ip.mkv"], false);
    let other = another_window(&["tone.m4a"], &mut cx);

    // Quitting with the last window, as Plays starts out.
    move_block(window, 0, other, &mut cx);
    assert!(is_open(window, &mut cx), "a block still in it");
    move_block(window, 0, other, &mut cx);
    assert!(!is_open(window, &mut cx), "its last block moved out");
    let moved = other
        .read_with(&cx, |player_window, _| player_window.blocks().len())
        .unwrap();
    assert_eq!(moved, 3, "to the other, still open");

    // Running on with none.
    quitting_with_last_window(false, &mut cx);
    let last = another_window(&["clip-subs.mkv"], &mut cx);
    move_block(last, 0, other, &mut cx);
    assert!(!is_open(last, &mut cx));
    assert!(is_open(other, &mut cx));
}

#[gpui::test]
fn a_window_showing_video_only_keeps_its_margin_and_handles_but_draws_no_frame(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    testing::decorated(&mut cx, Tiling::default());
    let inside = testing::find(&mut cx, "framed-window");
    let drawn = |cx: &mut VisualTestContext| {
        testing::draw(cx);
        let outlines = cx
            .update(|window, _| window.painted_borders())
            .into_iter()
            .filter(|(bounds, ..)| *bounds == inside)
            .count();
        let shadows = cx.update(|window, _| window.painted_shadows()).len();
        let buttons = ["minimize-window", "zoom-window", "close-window"]
            .into_iter()
            .filter(|button| testing::shows(cx, button))
            .count();
        (outlines, shadows, buttons)
    };
    let video_only = |on, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
    };
    assert_ne!(drawn(&mut cx), (0, 0, 0), "framed");

    video_only(true, &mut cx);
    assert_eq!(drawn(&mut cx), (0, 0, 0), "nothing of it drawn");
    assert_eq!(
        testing::find(&mut cx, "framed-window"),
        inside,
        "in its margin still"
    );
    assert_eq!(
        testing::handles_shown(&mut cx),
        testing::HANDLES,
        "which resizes it"
    );

    video_only(false, &mut cx);
    assert_ne!(drawn(&mut cx), (0, 0, 0), "framed again");
}

#[gpui::test]
fn a_handle_takes_the_press_from_the_empty_window_under_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    testing::decorated(&mut cx, Tiling::default());
    let moves = |cx: &mut VisualTestContext| {
        window
            .view()
            .read_with(cx, |view, _| view.window_moves())
            .unwrap()
    };
    // Over the empty window's rounded corner, a drag resizes the window
    // rather than moving it, as one from the empty window would.
    let by = point(px(40.), px(40.));
    testing::drag_from(&mut cx, point(EDGE + px(2.), EDGE + px(2.)), by);
    cx.run_until_parked();
    assert_eq!(cx.resized_from(), [ResizeEdge::TopLeft]);
    assert_eq!(moves(&mut cx), 0);
    // Past it, and below the toolbar where there's one, it moves.
    let past = point(CORNER + px(8.), TOOLBAR_SPACE + CORNER + px(8.));
    testing::drag_from(&mut cx, past, by);
    cx.run_until_parked();
    assert_eq!(moves(&mut cx), 1, "past the corner, it moves");
    assert_eq!(cx.resized_from(), [ResizeEdge::TopLeft]);
}

/// What the window is drawn on, as it was drawn last.
fn background(cx: &mut VisualTestContext) -> WindowBackgroundAppearance {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    cx.update(|window, _| window.background_appearance())
}

/// Whether the window fills all of itself with `color`.
fn filled(color: gpui::Hsla, cx: &mut VisualTestContext) -> bool {
    let (viewport, quads) = cx.update(|window, _| (window.viewport_size(), window.painted_quads()));
    quads.iter().any(|(bounds, background)| {
        bounds.size == viewport && *background == gpui::Background::from(color)
    })
}

#[gpui::test]
fn an_empty_window_is_on_the_systems_material_dark_or_light_as_its_theme(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    for (theme, dark) in [(ThemeMode::Dark, true), (ThemeMode::Light, false)] {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.theme = theme));
        let on = background(&mut cx);
        assert_eq!(
            on,
            WindowBackgroundAppearance::Material { dark },
            "{theme:?}"
        );
        let theme = cx.update(|window, cx| Theme::get(window, cx));
        assert!(!filled(theme.background, &mut cx), "it shows");
    }

    // With a file in it, it's opaque and black, and empty again, it's not.
    open(window, &mut cx, &["clip.mp4"], false);
    assert_eq!(background(&mut cx), WindowBackgroundAppearance::Opaque);
    assert!(filled(gpui::black(), &mut cx));
    close_block(window, 0, &mut cx);
    let on = background(&mut cx);
    assert_eq!(on, WindowBackgroundAppearance::Material { dark: false });
}

#[gpui::test]
fn an_empty_window_is_opaque_in_full_screen_and_where_the_system_blurs_nothing(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = testing::start(cx);
    let theme = cx.update(|window, cx| Theme::get(window, cx));
    let on_material =
        |cx: &mut _| matches!(background(cx), WindowBackgroundAppearance::Material { .. });
    assert!(on_material(&mut cx));

    cx.update(|window, _| window.toggle_fullscreen());
    assert_eq!(background(&mut cx), WindowBackgroundAppearance::Opaque);
    assert!(filled(theme.background, &mut cx), "in full screen");
    cx.update(|window, _| window.toggle_fullscreen());
    assert!(on_material(&mut cx), "back");

    cx.set_blurs_behind(false);
    assert_eq!(background(&mut cx), WindowBackgroundAppearance::Opaque);
    assert!(filled(theme.background, &mut cx), "with no blur");
}
