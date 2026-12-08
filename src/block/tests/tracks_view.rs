use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::Value;

use crate::api::{self, Invocation};
use crate::block::Block;
use crate::media::tests::forced_media;
use crate::testing::{self, checked, click, hover, shows};

/// The menu of tracks, opened over `block`.
fn menu(cx: &mut VisualTestContext) {
    hover(cx, "block-0");
    click(cx, "tracks");
    assert!(shows(cx, "track-0"), "it opens");
}

#[gpui::test]
fn bitmap_subtitles_showing_have_a_row_for_their_forced_events_alone(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![forced_media()], cx)
        })
        .unwrap();
    let block = |cx: &mut VisualTestContext| -> Option<Entity<Block>> {
        window
            .read_with(cx, |player_window, _| {
                player_window.players().first().cloned()
            })
            .unwrap()
    };
    let alone = testing::wait_until(&mut cx, |cx| {
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        block(cx).is_some_and(|view| view.read_with(cx, |view, _| view.shows_forced_alone()))
    });
    assert!(alone, "the audio's pictures show, forced");
    let block = block(&mut cx).unwrap();
    let name = block.read_with(&cx, |view, _| view.id().to_string());
    cx.update(|_, cx| api::intercept(cx));

    menu(&mut cx);
    assert!(checked(&mut cx, "forced"), "below the subtitles, checked");
    click(&mut cx, "forced");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| api::recorded(cx)),
        [Invocation::new("block.subtitles.forced.toggle")
            .with_args(Value::Null)
            .on_block(name)]
    );
    assert!(!shows(&mut cx, "forced"), "the menu closes");

    // Hidden, they have none.
    block.update(&mut cx, |view, cx| view.turn_subtitles(|_| false, cx));
    let hidden = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| !view.shows_subtitles())
    });
    assert!(hidden);
    menu(&mut cx);
    assert!(!shows(&mut cx, "forced"));
}

#[gpui::test]
fn a_videos_audio_and_subtitles_each_end_in_a_row_adding_a_file(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip-one-key.mp4")], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    let name = block.read_with(&cx, |view, _| view.id().to_string());
    cx.update(|_, cx| api::intercept(cx));

    // Without any of its own.
    for (row, command) in [
        ("add-audio-file", "block.audio.add_file"),
        ("add-subtitle-file", "block.subtitles.add_file"),
    ] {
        hover(&mut cx, "block-0");
        click(&mut cx, "tracks");
        assert!(shows(&mut cx, "add-audio-file"));
        assert!(shows(&mut cx, "add-subtitle-file"));
        click(&mut cx, row);
        cx.run_until_parked();
        assert_eq!(
            cx.update(|_, cx| api::recorded(cx)),
            [Invocation::new(command)
                .with_args(Value::Null)
                .on_block(&name)]
        );
        assert!(!shows(&mut cx, row), "the menu closes");
    }

    // A sound file has nothing to add to.
    block.update(&mut cx, |view, cx| {
        view.play_instead(testing::fixture("tone.m4a"), cx)
    });
    let opened = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| {
            view.player().info().is_some_and(|info| !info.has_video)
        })
    });
    assert!(opened, "it opens");
    hover(&mut cx, "block-0");
    assert!(shows(&mut cx, "block-0"));
    assert!(!shows(&mut cx, "tracks"), "no menu");
}
