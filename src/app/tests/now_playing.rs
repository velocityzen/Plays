//! What plays, as the AirPlay speakers are told it.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use airplay::fake::{FakeReceiver, Kind};
use gpui::{Entity, TestAppContext, VisualTestContext};
use media::AudioOutput;
use media::output::{OpenError, Playing};
use plist::{Dictionary, Value as Plist};

use super::*;
use crate::api::Invocation;
use crate::api::commands::output;
use crate::audio::{self, Bluetooth, Devices, Local, Route, Speakers};
use crate::cast::fake::FakeTarget;
use crate::cast::{AppPairings, Casting, Shows};
use crate::player_window::{PlayerWindowHandle, all};
use crate::settings::{Save, Settings};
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
            let blocks = all::blocks(cx);
            blocks
                .first()
                .is_some_and(|block| block.read(cx).player().is_known())
        })
    });
    testing::wait_until_caught_up(&mut cx, testing::STEP);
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
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    assert!(told(&mut cx).playing);

    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    testing::wait_until(&mut cx, |_| !fake.screen(&tv).lock().calls.is_empty());
    testing::tick(window, &mut cx);
    cx.run_until_parked();
    assert_eq!(cx.read(|cx| AudioEngine::shown(None, cx)), None);
}

/// What each thing a speaker asks for runs, from where a block is: none
/// for the end of fast-forward, and a skip back past the start goes to it.
#[test]
fn what_a_speaker_asks_for_runs_its_command() {
    let at = |time: f64| json!({ "time": time });
    for (command, name, args) in [
        (Command::PlayPause, "block.playback.play_pause", Value::Null),
        (Command::Play, "block.playback.play", Value::Null),
        (Command::Pause, "block.playback.pause", Value::Null),
        (Command::Stop, "block.playback.pause", Value::Null),
        (Command::Next, "block.playback.next_file", Value::Null),
        (
            Command::Previous,
            "block.playback.previous_file",
            Value::Null,
        ),
        (
            Command::FastForward,
            "block.playback.seek_forward",
            Value::Null,
        ),
        (Command::Rewind, "block.playback.seek_backward", Value::Null),
        (Command::VolumeUp, "block.audio.volume_up", Value::Null),
        (Command::VolumeDown, "block.audio.volume_down", Value::Null),
        (Command::MuteToggle, "block.audio.mute.toggle", Value::Null),
        (
            Command::Seek(Duration::from_secs(90)),
            "block.playback.seek",
            at(90.0),
        ),
        (
            Command::SkipForward(Duration::from_secs(15)),
            "block.playback.seek",
            at(75.0),
        ),
        (
            Command::SkipBack(Duration::from_secs(15)),
            "block.playback.seek",
            at(45.0),
        ),
    ] {
        assert_eq!(run_for(command, 60.0), Some((name, args)), "{command:?}");
    }
    assert_eq!(run_for(Command::Resume, 60.0), None);
    let back = run_for(Command::SkipBack(Duration::from_secs(15)), 5.0);
    assert_eq!(back, Some(("block.playback.seek", at(0.0))));
}

/// The block in `window`, and whether it plays, ticked as the window does.
fn first(window: PlayerWindowHandle, cx: &mut TestAppContext) -> Entity<Block> {
    window
        .read_with(cx, |player_window, _| player_window.all_blocks()[0].clone())
        .unwrap()
}

fn plays(window: PlayerWindowHandle, cx: &mut TestAppContext) -> bool {
    testing::tick(window, cx);
    let block = first(window, cx);
    cx.read(|cx| block.read(cx).has_started())
}

/// A speaker asks the block it shows, the block in front playing through
/// it; another speaker, or one asking of a block that plays through
/// another output, changes nothing.
#[gpui::test]
fn a_speaker_asks_the_block_in_front_that_plays_through_it(cx: &mut TestAppContext) {
    let (window, mut cx) = opened(cx, fixture("tune.flac"));
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let den = AudioDevice {
        id: "airplay:den".into(),
        name: "Den".into(),
    };
    let asking = |device: Option<&AudioDevice>, command, cx: &mut VisualTestContext| {
        let device = device.cloned();
        TestAppContext::update(cx, |cx| asked(device, command, cx));
        cx.run_until_parked();
    };
    asking(Some(&den), Command::Pause, &mut cx);
    assert!(plays(window, &mut cx), "another speaker's ask is let be");
    asking(None, Command::Pause, &mut cx);
    assert!(!plays(window, &mut cx));
    asking(None, Command::PlayPause, &mut cx);
    assert!(plays(window, &mut cx));

    // Playing through the den, the app's output's speaker shows it no
    // longer, and the den's does.
    let id = first(window, &mut cx).entity_id();
    let routed = den.clone();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.set_block_sound(id, Some(routed), cx)
        })
        .unwrap();
    cx.run_until_parked();
    asking(None, Command::Pause, &mut cx);
    assert!(plays(window, &mut cx), "it plays through the den");
    asking(Some(&den), Command::Pause, &mut cx);
    assert!(!plays(window, &mut cx));
}

