//! The "all" commands, run in one window, reach every block in every
//! window, so a block popped out onto another screen stays with the
//! others. Closing all is a window's own, as are Play and Pause Window.

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::Value;

use super::{open, times, wait_for_frames};
use crate::api::{self, Error, Invocation};
use crate::block::Block;
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings};
use crate::testing::{self, click, press, wait_until};
use crate::time::Seconds;
use crate::ui::theme::layout::WINDOW_SIZE;

/// A window in front with `clip.mp4`, and another behind it with
/// `clip-ip.mkv`, two seconds each at 25 frames a second; both paused,
/// the first at 1.2 seconds and the other at 0.4, on their way there from
/// the first frame, which shows.
fn two_windows(
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, PlayerWindowHandle, VisualTestContext) {
    let (front, mut visual) = testing::start(cx);
    let back = cx
        .update(|cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    visual.run_until_parked();
    open(front, &mut visual, &["clip.mp4"], false);
    open(back, &mut visual, &["clip-ip.mkv"], false);
    // Shown as a window ticked by a player's nudge shows it: a frame at a
    // time a later seek goes to, though not that seek's.
    testing::wait_in_window(&mut visual, |cx| {
        [front, back].iter().all(|&window| {
            window.update(cx, |_, window, _| window.refresh()).unwrap();
            times(window, cx)
                .iter()
                .all(|&(_, frame, _)| frame.is_some())
        })
    });
    for (window, time) in [(front, 1.2), (back, 0.4)] {
        view(window, &visual).update(&mut visual, |view, _| {
            view.pause();
            view.seek(Seconds(time));
        });
    }
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    (front, back, visual)
}

/// The player in `window`'s one block.
fn view(window: PlayerWindowHandle, cx: &VisualTestContext) -> Entity<Block> {
    window
        .read_with(cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap()
}

/// Run `invocation` as a deferred command does, outside any window's
/// update.
fn run(cx: &mut VisualTestContext, invocation: Invocation) -> Result<Value, Error> {
    let done = TestAppContext::update(cx, |cx| api::run(invocation, cx));
    cx.run_until_parked();
    done
}

/// Whether the blocks in `windows` play, in order.
fn playing(windows: &[PlayerWindowHandle], cx: &VisualTestContext) -> Vec<bool> {
    windows
        .iter()
        .map(|&window| view(window, cx).read_with(cx, |view, _| view.player().is_playing()))
        .collect()
}

#[gpui::test]
fn syncing_and_stepping_all_reach_the_blocks_in_every_window(cx: &mut TestAppContext) {
    let (front, back, mut cx) = two_windows(cx);

    click(&mut cx, "block-0");
    press(&mut cx, "j");
    wait_for_frames(front, &mut cx, 1.2);
    wait_for_frames(back, &mut cx, 1.2);

    press(&mut cx, "alt-shift-right");
    wait_for_frames(front, &mut cx, 1.24);
    wait_for_frames(back, &mut cx, 1.24);
    press(&mut cx, "alt-shift-left");
    wait_for_frames(front, &mut cx, 1.2);
    wait_for_frames(back, &mut cx, 1.2);

    // Synced to a block named in the other window, playing as it does.
    let named = view(back, &cx).read_with(&cx, |view, _| view.id().to_string());
    view(back, &cx).update(&mut cx, |view, _| {
        view.seek(Seconds(0.2));
        view.play();
    });
    run(
        &mut cx,
        Invocation::new("block.playback.sync_all").on_block(named),
    )
    .unwrap();
    assert_eq!(playing(&[front, back], &cx), [true, true]);
    let (first, second) = (times(front, &cx)[0].0, times(back, &cx)[0].0);
    assert!(
        first < 1.0 && (first - second).abs() < 0.1,
        "together, where the one named was: {first} and {second}"
    );
}

#[gpui::test]
fn playing_seeking_and_the_sound_of_all_reach_every_window(cx: &mut TestAppContext) {
    let (front, back, mut cx) = two_windows(cx);
    let windows = [front, back];

    // One plays, in the window behind: Play/Pause All pauses it.
    view(back, &cx).update(&mut cx, |view, _| view.play());
    press(&mut cx, "shift-space");
    assert_eq!(playing(&windows, &cx), [false, false]);
    press(&mut cx, "shift-space");
    assert_eq!(playing(&windows, &cx), [true, true]);
    run(&mut cx, Invocation::new("app.playback.pause")).unwrap();
    assert_eq!(playing(&windows, &cx), [false, false]);
    run(&mut cx, Invocation::new("app.playback.play")).unwrap();
    assert_eq!(playing(&windows, &cx), [true, true]);
    run(&mut cx, Invocation::new("app.playback.pause")).unwrap();

    run(&mut cx, Invocation::new("app.playback.restart")).unwrap();
    wait_for_frames(front, &mut cx, 0.0);
    wait_for_frames(back, &mut cx, 0.0);
    // With no seek on its way, each skips at once.
    press(&mut cx, "shift-right");
    for window in windows {
        let (position, ..) = times(window, &cx)[0];
        assert!(position > 0.5, "skipped, at {position}");
    }

    let sound = |cx: &VisualTestContext| {
        windows
            .iter()
            .map(|&window| {
                view(window, cx).read_with(cx, |view, _| {
                    let player = view.player();
                    (player.volume(), player.is_muted())
                })
            })
            .collect::<Vec<_>>()
    };
    let before = sound(&cx);
    run(&mut cx, Invocation::new("app.audio.volume_down")).unwrap();
    let after = sound(&cx);
    for (before, after) in before.iter().zip(&after) {
        assert!(
            after.0 < before.0,
            "each turned down: {before:?} to {after:?}"
        );
    }
    run(&mut cx, Invocation::new("app.audio.mute.toggle")).unwrap();
    assert!(sound(&cx).iter().all(|&(_, muted)| muted), "all muted");
}

#[gpui::test]
fn closing_all_is_a_windows_own_and_the_rest_take_no_window(cx: &mut TestAppContext) {
    let (front, back, mut cx) = two_windows(cx);
    let name = front
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    let aimed = run(
        &mut cx,
        Invocation::new("app.playback.play").in_window(name.clone()),
    );
    assert!(
        matches!(aimed, Err(Error::BadArgs { .. })),
        "every window's, not one: {aimed:?}"
    );

    run(&mut cx, Invocation::new("block.close_all").in_window(name)).unwrap();
    let blocks = |window: PlayerWindowHandle, cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| player_window.blocks().len())
            .unwrap()
    };
    assert_eq!((blocks(front, &cx), blocks(back, &cx)), (0, 1));
}

