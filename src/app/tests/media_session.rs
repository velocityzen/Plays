//! What the media controls of the system show, and what they ask for.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use futures::channel::mpsc::UnboundedSender;
use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::api::events::{self, Event, Scope};
use crate::cast::fake::FakeTarget;
use crate::cast::{Casting, Shows};
use crate::testing::{self, fixture};
use media::testing::made::media_folder;

/// Media controls that note what they show.
#[derive(Clone, Default)]
struct Noted {
    shown: Rc<RefCell<Vec<Option<Showing>>>>,
    closed: Rc<Cell<bool>>,
}

impl Controls for Noted {
    fn show(&mut self, showing: Option<&Showing>) {
        self.shown.borrow_mut().push(showing.cloned());
    }

    fn close(self: Box<Self>) -> Task<()> {
        self.closed.set(true);
        Task::ready(())
    }
}

impl Noted {
    /// What they show now.
    fn now(&self) -> Option<Showing> {
        self.shown.borrow().last().cloned().flatten()
    }

    /// How often they were told.
    fn count(&self) -> usize {
        self.shown.borrow().len()
    }

    /// Wait until they show what `is` wants, the players ticked meanwhile.
    fn wait_for(&self, cx: &mut VisualTestContext, is: impl Fn(&Showing) -> bool) -> Showing {
        testing::play_until(cx, |_| self.now().is_some_and(|showing| is(&showing)));
        self.now().unwrap()
    }
}

/// A window with `paths` open in it, the media controls, and what sends
/// their commands.
fn opened(
    paths: Vec<PathBuf>,
    cx: &mut TestAppContext,
) -> (
    PlayerWindowHandle,
    VisualTestContext,
    Noted,
    UnboundedSender<Ask>,
) {
    let (window, mut cx) = testing::start(cx);
    let noted = Noted::default();
    let (asks, asking) = mpsc::unbounded();
    let controls = Box::new(noted.clone());
    TestAppContext::update(&cx, |cx| start_with(controls, asking, cx));
    if !paths.is_empty() {
        window
            .update(&mut cx, |player_window, _, cx| {
                player_window.open_paths(paths, cx)
            })
            .unwrap();
    }
    (window, cx, noted, asks)
}

