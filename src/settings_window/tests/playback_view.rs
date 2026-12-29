use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::progress::{Kept, Note};
use crate::settings::{PlaylistRows, Save, SeveralFiles, TimeDuration, TimePrecision, TimeShown};
use crate::testing::{self, click, open_settings, press};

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

/// It changes files of the user, so only they turn it on.
#[cfg(target_os = "macos")]
#[gpui::test]
fn details_in_get_info_are_off_until_turned_on(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let on =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().get_info_details);
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "get-info-details");
    assert!(!on(&mut settings), "off by default");
    click(&mut settings, "get-info-details");
    assert!(on(&mut settings));
    click(&mut settings, "get-info-details");
    assert!(!on(&mut settings), "off again");
}

#[gpui::test]
fn several_files_open_as_a_playlist_blocks_or_windows_as_picked(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    let picked =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().several_files);
    click(&mut settings, "pane-Playback");
    assert_eq!(picked(&mut settings), SeveralFiles::Together, "by default");
    let width = settings.update(|window, _| window.viewport_size().width);
    let last = testing::find(&mut settings, "several-files-Windows");
    assert!(last.right() <= width, "{last:?} in {width:?}");
    click(&mut settings, "several-files-Windows");
    assert_eq!(picked(&mut settings), SeveralFiles::Windows);
    click(&mut settings, "several-files-Playlist");
    assert_eq!(picked(&mut settings), SeveralFiles::Playlist);
    click(&mut settings, "several-files-Blocks");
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
    // Tall enough for both switches, each in a group of its own.
    settings.simulate_resize(gpui::size(gpui::px(720.), gpui::px(4000.)));
    click(&mut settings, "pane-Playback");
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
fn clearing_the_saved_file_settings_asks_first(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let movie = std::path::Path::new("/videos/movie.mkv");
    let place = |cx: &mut VisualTestContext| cx.update(|_, cx| progress::recall(movie, false, cx));
    let note = Note {
        file: movie.to_owned(),
        position: 600.0,
        duration: 7200.0,
        kept: Kept::default(),
    };
    cx.update(|_, cx| progress::note([note], false, cx));
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "clear-saved-file-settings");

    click(&mut settings, "clear-saved-file-settings");
    let (question, _) = settings.pending_prompt().expect("it asks");
    assert!(question.contains("all files"), "{question}");
    settings.simulate_prompt_answer("Cancel");
    settings.run_until_parked();
    assert_eq!(place(&mut settings), Some(600.0), "Cancel leaves them be");

    click(&mut settings, "clear-saved-file-settings");
    settings.simulate_prompt_answer("Clear");
    settings.run_until_parked();
    assert_eq!(place(&mut settings), None);
    assert!(settings.update(|_, cx| cx.global::<Settings>().resume_files));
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
fn a_playlists_settings_are_in_its_group_under_the_seek_bars(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    // Tall enough for every row.
    settings.simulate_resize(gpui::size(gpui::px(720.), gpui::px(4000.)));
    click(&mut settings, "pane-Playback");
    let title = (testing::painted(&mut settings).iter())
        // Under the choice of the same name.
        .rfind(|(text, _)| text == "Playlist")
        .map(|(_, at)| at.bottom())
        .expect("its group's title");
    for row in ["resume", "time-ends"] {
        let at = testing::find(&mut settings, row).bottom();
        assert!(at < title, "{row} at {at:?}, under {title:?}");
    }
    let mut above = title;
    for row in ["playlist-rows", "gapless", "resume-in-playlists"] {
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
        .any(|(text, _)| text == "Show duration as");
    assert!(titled, "the row titled Show duration as");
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

/// How a playlist's rows are set to show, and what's typed for a pattern.
fn rows(cx: &mut VisualTestContext) -> PlaylistRows {
    cx.update(|_, cx| cx.global::<Settings>().playlist_rows.clone())
}

/// Whether `text` is in what the pane shows.
fn says(cx: &mut VisualTestContext, text: &str) -> bool {
    let shown: Vec<String> = testing::painted(cx)
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect();
    shown.join(" ").contains(text)
}

#[gpui::test]
fn a_playlists_rows_show_as_picked_and_custom_by_a_pattern_typed(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    click(&mut settings, "pane-Playback");
    testing::scroll_to(&mut settings, "playlist-rows");
    assert_eq!(rows(&mut settings).format, RowFormat::TitleArtist);
    assert!(says(&mut settings, "Such as: Teardrop  Massive Attack"));
    for (selector, format) in [
        ("playlist-rows-File name", RowFormat::FileName),
        ("playlist-rows-Title", RowFormat::Title),
        (
            "playlist-rows-Title, artist and album",
            RowFormat::TitleArtistAlbum,
        ),
        ("playlist-rows-Title and artist", RowFormat::TitleArtist),
    ] {
        click(&mut settings, "playlist-rows");
        click(&mut settings, selector);
        assert_eq!(rows(&mut settings).format, format);
        assert!(!testing::shows(&mut settings, "playlist-pattern"));
        assert!(!testing::shows(&mut settings, selector), "its menu closed");
    }

    click(&mut settings, "playlist-rows");
    click(&mut settings, "playlist-rows-Custom");
    testing::scroll_to(&mut settings, "playlist-pattern");
    let first = PlaylistRows::default().pattern;
    assert_eq!(rows(&mut settings).pattern, first);
    click(&mut settings, "playlist-pattern");
    press(&mut settings, "secondary-a");
    settings.simulate_input("{title} ({year})");
    assert!(says(&mut settings, "Teardrop (1998)"), "as it's typed");
    assert_eq!(rows(&mut settings).pattern, first, "not as it's typed");
    press(&mut settings, "enter");
    assert_eq!(rows(&mut settings).pattern, "{title} ({year})");

    // Typed and left, it's taken; set elsewhere, it shows here.
    press(&mut settings, "secondary-a");
    settings.simulate_input("{file}");
    click(&mut settings, "playlist-rows");
    click(&mut settings, "playlist-rows-Title");
    assert_eq!(rows(&mut settings).pattern, "{file}", "on leaving it");
    settings.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.playlist_rows = PlaylistRows {
                format: RowFormat::Custom,
                pattern: "{year}".to_owned(),
            };
        });
    });
    settings.run_until_parked();
    let typed = settings.update(|window, cx| {
        let view = window.root::<SettingsView>().flatten().unwrap();
        let field = view.read(cx).row_pattern.as_ref().unwrap();
        field.typed(cx).to_owned()
    });
    assert_eq!(typed, "{year}");
}