#[gpui::test]
fn play_and_pause_set_a_block_or_a_window_as_asked_whatever_it_was(cx: &mut TestAppContext) {
    let (front, back, mut cx) = two_windows(cx);
    let windows = [front, back];
    let block = view(front, &cx).read_with(&cx, |view, _| view.id().to_string());
    let window = |window: PlayerWindowHandle, cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| player_window.id().to_string())
            .unwrap()
    };

    // Twice each: the second finds it so already, and leaves it.
    for _ in 0..2 {
        run(
            &mut cx,
            Invocation::new("block.playback.play").on_block(block.clone()),
        )
        .unwrap();
        assert_eq!(playing(&windows, &cx), [true, false]);
    }
    for _ in 0..2 {
        run(
            &mut cx,
            Invocation::new("block.playback.pause").on_block(block.clone()),
        )
        .unwrap();
        assert_eq!(playing(&windows, &cx), [false, false]);
    }

    // A window's blocks, not the other's.
    for _ in 0..2 {
        let play = Invocation::new("window.playback.play").in_window(window(back, &cx));
        run(&mut cx, play).unwrap();
        assert_eq!(playing(&windows, &cx), [false, true]);
    }
    run(&mut cx, Invocation::new("block.playback.play")).unwrap();
    for _ in 0..2 {
        let pause = Invocation::new("window.playback.pause").in_window(window(back, &cx));
        run(&mut cx, pause).unwrap();
        assert_eq!(playing(&windows, &cx), [true, false]);
    }
}

#[gpui::test]
fn forced_subtitles_alone_turn_where_bitmap_subtitles_show(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    // French text in the other, which shows whole.
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.languages.subtitles = vec!["fre".to_owned()]
        });
    });
    let paths = vec![
        crate::media::tests::forced_media(),
        testing::fixture("clip-languages.mkv"),
    ];
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let blocks = |cx: &mut VisualTestContext| {
        window
            .read_with(cx, |player_window, _| player_window.blocks().to_vec())
            .unwrap()
    };
    wait_until(&mut cx, |cx| {
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        let blocks = blocks(cx);
        blocks.len() == 2
            && blocks[0].read_with(cx, |view, _| view.shows_forced_alone())
            && blocks[1].read_with(cx, |view, _| view.shows_subtitles())
    });
    let [pictures, text] = <[_; 2]>::try_from(blocks(&mut cx)).unwrap();
    let seen = |cx: &mut VisualTestContext| {
        let pictures = pictures.read_with(cx, |view, _| (view.shows_forced_alone(), view.noted()));
        let text = text.read_with(cx, |view, _| (view.shows_subtitles(), view.noted()));
        (pictures, text)
    };

    run(&mut cx, Invocation::new("window.subtitles.forced.toggle")).unwrap();
    assert_eq!(
        seen(&mut cx),
        ((false, Some("All subtitles".to_owned())), (true, None)),
        "the text left as it is"
    );
    run(&mut cx, Invocation::new("window.subtitles.forced.toggle")).unwrap();
    assert_eq!(
        seen(&mut cx),
        (
            (true, Some("Forced subtitles only".to_owned())),
            (true, None)
        )
    );
}
