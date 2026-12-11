use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::api::Invocation;
use crate::settings::SeveralFiles;
use crate::testing::{self, click, open_settings};

#[gpui::test]
fn turning_the_next_episode_off_and_on_sets_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let on =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().play_next_episode);
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "next-episode");
    assert!(on(&mut settings), "on by default");
    click(&mut settings, "next-episode");
    assert!(!on(&mut settings), "off");
    click(&mut settings, "next-episode");
    assert!(on(&mut settings), "on again");
}

#[gpui::test]
fn turning_the_countdown_to_the_next_episode_off_and_on_sets_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let on = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().next_episode_countdown)
    };
    let next_episode =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().play_next_episode);
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "countdown");
    assert!(on(&mut settings), "on by default");
    click(&mut settings, "countdown");
    assert!(!on(&mut settings), "off");
    assert!(next_episode(&mut settings), "going on to it, still");
    click(&mut settings, "countdown");
    assert!(on(&mut settings), "on again");
}

#[gpui::test]
fn several_files_open_together_in_turn_or_in_a_window_each_as_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let picked =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().several_files);
    click(&mut settings, "pane-Playback");
    assert_eq!(picked(&mut settings), SeveralFiles::Together, "by default");
    let width = settings.update(|window, _| window.viewport_size().width);
    let last = testing::find(&mut settings, "several-files-A window each");
    assert!(last.right() <= width, "{last:?} in {width:?}");
    click(&mut settings, "several-files-A window each");
    assert_eq!(picked(&mut settings), SeveralFiles::Windows);
    click(&mut settings, "several-files-One after another");
    assert_eq!(picked(&mut settings), SeveralFiles::Playlist);
    click(&mut settings, "several-files-Together");
    assert_eq!(picked(&mut settings), SeveralFiles::Together);
}

#[gpui::test]
fn playing_sound_files_without_gaps_is_turned_off_and_on(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let on = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().gapless);
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "gapless");
    assert!(on(&mut settings), "on by default");
    click(&mut settings, "gapless");
    assert!(!on(&mut settings), "off");
    click(&mut settings, "gapless");
    assert!(on(&mut settings), "on again");

    // Set to what isn't on or off, it's left as it was.
    let set = Invocation::new("app.settings.set")
        .with_args(serde_json::json!({"key": "gapless", "value": "always"}));
    let done = TestAppContext::update(&settings, |cx| crate::api::run(set, cx));
    assert!(done.is_err(), "refused: {done:?}");
    assert!(on(&mut settings), "left on");
}

#[gpui::test]
fn resuming_in_a_playlist_is_set_only_while_files_resume(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let on = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let settings = cx.global::<Settings>();
            (settings.resume_files, settings.resume_in_playlists)
        })
    };
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "resume-in-playlists");
    assert_eq!(on(&mut settings), (true, true), "on by default");
    click(&mut settings, "resume-in-playlists");
    assert_eq!(on(&mut settings), (true, false), "off");
    click(&mut settings, "resume-in-playlists");
    assert_eq!(on(&mut settings), (true, true), "on again");

    // Greyed out while files don't resume.
    click(&mut settings, "resume");
    click(&mut settings, "resume-in-playlists");
    assert_eq!(on(&mut settings), (false, true), "left as it was");
    click(&mut settings, "resume");
    click(&mut settings, "resume-in-playlists");
    assert_eq!(on(&mut settings), (true, false), "set again");
}