/// This computer's one output, its default, which plays nowhere.
fn this_computer(output: &mut AudioOutput, id: Option<&str>) -> Result<Playing, OpenError> {
    if id.is_some() {
        return Err(OpenError::Missing);
    }
    output.play_nowhere();
    Ok(Playing {
        id: None,
        name: "This computer".into(),
        rate: 48_000,
        channels: 2,
    })
}

/// The app with `speaker` found and picked as its output, the windows
/// doing what it asks, and a tone playing over and over in the window in
/// front, heard through it; and the port the speaker asks at.
fn through(
    cx: &mut TestAppContext,
    speaker: &FakeReceiver,
) -> (PlayerWindowHandle, VisualTestContext, u16) {
    let (window, mut cx) = testing::start(cx);
    let speakers = cx.update(|_, cx| {
        let pairings = Arc::clone(&cx.global::<AppPairings>().0);
        Arc::new(Speakers::with(vec![speaker.device()], pairings))
    });
    let devices = Devices {
        local: Local {
            list: Vec::new,
            is_connected: |id| id.is_none(),
            open: |output, id, _| this_computer(output, id),
            watch: drop,
        },
        bluetooth: Bluetooth::NONE,
        speakers: Some(Arc::clone(&speakers)),
    };
    cx.update(|_, cx| {
        // The tone is a second long: it goes on as long as the test does.
        Settings::update(cx, Save::Later, |settings| settings.loop_by_default = true);
        AudioEngine::start_with(devices, cx);
        cx.set_global(audio::Windows {
            ask_for_pin: Rc::new(|_, _, _, _| {}),
            unpick: Rc::new(|_, _| {}),
            speaker_asks: Rc::new(asked),
        });
    });
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("tone.m4a")], cx)
        })
        .unwrap();
    let name = speaker.device().name;
    let mut listed = None;
    testing::wait_until(&mut cx, |cx| {
        listed = cx.read(|cx| {
            let devices = AudioEngine::devices(cx);
            devices.iter().find(|device| device.name == name).cloned()
        });
        listed.is_some()
    });
    let listed = listed.unwrap();
    let device = AudioDevice {
        id: listed.id,
        name: listed.name,
    };
    cx.dispatch_action(output::set_device(Some(&device)));
    // The tone is heard only once a tick starts it, with its sound decoded: on
    // the app's clock, which stands still here, the window ticks it too early
    // or not at all.
    testing::wait_until(&mut cx, |cx| {
        let started = testing::tick_and_check_started(window, 1, cx);
        let route = cx.read(|cx| AudioEngine::route(cx).cloned());
        started && matches!(route, Some(Route::Device { playing, .. }) if playing.name == name)
    });
    speaker.wait_for(|state| state.samples().iter().any(|&sample| sample != 0.0));
    // Open from the first speaker played through on.
    (window, cx, speakers.remote_port())
}

/// A MediaRemote command, `code`, as a speaker asks for it on the event
/// connection.
fn media_remote(code: &str) -> Dictionary {
    let mut command = Dictionary::new();
    command.insert("type".into(), "sendMediaRemoteCommand".into());
    command.insert("value".into(), code.into());
    command.insert("params".into(), Plist::Dictionary(Dictionary::new()));
    command
}

/// A speaker's buttons, its touch or a remote pause and play the block
/// it shows, and move on to the next file, by DACP and as MediaRemote
/// asks.
#[gpui::test]
fn a_speakers_buttons_play_pause_and_move_on_the_block_it_shows(cx: &mut TestAppContext) {
    let speaker = FakeReceiver::start(Kind::Speaker);
    let (window, mut cx, port) = through(cx, &speaker);
    assert_eq!(speaker.press(port, "pause").unwrap(), 204);
    testing::wait_until(&mut cx, |cx| !plays(window, cx));

    speaker.say(media_remote("plps"));
    testing::wait_until(&mut cx, |cx| plays(window, cx));

    assert_eq!(speaker.press(port, "nextitem").unwrap(), 204);
    let block = first(window, &mut cx);
    testing::wait_until(&mut cx, |cx| {
        let file = cx.read(|cx| block.read(cx).file().map(PathBuf::from));
        file.is_some_and(|file| !file.ends_with("tone.m4a"))
    });
}