/// The block in `window`.
fn first(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Entity<Block> {
    window
        .read_with(cx, |player_window, _| player_window.all_blocks()[0].clone())
        .unwrap()
}

fn run(cx: &mut VisualTestContext, invocation: Invocation) {
    TestAppContext::update(cx, |cx| api::run(invocation, cx)).unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn a_song_shows_by_its_tags_and_whether_it_plays(cx: &mut TestAppContext) {
    let (_window, mut cx, noted, _asks) = opened(vec![fixture("tune.flac")], cx);
    let showing = noted.wait_for(&mut cx, |showing| showing.now.playing);
    assert_eq!(showing.now.title, "Tone");
    assert_eq!(showing.now.artist.as_deref(), Some("Plays"));
    assert_eq!(showing.now.album.as_deref(), Some("Fixtures"));
    assert_eq!(showing.kind, Kind::Sound);
    assert!(!showing.live);
    assert_eq!(showing.speed, 1.0);
    let progress = showing.now.progress.expect("its length");
    assert!(progress.duration > 0.0 && progress.speed == 1.0);

    run(&mut cx, Invocation::new("block.playback.pause"));
    let paused = noted.wait_for(&mut cx, |showing| !showing.now.playing);
    assert_eq!(paused.now.progress.expect("its length").speed, 0.0);
    assert_eq!(paused.track, showing.track);
}

/// A video shows even with no sound, unlike on a speaker.
#[gpui::test]
fn a_video_shows_by_its_name(cx: &mut TestAppContext) {
    let (_window, mut cx, noted, _asks) = opened(vec![fixture("clip-no-duration.mkv")], cx);
    let showing = noted.wait_for(&mut cx, |_| true);
    assert_eq!(showing.now.title, "clip-no-duration");
    assert_eq!(showing.kind, Kind::Video);
}

#[gpui::test]
fn an_empty_window_shows_nothing(cx: &mut TestAppContext) {
    let (_window, cx, noted, asks) = opened(Vec::new(), cx);
    TestAppContext::update(&cx, look);
    assert_eq!(noted.count(), 0);
    // And a media key has nothing to play.
    asks.unbounded_send(Ask::PlayPause).unwrap();
    cx.run_until_parked();
}

/// A file that can't play gives no controls.
#[gpui::test]
fn a_file_that_fails_shows_nothing(cx: &mut TestAppContext) {
    let broken = media_folder().join("media-session-broken.mp4");
    std::fs::create_dir_all(media_folder()).unwrap();
    std::fs::write(&broken, b"no video at all").unwrap();
    let (window, mut cx, noted, _asks) = opened(vec![broken], cx);
    testing::wait_until(&mut cx, |cx| {
        let blocks = window.read_with(cx, |player_window, _| player_window.all_blocks());
        cx.read(|cx| {
            (blocks.unwrap().first()).is_some_and(|block| block.read(cx).player().error().is_some())
        })
    });
    testing::tick(window, &mut cx);
    cx.run_until_parked();
    assert_eq!(noted.count(), 0);
}

/// Closing the file takes it away.
#[gpui::test]
fn a_closed_file_shows_no_longer(cx: &mut TestAppContext) {
    let (_window, mut cx, noted, _asks) = opened(vec![fixture("tune.flac")], cx);
    noted.wait_for(&mut cx, |_| true);
    run(&mut cx, Invocation::new("block.close"));
    assert!(noted.now().is_none());
}

/// A new, empty window in front doesn't take the media keys from what plays
/// behind it.
#[gpui::test]
fn what_plays_behind_an_empty_window_still_shows(cx: &mut TestAppContext) {
    let (window, mut cx, noted, asks) = opened(vec![fixture("tone.m4a")], cx);
    let before = noted.wait_for(&mut cx, |showing| showing.now.playing);
    run(&mut cx, Invocation::new("window.new"));
    let front = cx.read(|cx| api::front_window(cx).unwrap());
    assert_ne!(front, window, "the new one is in front");
    let now = noted.now().expect("still shown");
    assert_eq!(now.track, before.track);

    asks.unbounded_send(Ask::Pause).unwrap();
    cx.run_until_parked();
    let block = first(window, &mut cx);
    assert!(!cx.read(|cx| block.read(cx).is_playing()));
}

/// From one file to the next in a block, something always shows: an app
/// that shows nothing for a moment can lose the media keys.
#[gpui::test]
fn the_next_file_takes_the_place_of_the_one_before_at_once(cx: &mut TestAppContext) {
    let (_window, mut cx, noted, asks) = opened(vec![fixture("tone.m4a")], cx);
    let before = noted.wait_for(&mut cx, |showing| showing.beside.next);
    asks.unbounded_send(Ask::Next).unwrap();
    let after = noted.wait_for(&mut cx, |showing| showing.track != before.track);
    assert_eq!(after.track.block, before.track.block);
    assert_ne!(after.now.title, before.now.title);
    assert!(noted.shown.borrow().iter().all(Option::is_some));
}

/// The only file in its folder has none before it and none after it.
#[gpui::test]
fn a_file_alone_has_nothing_beside_it(cx: &mut TestAppContext) {
    let alone = testing::sound_with_a_cover("media-session-alone");
    let (_window, mut cx, noted, _asks) = opened(vec![alone], cx);
    let showing = noted.wait_for(&mut cx, |showing| showing.now.playing);
    assert_eq!(showing.beside, Beside::default());
}

/// Nothing is shown again while nothing changed, but where playback jumped
/// is, also when a loop did it.
#[gpui::test]
fn it_shows_again_only_what_changed(cx: &mut TestAppContext) {
    let (window, mut cx, noted, _asks) = opened(vec![fixture("tone.m4a")], cx);
    noted.wait_for(&mut cx, |showing| showing.now.playing);
    run(&mut cx, Invocation::new("block.playback.pause"));
    noted.wait_for(&mut cx, |showing| !showing.now.playing);
    let count = noted.count();
    TestAppContext::update(&cx, |cx| {
        look(cx);
        look(cx);
    });
    assert_eq!(noted.count(), count);

    let seek =
        |time: f64| Invocation::new("block.playback.seek").with_args(json!({ "time": time }));
    run(&mut cx, seek(0.0));
    let at = |showing: &Showing| {
        let progress = showing.now.progress.expect("its length");
        progress.position_at(Instant::now())
    };
    noted.wait_for(&mut cx, |showing| at(showing) == 0.0);
    run(&mut cx, seek(0.9));
    noted.wait_for(&mut cx, |showing| at(showing) > 0.5);

    // It is a second long: played on from there, it starts over.
    let block = first(window, &mut cx);
    block.update(&mut cx, |block, _| block.set_looping(true));
    run(&mut cx, Invocation::new("block.playback.play"));
    noted.wait_for(&mut cx, |showing| {
        showing.now.playing && showing.now.progress.is_some_and(|now| now.position < 0.5)
    });
}

/// What a TV plays shows too, and the media keys go to the TV.
#[gpui::test]
fn a_cast_block_shows_and_takes_commands(cx: &mut TestAppContext) {
    let (window, mut cx, noted, asks) = opened(vec![fixture("clip.mp4")], cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    TestAppContext::update(&cx, |cx| {
        cx.set_global(Casting::local(vec![Arc::new(fake.clone())]))
    });
    noted.wait_for(&mut cx, |showing| showing.now.playing);
    let block = first(window, &mut cx);
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    testing::play_until(&mut cx, |cx| {
        let playing = cx.read(|cx| {
            let block = block.read(cx);
            block.casting().is_some() && block.is_playing()
        });
        playing && !fake.screen(&tv).lock().calls.is_empty()
    });
    let showing = noted.now().expect("shown while it casts");
    assert_eq!(showing.now.title, "clip");

    asks.unbounded_send(Ask::Pause).unwrap();
    testing::play_until(&mut cx, |cx| cx.read(|cx| !block.read(cx).is_playing()));
    noted.wait_for(&mut cx, |showing| !showing.now.playing);
}

/// The commands say that the system sent them.
#[gpui::test]
fn the_system_is_named_as_the_source(cx: &mut TestAppContext) {
    let (window, mut cx, noted, asks) = opened(vec![fixture("tone.m4a")], cx);
    noted.wait_for(&mut cx, |showing| showing.now.playing);
    let mut told = cx.update(|_, cx| events::listen(Scope::App, false, cx));
    asks.unbounded_send(Ask::Pause).unwrap();
    cx.run_until_parked();
    let mut ran = Vec::new();
    while let Ok(Event { kind, payload, .. }) = told.try_recv() {
        if kind == "app.command_run" {
            ran.push((payload["command"].clone(), payload["source"].clone()));
        }
    }
    assert_eq!(ran, [(json!("block.playback.pause"), json!("system"))]);
    let block = first(window, &mut cx);
    assert!(!cx.read(|cx| block.read(cx).is_playing()));

    asks.unbounded_send(Ask::SetVolume(0.25)).unwrap();
    asks.unbounded_send(Ask::SetSpeed(2.0)).unwrap();
    asks.unbounded_send(Ask::SeekTo(f64::NAN)).unwrap();
    asks.unbounded_send(Ask::Raise).unwrap();
    cx.run_until_parked();
    let showing = noted.wait_for(&mut cx, |showing| showing.speed == 2.0);
    assert_eq!(showing.volume, 0.25);
}

/// As Plays quits, it leaves the media controls.
#[gpui::test]
fn quitting_takes_plays_out_of_the_controls(cx: &mut TestAppContext) {
    let (_window, mut cx, noted, _asks) = opened(vec![fixture("tone.m4a")], cx);
    noted.wait_for(&mut cx, |_| true);
    assert!(!noted.closed.get());
    TestAppContext::update(&cx, |cx| cx.shutdown());
    assert!(noted.closed.get());
}

/// What each command of the system runs, from where a block is. A number
/// that makes no sense runs nothing, and one out of range the nearest.
#[test]
fn what_the_system_asks_for_runs_its_command() {
    let at = |time: f64| json!({ "time": time });
    let volume = |volume: f64| json!({ "volume": volume });
    let speed = |speed: f64| json!({ "speed": speed });
    for (ask, name, args) in [
        (Ask::PlayPause, "block.playback.play_pause", Value::Null),
        (Ask::Play, "block.playback.play", Value::Null),
        (Ask::Pause, "block.playback.pause", Value::Null),
        (Ask::Next, "block.playback.next_file", Value::Null),
        (Ask::Previous, "block.playback.previous_file", Value::Null),
        (Ask::SeekTo(90.0), "block.playback.seek", at(90.0)),
        (Ask::SeekTo(-1.0), "block.playback.seek", at(0.0)),
        (Ask::SeekBy(15.0), "block.playback.seek", at(75.0)),
        (Ask::SeekBy(-90.0), "block.playback.seek", at(0.0)),
        (Ask::SetVolume(0.5), "block.audio.set_volume", volume(50.0)),
        (Ask::SetVolume(-1.0), "block.audio.set_volume", volume(0.0)),
        (Ask::SetVolume(1.5), "block.audio.set_volume", volume(150.0)),
        (Ask::SetVolume(7.0), "block.audio.set_volume", volume(200.0)),
        (Ask::SetSpeed(1.5), "block.playback.set_speed", speed(1.5)),
        (
            Ask::SetSpeed(100.0),
            "block.playback.set_speed",
            speed(MAX_SPEED),
        ),
        (Ask::SetSpeed(0.0), "block.playback.pause", Value::Null),
        (Ask::Raise, "window.focus", Value::Null),
        (Ask::Quit, "app.quit", Value::Null),
    ] {
        assert_eq!(run_for(ask, 60.0), Some((name, args)), "{ask:?}");
    }
    for ask in [
        Ask::SeekTo(f64::NAN),
        Ask::SeekBy(f64::INFINITY),
        Ask::SetVolume(f64::NAN),
        Ask::SetSpeed(f64::NEG_INFINITY),
    ] {
        assert_eq!(run_for(ask, 60.0), None, "{ask:?}");
    }
}
