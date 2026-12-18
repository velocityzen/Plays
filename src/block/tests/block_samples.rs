//! A long song put in `ignore/`, running straight into the next file.

use gpui::{TestAppContext, VisualTestContext};

use super::tests::{ahead, opened};
use super::*;
use crate::settings::{Save, SeveralFiles};
use crate::testing::{self, fixture, ignored};

/// A song, minutes long.
const SONG: &str = "01 Рэп больше не кал.m4a";

#[gpui::test]
fn a_long_song_opens_the_next_ahead_over_its_last_seconds_alone(cx: &mut TestAppContext) {
    let Some(song) = ignored(SONG) else {
        return;
    };
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.autoplay = false;
            s.several_files = SeveralFiles::Playlist;
        });
    });
    let next = fixture("tune.flac");
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![song, next.clone()], cx)
        })
        .unwrap();
    let block = opened(window, &mut cx);
    assert_eq!(ahead(&block, &mut cx), None, "minutes from its end");
    let duration = block.read_with(&cx, |view, _| view.duration().expect("its length"));
    let at = |time: f64, cx: &mut VisualTestContext| {
        block.update(cx, |view, _| view.seek(Seconds(time)));
        ahead(&block, cx).map(|(source, _)| source)
    };
    assert_eq!(at(duration - AHEAD - 1.0, &mut cx), None, "before them");
    assert_eq!(
        at(duration - AHEAD + 1.0, &mut cx),
        Some(Source::File(next)),
        "over them"
    );
    assert_eq!(
        at(duration - AHEAD - 1.0, &mut cx),
        None,
        "let go of, sought back"
    );
}
