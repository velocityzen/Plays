//! A file opens with its audio and subtitles in the first languages
//! Settings prefer that it has, and with the tracks picked in it before,
//! kept with where it was left.

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::open;
use crate::api::{self, Invocation};
use crate::block::Block;
use crate::media::picking::Picked;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture};

/// clip-languages.mkv's English and German audio tracks.
const ENGLISH_AUDIO: usize = 1;
const GERMAN_AUDIO: usize = 2;
/// Its English and French subtitles.
const ENGLISH_SUBTITLES: usize = 3;
const FRENCH_SUBTITLES: usize = 4;

/// `window`'s first block.
fn block(window: PlayerWindowHandle, cx: &VisualTestContext) -> Entity<Block> {
    window
        .read_with(cx, |player_window, _| player_window.players()[0].clone())
        .unwrap()
}

/// The audio and subtitle tracks `block` plays.
fn playing(block: &Entity<Block>, cx: &VisualTestContext) -> (Option<usize>, Option<usize>) {
    block.read_with(cx, |view, _| {
        let info = view.player().info().expect("known");
        (info.audio_track, info.subtitle_track)
    })
}

/// Open clip-languages.mkv in `window`, and say what it plays.
fn opened(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
) -> (Option<usize>, Option<usize>) {
    open(window, cx, &["clip-languages.mkv"], false);
    playing(&block(window, cx), cx)
}

/// Close `window`'s blocks, which leaves where their files were.
fn close_all(window: PlayerWindowHandle, cx: &mut VisualTestContext) {
    window
        .update(cx, |player_window, _, cx| player_window.close_all(cx))
        .unwrap();
    cx.run_until_parked();
}

/// Prefer `audio` and `subtitles`, as Settings → Audio and Subtitles do.
fn prefer(audio: &[&str], subtitles: &[&str], cx: &mut VisualTestContext) {
    let codes = |languages: &[&str]| languages.iter().map(|&l| l.to_owned()).collect();
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.languages.audio = codes(audio);
            s.languages.subtitles = codes(subtitles);
        });
    });
}

/// Run `command` with `args` on `block`, as its menus do.
fn on(block: &Entity<Block>, command: &str, args: Value, cx: &mut VisualTestContext) {
    let name = block.read_with(cx, |view, _| view.id().to_string());
    TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).with_args(args).on_block(name), cx)
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn a_file_opens_in_the_first_languages_preferred_it_has(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    assert_eq!(
        opened(window, &mut cx),
        (Some(ENGLISH_AUDIO), None),
        "as the file has it, with none preferred"
    );
    close_all(window, &mut cx);

    prefer(&["ita", "ger"], &["fre"], &mut cx);
    assert_eq!(
        opened(window, &mut cx),
        (Some(GERMAN_AUDIO), Some(FRENCH_SUBTITLES))
    );
    close_all(window, &mut cx);

    prefer(&["eng"], &["spa", "eng"], &mut cx);
    assert_eq!(
        opened(window, &mut cx),
        (Some(ENGLISH_AUDIO), Some(ENGLISH_SUBTITLES))
    );
}

#[gpui::test]
fn the_tracks_picked_in_a_file_play_again_as_it_opens_again(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    prefer(&["eng"], &[], &mut cx);
    assert_eq!(opened(window, &mut cx), (Some(ENGLISH_AUDIO), None));
    let first = block(window, &cx);
    on(
        &first,
        "block.audio.select_track",
        json!({"number": 2}),
        &mut cx,
    );
    on(
        &first,
        "block.subtitles.select_track",
        json!({"number": 2}),
        &mut cx,
    );
    close_all(window, &mut cx);
    assert_eq!(
        opened(window, &mut cx),
        (Some(GERMAN_AUDIO), Some(FRENCH_SUBTITLES)),
        "as picked, over the language preferred"
    );

    // Hidden, they stay hidden, whatever's preferred.
    on(
        &block(window, &cx),
        "block.subtitles.toggle",
        json!({}),
        &mut cx,
    );
    close_all(window, &mut cx);
    prefer(&["eng"], &["eng"], &mut cx);
    assert_eq!(opened(window, &mut cx), (Some(GERMAN_AUDIO), None));
    close_all(window, &mut cx);

    // Kept only while files resume where they were left.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.resume_files = false));
    assert_eq!(
        opened(window, &mut cx),
        (Some(ENGLISH_AUDIO), Some(ENGLISH_SUBTITLES)),
        "as Settings prefer"
    );
}

#[gpui::test]
fn a_file_played_instead_opens_with_its_own_tracks(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    prefer(&["ger"], &["fre"], &mut cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let block = block(window, &cx);
    let play_instead = |file: &str, cx: &mut VisualTestContext| {
        block.update(cx, |view, cx| view.play_instead(fixture(file), cx));
        let known = testing::wait_until(cx, |cx| {
            block.read_with(cx, |view, _| {
                view.player().is_known() && view.player().subtitles_settled()
            })
        });
        assert!(known, "{file} didn't open");
        playing(&block, cx)
    };
    assert_eq!(
        play_instead("clip-languages.mkv", &mut cx),
        (Some(GERMAN_AUDIO), Some(FRENCH_SUBTITLES)),
        "as Settings prefer"
    );
    on(
        &block,
        "block.audio.select_track",
        json!({"number": 1}),
        &mut cx,
    );
    on(&block, "block.subtitles.select_track", json!({}), &mut cx);

    play_instead("clip.mp4", &mut cx);
    let picked = block.read_with(&cx, |view, _| view.progress().map(|note| note.kept.picked));
    assert_eq!(picked, Some(Picked::default()), "none picked in this one");
    assert_eq!(
        play_instead("clip-languages.mkv", &mut cx),
        (Some(ENGLISH_AUDIO), None),
        "as picked in it before"
    );
}
