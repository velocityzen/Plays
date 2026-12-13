use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::api::Invocation;
use crate::settings::{SeveralFiles, TimeDuration, TimePrecision, TimeShown};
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

#[gpui::test]
fn turning_the_frame_preview_off_and_on_sets_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let on = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().seek_preview);
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "seek-preview");
    assert!(on(&mut settings), "on by default");
    click(&mut settings, "seek-preview");
    assert!(!on(&mut settings), "off");
    click(&mut settings, "seek-preview");
    assert!(on(&mut settings), "on again");

    // Set to what isn't on or off, it's left as it was.
    let set = Invocation::new("app.settings.set")
        .with_args(serde_json::json!({"key": "seek_preview", "value": "sometimes"}));
    let done = TestAppContext::update(&settings, |cx| crate::api::run(set, cx));
    assert!(done.is_err(), "refused: {done:?}");
    assert!(on(&mut settings), "left on");
}

#[gpui::test]
fn the_seek_bars_settings_are_in_its_group_under_the_rest(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    // Tall enough for every row.
    settings.simulate_resize(gpui::size(gpui::px(720.), gpui::px(4000.)));
    click(&mut settings, "pane-Playback");
    let painted = testing::painted(&mut settings);
    let (_, title) = (painted.iter())
        .find(|(text, _)| text == "Seek bar")
        .expect("its group's title");
    let title = title.bottom();
    let step = testing::find(&mut settings, "seek-step-5 s");
    assert!(step.bottom() < title, "the arrow keys' step above it");
    let mut above = title;
    for row in [
        "seek-preview",
        "chapter-marks",
        "time-precision-Seconds",
        "time-duration-Total",
        "time-ends",
    ] {
        let at = testing::find(&mut settings, row).top();
        assert!(at > above, "{row} at {at:?}, over {above:?}");
        above = at;
    }
}

#[gpui::test]
fn how_the_time_shows_is_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let shown = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().time);
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "time-ends");
    assert_eq!(shown(&mut settings), TimeShown::default(), "as it was");
    let titled = testing::painted(&mut settings)
        .iter()
        .any(|(text, _)| text == "Duration");
    assert!(titled, "the row titled Duration");
    let width = settings.update(|window, _| window.viewport_size().width);
    let last = testing::find(&mut settings, "time-precision-Frames");
    assert!(last.right() <= width, "{last:?} in {width:?}");
    click(&mut settings, "time-precision-Milliseconds");
    click(&mut settings, "time-duration-Time left");
    click(&mut settings, "time-ends");
    let picked = TimeShown {
        precision: TimePrecision::Milliseconds,
        duration: TimeDuration::Left,
        ends: true,
    };
    assert_eq!(shown(&mut settings), picked);
    click(&mut settings, "time-precision-Frames");
    assert_eq!(shown(&mut settings).precision, TimePrecision::Frames);
    click(&mut settings, "time-precision-Seconds");
    click(&mut settings, "time-duration-Total");
    click(&mut settings, "time-ends");
    assert_eq!(shown(&mut settings), TimeShown::default());
}
