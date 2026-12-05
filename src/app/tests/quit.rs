//! What the app does as it starts and quits.

use std::fs;
use std::path::Path;

use gpui::TestAppContext;

use super::{AudioEngine, keep_progress, set_up};
use crate::files::Folder;
use crate::progress::{self, Note, Progress};
use crate::settings::Settings;
use crate::ui::fade::Fades;
use crate::ui::theme::motion::{FADE_IN, FADE_OUT};

/// Its panels, menus and tooltips fade in and out as it starts.
#[gpui::test]
fn the_app_fades_what_shows_and_hides(cx: &mut TestAppContext) {
    cx.update(|cx| {
        set_up(cx, Settings::default(), AudioEngine::start_silent, |_| {
            Vec::new()
        });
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
