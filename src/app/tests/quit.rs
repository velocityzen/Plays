//! What the app does as it starts and quits.

use std::fs;
use std::path::Path;

use gpui::{App, TestAppContext};

use super::{
    keep_progress, open_at_launch, quit_with_last_window, reopened, set_up, set_up_for_tests,
};
use crate::audio::AudioEngine;
use crate::files::Folder;
use crate::media::Source;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::progress::{self, Note, Progress};
use crate::settings::window::SettingsView;
use crate::settings::{Save, Settings};
use crate::testing::fixture;
use crate::ui::fade::Fades;
use crate::ui::theme::layout::WINDOW_SIZE;
use crate::ui::theme::motion::{FADE_IN, FADE_OUT};

/// Its panels, menus and tooltips fade in and out as it starts.
#[gpui::test]
fn the_app_fades_what_shows_and_hides(cx: &mut TestAppContext) {
    cx.update(|cx| {
        set_up(
            cx,
            Settings::default(),
            AudioEngine::start_silent,
            |_| Vec::new(),
            crate::receiving::nowhere,
        );
        assert_eq!(Fades::get(cx), Fades::UI);
        assert_eq!(cx.tooltip_fades(), (FADE_IN, FADE_OUT));
    });
}

/// Places waiting to be written off the UI thread are written as the app
/// quits, which won't wait for a thread.
#[gpui::test]
fn places_waiting_are_written_as_the_app_quits(cx: &mut TestAppContext) {
    let folder = Folder::for_test("app-quit-places");
    cx.update(|cx| {
        cx.set_global(folder.clone());
        cx.set_global(Settings::default());
        cx.set_global(Progress::load(&folder));
        keep_progress(cx);
        let note = Note {
            file: Path::new("/videos/movie.mkv").to_owned(),
            position: 600.0,
            duration: 7200.0,
            kept: Default::default(),
        };
        progress::note([note], true, cx);
    });
    cx.quit();
    let saved = fs::read_to_string(folder.file("progress.json").unwrap()).unwrap();
    assert!(saved.contains("movie.mkv"), "{saved}");
}

/// The player windows open, and how many files each plays.
fn windows(cx: &mut TestAppContext) -> Vec<usize> {
    cx.run_until_parked();
    cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(PlayerWindowHandle::of)
            .filter_map(|window| window.read(cx).ok().map(|w| w.players().len()))
            .collect()
    })
}

fn close(window: PlayerWindowHandle, cx: &mut TestAppContext) {
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

fn close_all(cx: &mut TestAppContext) {
    let all = cx.update(|cx| {
        (cx.windows().into_iter())
            .filter_map(PlayerWindowHandle::of)
            .collect::<Vec<_>>()
    });
    for window in all {
        close(window, cx);
    }
}

fn set(cx: &mut TestAppContext, change: impl FnOnce(&mut Settings)) {
    cx.update(|cx| Settings::update(cx, Save::Later, change));
}

#[gpui::test]
fn launched_with_nothing_to_open_an_empty_window_opens_as_settings_say(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    cx.update(|cx| open_at_launch(Vec::new(), cx));
    assert_eq!(windows(cx), [0], "an empty window");
    close_all(cx);

    set(cx, |s| s.empty_window_at_launch = false);
    cx.update(|cx| open_at_launch(Vec::new(), cx));
    assert_eq!(windows(cx), [0; 0], "none");
    // Launched to open a file, a window opens for it, whatever they say.
    let clip = Source::File(fixture("clip.mp4"));
    cx.update(|cx| open_at_launch(vec![clip], cx));
    assert_eq!(windows(cx), [1], "the file's");
}

#[gpui::test]
fn closing_the_last_player_window_quits_as_settings_say(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    cx.update(quit_with_last_window);
    let open = |cx: &mut TestAppContext| {
        cx.update(|cx| PlayerWindow::open_window(WINDOW_SIZE, cx).unwrap())
    };
    let (first, second) = (open(cx), open(cx));
    close(first, cx);
    assert_eq!(cx.quits(), 0, "another is open");
    // The Settings window doesn't keep it running.
    cx.update(SettingsView::open_window);
    close(second, cx);
    assert_eq!(cx.quits(), 1, "the last one closed");

    set(cx, |s| s.quit_with_last_window = false);
    let third = open(cx);
    close(third, cx);
    assert_eq!(cx.quits(), 1, "it keeps running");
}

#[gpui::test]
fn closing_settings_with_no_player_window_open_leaves_the_app_running(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    set(cx, |s| s.empty_window_at_launch = false);
    cx.update(|cx| open_at_launch(Vec::new(), cx));
    cx.update(quit_with_last_window);
    cx.update(SettingsView::open_window);
    cx.run_until_parked();
    let settings = (cx.update(|cx| cx.windows()).into_iter())
        .find(|&window| PlayerWindowHandle::of(window).is_none())
        .expect("the Settings window");
    settings
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.quits(), 0, "no player window closed");

    let window = cx.update(|cx| PlayerWindow::open_window(WINDOW_SIZE, cx).unwrap());
    close(window, cx);
    assert_eq!(cx.quits(), 1, "the last player window closed");
}

#[gpui::test]
fn closing_the_empty_window_opened_at_launch_quits(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    cx.update(|cx| open_at_launch(Vec::new(), cx));
    cx.update(quit_with_last_window);
    close_all(cx);
    assert_eq!(cx.quits(), 1);
}

#[gpui::test]
fn launched_again_with_no_window_open_it_opens_one(cx: &mut TestAppContext) {
    cx.update(set_up_for_tests);
    let launched_again = |cx: &mut TestAppContext| cx.update(|cx: &mut App| reopened(cx));
    launched_again(cx);
    assert_eq!(windows(cx), [0], "an empty window");
    launched_again(cx);
    assert_eq!(windows(cx), [0], "none more, with one open");
}
