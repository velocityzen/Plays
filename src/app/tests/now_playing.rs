//! What plays, as the AirPlay speakers are told it.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::api::Invocation;
use crate::cast::fake::FakeTarget;
use crate::cast::{Casting, Shows};
use crate::player_window::{PlayerWindowHandle, all};
use crate::testing::{self, fixture};

/// A window with `path` open in it, once it knows what the file holds,
/// ticked since: all of it told.
fn opened(cx: &mut TestAppContext, path: PathBuf) -> (PlayerWindowHandle, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![path], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        cx.read(|cx| {
            let blocks = all::views(cx);
            blocks
                .first()
                .is_some_and(|block| block.read(cx).player().is_known())
        })
    });
    testing::caught_up(&mut cx, testing::STEP);
    (window, cx)
}

/// What the app's output was told plays, once it's told something.
fn told(cx: &mut VisualTestContext) -> NowPlaying {
    let mut told = None;
    testing::wait_until(cx, |cx| {
        told = cx.read(|cx| AudioEngine::shown(None, cx));
        told.is_some()
    });
    told.unwrap()
}

/// A sound with tags is told by them: its title, its artist, its album,
/// and how far through it is.
#[gpui::test]
fn a_sound_in_front_is_told_by_its_tags(cx: &mut TestAppContext) {
    let (_window, mut cx) = opened(cx, fixture("tune.flac"));
    let told = told(&mut cx);
    assert_eq!(told.title, "Tone");
    assert_eq!(told.artist.as_deref(), Some("Plays"));
    assert_eq!(told.album.as_deref(), Some("Fixtures"));
    assert_eq!(told.artwork, None);
    let progress = told.progress.expect("its length");
    assert!(progress.duration > 0.0, "{progress:?}");
}

/// A sound with no tags is told by its file's name, with the cover beside
/// it as the file holds it; paused, it's told so.
#[gpui::test]
fn a_sound_in_front_is_told_by_its_name_with_its_cover(cx: &mut TestAppContext) {
    let (_window, mut cx, block) = testing::playing_with_a_cover(cx, "now-playing-cover");
    testing::play_until(&mut cx, |cx| {
        cx.read(|cx| AudioEngine::shown(None, cx))
            .is_some_and(|told| told.playing)
    });
    let told_now = told(&mut cx);
    assert_eq!(told_now.title, "tone");
    assert_eq!(told_now.artist, None);
    let file = cx.read(|cx| block.read(cx).file().unwrap().with_file_name("cover.png"));
    let artwork = told_now.artwork.expect("its cover");
    assert_eq!(artwork.kind, "image/png");
    assert_eq!(&artwork.bytes[..], &std::fs::read(file).unwrap()[..]);
    assert!(
        told_now
            .progress
            .is_some_and(|progress| progress.speed == 1.0)
    );

    TestAppContext::update(&cx, |cx| {
        api::run(Invocation::new("block.playback.pause"), cx)
    })
    .unwrap();
    testing::wait_until(&mut cx, |cx| {
        cx.read(|cx| AudioEngine::shown(None, cx))
            .is_some_and(|told| !told.playing)
    });
    let paused = told(&mut cx);
    assert!(
        paused
            .progress
            .is_some_and(|progress| progress.speed == 0.0)
    );
    assert_eq!(paused.artwork, Some(artwork), "the same cover");
}

fn something() -> NowPlaying {
    NowPlaying {
        title: "Something".into(),
        ..NowPlaying::default()
    }
}

/// Nothing is told while the window in front plays nothing.
#[gpui::test]
fn nothing_is_told_for_an_empty_window_in_front(cx: &mut TestAppContext) {
    let (_window, cx) = testing::start(cx);
    TestAppContext::update(&cx, |cx| {
        AudioEngine::show(None, Some(something()), cx);
        look(cx);
        assert_eq!(AudioEngine::shown(None, cx), None);
    });
}

/// Nothing is told while what plays in front has no sound.
#[gpui::test]
fn nothing_is_told_for_a_video_without_sound_in_front(cx: &mut TestAppContext) {
    let (_window, cx) = opened(cx, fixture("clip-no-duration.mkv"));
    TestAppContext::update(&cx, |cx| {
        AudioEngine::show(None, Some(something()), cx);
        look(cx);
        assert_eq!(AudioEngine::shown(None, cx), None);
    });
}

/// What plays in front is told while its sound plays here, and no longer
/// once it casts: its sound plays where it casts to.
#[gpui::test]
fn what_plays_in_front_is_told_no_longer_once_it_casts(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    TestAppContext::update(&cx, |cx| {
        cx.set_global(Casting::local(vec![Arc::new(fake.clone())]))
    });
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(told(&mut cx).playing);

    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    testing::wait_until(&mut cx, |_| !fake.screen(&tv).lock().calls.is_empty());
    testing::tick(window, &mut cx);
    cx.run_until_parked();
    assert_eq!(cx.read(|cx| AudioEngine::shown(None, cx)), None);
}
