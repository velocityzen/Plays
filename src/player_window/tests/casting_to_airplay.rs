//! Casting a block to the AirPlay crate's fake TV, as someone at the screen
//! would: pairing with the PIN it shows, then driving it, and forgetting
//! it. The stream server is the real one, serving this computer only.

use std::sync::Arc;
use std::time::{Duration, Instant};

use airplay::fake::{FakeReceiver, Kind};
use airplay::{Clock, PinPairing};
use gpui::{Bounds, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, point, px};
use plist::{Dictionary, Value};
use serde_json::json;

use super::casting::{block, get, wait};
use super::open;
use super::sound_to_airplay::forget_tv;
use crate::api::{self, Invocation};
use crate::audio::AudioEngine;
use crate::block::CAST_POLL;
use crate::cast::airplay::{AirPlayTarget, START_LIMIT};
use crate::cast::pairings::Said;
use crate::cast::{AppPairings, Casting, HlsOnly, Pairings, Protocol};
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, click, find, hover, press, shows};
use crate::time::Seconds;
use media::output::DeviceInfo;
use media::tracks::TrackKind;

const PIN: &str = "4321";

/// A fake Apple TV 4K, which pairs with `PIN` and says what it's told to
/// play is 2 seconds long.
fn tv() -> FakeReceiver {
    let tv = FakeReceiver::start(Kind::Tv { pin: PIN });
    tv.state().duration = 2.0;
    tv
}

/// The app with an AirPlay target that has found `tv`, and `file` open in
/// its window, playing or paused.
fn start(
    cx: &mut TestAppContext,
    tv: &FakeReceiver,
    file: &str,
    playing: bool,
) -> (PlayerWindowHandle, VisualTestContext) {
    start_timed_by(cx, tv, file, playing, Clock::system())
}

/// As `start`, the target's sessions keeping time by `clock`.
fn start_timed_by(
    cx: &mut TestAppContext,
    tv: &FakeReceiver,
    file: &str,
    playing: bool,
    clock: Clock,
) -> (PlayerWindowHandle, VisualTestContext) {
    start_with(cx, tv, (file, playing), clock, Arc::default())
}

/// As `start_timed_by`, the target giving HLS alone to the TVs `hls_only`
/// has.
fn start_with(
    cx: &mut TestAppContext,
    tv: &FakeReceiver,
    (file, playing): (&str, bool),
    clock: Clock,
    hls_only: Arc<HlsOnly>,
) -> (PlayerWindowHandle, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    let target = AirPlayTarget::with(vec![tv.device()], pairings(&mut cx))
        .timed_by(clock)
        .hls_only(hls_only);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(target)])));
    open(window, &mut cx, &[file], playing);
    if !playing {
        block(window, &cx).update(&mut cx, |view, cx| {
            view.pause();
            cx.notify();
        });
    }
    (window, cx)
}

/// The app's pairings.
fn pairings(cx: &mut VisualTestContext) -> Arc<Pairings> {
    cx.update(|_, cx| Arc::clone(&cx.global::<AppPairings>().0))
}

/// Pair with `tv` as if that had been done before.
fn paired_before(cx: &mut VisualTestContext, tv: &FakeReceiver) {
    paired_before_as(cx, tv, &tv.device());
}

/// Pair with `tv`, found as `device`, as if that had been done before.
fn paired_before_as(cx: &mut VisualTestContext, tv: &FakeReceiver, device: &airplay::Device) {
    let credentials = PinPairing::start(device)
        .and_then(|pairing| pairing.finish(PIN))
        .expect("paired with the fake");
    pairings(cx).keep(&device.id, &device.name, Said::of(device), &credentials);
    tv.state().pin_shown = false;
}

/// What it was told to play, and at what rate.
#[derive(Debug)]
struct Play {
    url: String,
    start: f64,
    rate: f64,
}

/// What it was told to play, in order, once each was set going.
fn plays(tv: &FakeReceiver) -> Vec<Play> {
    let state = tv.state();
    let mut items = state.items.iter();
    let mut given = None;
    let mut plays = Vec::new();
    for command in &state.commands {
        match kind(command) {
            "insertPlayQueueItem" => given = items.next(),
            "setRate" => {
                if let Some(item) = given.take() {
                    let rate = command.get("rate").and_then(Value::as_real);
                    plays.push(Play {
                        url: item.url.clone(),
                        start: item.start,
                        rate: rate.unwrap_or(f64::NAN),
                    });
                }
            }
            _ => {}
        }
    }
    plays
}

/// The last of those.
fn last_play(tv: &FakeReceiver) -> Play {
    plays(tv).pop().expect("told to play")
}

/// What `command` is.
fn kind(command: &Dictionary) -> &str {
    command
        .get("type")
        .and_then(Value::as_string)
        .unwrap_or_default()
}

/// The rates it was set to, in order.
fn rates(tv: &FakeReceiver) -> Vec<f64> {
    tv.state().rates.clone()
}

/// Pick the TV from the block's cast menu.
fn pick(cx: &mut VisualTestContext) {
    // The mouse over the block, for its controls.
    hover(cx, "block-0");
    click(cx, "cast");
    click(cx, "cast-0");
}

/// Pick the TV, and wait for it to be told to play.
fn cast(cx: &mut VisualTestContext, tv: &FakeReceiver) {
    let before = plays(tv).len();
    pick(cx);
    wait(cx, "the TV to be told to play", |_| {
        plays(tv).len() > before
    });
}

#[gpui::test]
fn a_tv_cast_to_is_checked_for_the_sound_as_the_output_it_is_too(cx: &mut TestAppContext) {
    let tv = tv();
    let (_, mut cx) = start(cx, &tv, "clip.mp4", false);
    paired_before(&mut cx, &tv);
    // As speakers find it too.
    let found = tv.device();
    let outputs = vec![
        DeviceInfo {
            id: "desk".into(),
            name: "Desk".into(),
            bluetooth: false,
            built_in_speakers: false,
        },
        DeviceInfo {
            id: format!("airplay:{}", found.id),
            name: found.name,
            bluetooth: false,
            built_in_speakers: false,
        },
    ];
    cx.update(|_, cx| AudioEngine::set_devices(outputs, cx));
    cast(&mut cx, &tv);
    click(&mut cx, "cast");
    assert!(testing::checked(&mut cx, "cast-0"));
    assert!(
        testing::checked(&mut cx, "sound-1"),
        "the output that is the TV"
    );
    assert!(!shows(&mut cx, "sound-cast"), "listed once");
}

/// Whether the pairing sheet waits for the PIN the TV shows.
pub(super) fn wants_pin(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> bool {
    window
        .view()
        .read_with(cx, |view, cx| {
            view.pairing(cx)
                .is_some_and(|sheet| sheet.read(cx).wants_pin())
        })
        .unwrap()
}

/// What the pairing sheet says.
pub(super) fn sheet_says(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> String {
    window
        .view()
        .read_with(cx, |view, cx| {
            view.pairing(cx)
                .map(|sheet| sheet.read(cx).says())
                .unwrap_or_default()
        })
        .unwrap()
}

#[gpui::test]
fn a_tv_asks_for_the_pin_it_shows_once_and_a_wrong_one_has_it_show_another(
    cx: &mut TestAppContext,
) {
    let tv = tv();
    let (window, mut cx) = start(cx, &tv, "clip.mp4", false);
    let name = block(window, &cx).read_with(&cx, |view, _| view.id().to_string());
    let device = tv.device();
    let on_block = |command: &str| {
        Invocation::new(command)
            .with_args(json!({"device": device.id, "kind": Protocol::AirPlay}))
            .on_block(name.clone())
    };
    cx.update(|_, cx| api::hooks::record(cx));
    pick(&mut cx);
    wait(&mut cx, "a sheet to ask for the PIN", |cx| {
        wants_pin(window, cx)
    });
    assert_eq!(
        cx.update(|_, cx| api::hooks::recorded(cx)),
        [on_block("cast.to"), on_block("cast.pair")],
        "the menu casts; the TV wanting its PIN, the block asks to pair"
    );
    assert!(tv.state().pin_shown, "the TV shows it");
    assert!(shows(&mut cx, "pairing"));
    let says = sheet_says(window, &mut cx);
    assert_eq!(says, "Enter the PIN Fake TV shows.");
    assert!(plays(&tv).is_empty(), "not till it's paired");
    let view = block(window, &cx);
    assert!(view.read_with(&cx, |view, _| view.casting().is_none()));
    assert!(
        !view.read_with(&cx, |view, _| view.is_playing()),
        "it waits here, paused, for the PIN"
    );

    tv.state().pin_shown = false;
    cx.simulate_input("0000");
    press(&mut cx, "enter");
    wait(&mut cx, "a wrong PIN to have it show another", |cx| {
        wants_pin(window, cx) && sheet_says(window, cx).contains("wrong")
    });
    assert!(tv.state().pin_shown, "it shows another");
    assert!(tv.paired().is_empty());
    let says = sheet_says(window, &mut cx);
    assert!(says.contains("Enter the new PIN Fake TV shows."), "{says}");

    cx.simulate_input(PIN);
    press(&mut cx, "enter");
    wait(&mut cx, "it to play once paired", |_| {
        !plays(&tv).is_empty()
    });
    assert_eq!(
        cx.update(|_, cx| api::hooks::recorded(cx)),
        [on_block("cast.to")],
        "paired, it's cast there again"
    );
    assert_eq!(last_play(&tv).rate, 1.0, "and plays");
    assert!(!shows(&mut cx, "pairing"), "the sheet goes");
    assert_eq!(
        view.read_with(&cx, |view, _| view
            .casting()
            .map(|device| device.name.clone())),
        Some("Fake TV".to_owned())
    );
    assert_eq!(tv.paired().len(), 1);
    let kept = pairings(&mut cx).paired();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].1, "Fake TV");

    // Cast again, it isn't asked for.
    view.update(&mut cx, |view, cx| view.cast_to(None, cx));
    tv.state().pin_shown = false;
    cast(&mut cx, &tv);
    assert!(!tv.state().pin_shown);
    assert!(!shows(&mut cx, "pairing"));
    assert_eq!(tv.paired().len(), 1, "paired once");
}

/// Whether the pairing sheet's field hides what's typed.
fn sheet_hides(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> bool {
    window
        .view()
        .read_with(cx, |view, cx| {
            view.pairing(cx)
                .is_some_and(|sheet| sheet.read(cx).input().read(cx).is_masked())
        })
        .unwrap()
}

/// A TV with a password asks for it in the sheet, hidden as it's typed;
/// a wrong one asks for it again, and given it, it's cast to, and isn't
/// asked for it again.
#[gpui::test]
fn a_tv_with_a_password_asks_for_it_hidden_and_again_if_wrong(cx: &mut TestAppContext) {
    let tv = FakeReceiver::start(Kind::PasswordTv { password: "aaa" });
    let (window, mut cx) = start(cx, &tv, "clip.mp4", false);
    let played = |tv: &FakeReceiver| tv.state().requests("POST", "/play").len();
    pick(&mut cx);
    wait(&mut cx, "a sheet to ask for the password", |cx| {
        wants_pin(window, cx)
    });
    assert_eq!(
        sheet_says(window, &mut cx),
        "Enter the password for Fake Password TV."
    );
    assert!(sheet_hides(window, &mut cx));
    assert_eq!(played(&tv), 0, "not till it's given it");

    cx.simulate_input("aab");
    press(&mut cx, "enter");
    wait(&mut cx, "a wrong password to be asked for again", |cx| {
        wants_pin(window, cx) && sheet_says(window, cx).contains("wrong")
    });
    let says = sheet_says(window, &mut cx);
    assert_eq!(
        says,
        "Pairing failed: the password is wrong. Enter the password for Fake Password TV."
    );

    cx.simulate_input("aaa");
    press(&mut cx, "enter");
    wait(&mut cx, "it to play once given it", |_| played(&tv) == 1);
    assert!(!shows(&mut cx, "pairing"), "the sheet goes");
    let kept = pairings(&mut cx).paired();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].1, "Fake Password TV");
    assert!(tv.paired().is_empty(), "never paired with");

    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| view.cast_to(None, cx));
    pick(&mut cx);
    wait(&mut cx, "it to play again", |_| played(&tv) == 2);
    assert!(!shows(&mut cx, "pairing"), "not asked for again");
}

/// An Apple TV 4K with a password asks for it in the sheet; a wrong one
/// asks for it again, and given it, it's cast to, and isn't asked for it
/// again.
#[gpui::test]
fn an_apple_tv_4k_with_a_password_is_cast_to_once_given_it(cx: &mut TestAppContext) {
    let tv = FakeReceiver::start(Kind::LockedTv { password: "aaa" });
    let (window, mut cx) = start(cx, &tv, "clip.mp4", false);
    let queued = |tv: &FakeReceiver| tv.state().items.len();
    pick(&mut cx);
    wait(&mut cx, "a sheet to ask for the password", |cx| {
        wants_pin(window, cx)
    });
    assert_eq!(
        sheet_says(window, &mut cx),
        "Enter the password for Fake Locked TV."
    );
    assert!(sheet_hides(window, &mut cx));

    cx.simulate_input("aab");
    press(&mut cx, "enter");
    wait(&mut cx, "a wrong password to be asked for again", |cx| {
        wants_pin(window, cx) && sheet_says(window, cx).contains("wrong")
    });
    assert_eq!(queued(&tv), 0, "not till it's given it");

    cx.simulate_input("aaa");
    press(&mut cx, "enter");
    wait(&mut cx, "it to be cast to once given it", |_| {
        queued(&tv) == 1
    });
    assert!(!shows(&mut cx, "pairing"), "the sheet goes");
    let kept = pairings(&mut cx).paired();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].1, "Fake Locked TV");

    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| view.cast_to(None, cx));
    pick(&mut cx);
    wait(&mut cx, "it to be cast to again", |_| queued(&tv) == 2);
    assert!(!shows(&mut cx, "pairing"), "not asked for again");
}

/// A TV that shows a PIN has the sheet show what's typed.
#[gpui::test]
fn a_tv_that_shows_a_pin_has_it_typed_in_the_open(cx: &mut TestAppContext) {
    let tv = tv();
    let (window, mut cx) = start(cx, &tv, "clip.mp4", false);
    pick(&mut cx);
    wait(&mut cx, "a sheet to ask for the PIN", |cx| {
        wants_pin(window, cx)
    });
    assert!(!sheet_hides(window, &mut cx));
}

#[gpui::test]
fn a_tv_that_turns_this_computer_away_says_what_lets_it_in(cx: &mut TestAppContext) {
    let tv = tv();
    tv.state().refuse_pairing = true;
    let (window, mut cx) = start(cx, &tv, "clip.mp4", false);
    pick(&mut cx);
    wait(&mut cx, "the sheet to say why it can't pair", |cx| {
        sheet_says(window, cx).starts_with("Can't pair")
    });
    let says = sheet_says(window, &mut cx);
    assert!(
        says.starts_with("Can't pair with Fake TV: it lets only some devices play to it."),
        "{says}"
    );
    assert!(says.contains("Home app"), "{says}");
    assert!(!tv.state().pin_shown);
}

#[gpui::test]
fn cancelling_the_sheet_leaves_the_block_here(cx: &mut TestAppContext) {
    let tv = tv();
    let (window, mut cx) = start(cx, &tv, "clip.mp4", false);
    pick(&mut cx);
    wait(&mut cx, "a sheet to ask for the PIN", |cx| {
        wants_pin(window, cx)
    });
    assert!(
        !testing::takes_keys(window, &mut cx),
        "the sheet takes them"
    );
    press(&mut cx, "escape");
    wait(&mut cx, "the sheet to go", |cx| !shows(cx, "pairing"));
    assert!(
        testing::takes_keys(window, &mut cx),
        "the window takes the keys back"
    );
    let view = block(window, &cx);
    assert!(view.read_with(&cx, |view, _| view.casting().is_none()));
    assert!(
        !view.read_with(&cx, |view, _| view.is_playing()),
        "paused, as it was"
    );
    assert!(pairings(&mut cx).paired().is_empty());
    assert!(plays(&tv).is_empty());
}

#[gpui::test]
fn a_paired_tv_plays_the_front_block_from_where_it_is_with_subtitles_in_the_playlist(
    cx: &mut TestAppContext,
) {
    let tv = tv();
    let (window, mut cx) = start(cx, &tv, "clip-subs.mkv", true);
    paired_before(&mut cx, &tv);
    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(2), cx);
        view.seek(Seconds(1.0));
    });

    cast(&mut cx, &tv);
    assert!(!tv.state().pin_shown, "paired already");
    let play = last_play(&tv);
    // It played on a little before it was cast.
    let here = view.read_with(&cx, |view, _| view.player().position());
    let start = play.start;
    assert!(
        start >= 1.0 && (start - here).abs() < 0.01,
        "from where the block was: {start} against {here}"
    );
    assert_eq!(play.rate, 1.0, "playing, as the block was");

    let url = play.url;
    assert!(url.ends_with("master.m3u8"), "Matroska goes as HLS: {url}");
    let (status, master) = get(&url);
    assert_eq!(status, 200);
    let master = String::from_utf8(master).unwrap();
    assert!(
        master.contains("TYPE=SUBTITLES") && master.contains("NAME=\"English\""),
        "in the playlist, which it draws: {master}"
    );
    let base = url.trim_end_matches("master.m3u8");
    let (_, video) = get(&format!("{base}video.m3u8"));
    assert!(
        String::from_utf8(video).unwrap().contains("init.mp4"),
        "an Apple TV 4K gets fragmented MP4"
    );
    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });

    // Without them: given again from where it is, at a URL of its own, as
    // it reads the playlist once.
    tv.state()
        .playback
        .insert("position".into(), Value::Real(1.5));
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, None, cx);
    });
    wait(&mut cx, "it to be told to play again", |_| {
        plays(&tv).len() == 2
    });
    let again = last_play(&tv);
    assert_eq!(again.url, format!("{url}?1"));
    assert_eq!(again.start, 1.5);
    assert_eq!(again.rate, 1.0);
    let (_, master) = get(&url);
    assert!(
        !String::from_utf8(master).unwrap().contains("SUBTITLES"),
        "none now"
    );
}

/// `fixture`'s bytes, in `tests/fixtures`.
fn fixture_bytes(fixture: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(fixture),
    )
    .unwrap()
}

/// An MP4 it plays goes to a TV that plays files as it is, but while
/// subtitles show, which go in the playlist of HLS alone. They're turned
/// off as it plays: it's given the file from where it is.
#[gpui::test]
fn a_file_goes_as_it_is_but_as_hls_while_subtitles_show(cx: &mut TestAppContext) {
    let tv = tv();
    let (window, mut cx) = start(cx, &tv, "clip.mp4", true);
    paired_before(&mut cx, &tv);
    let view = block(window, &cx);
    cast(&mut cx, &tv);
    let play = last_play(&tv);
    assert!(play.url.ends_with("master.m3u8"), "{}", play.url);
    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });

    tv.state()
        .playback
        .insert("position".into(), Value::Real(1.5));
    let asked = tv.state().asked;
    wait(&mut cx, "it to be asked where it is", |_| {
        tv.state().asked > asked
    });
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, None, cx);
    });
    wait(&mut cx, "it to be told to play again", |_| {
        plays(&tv).len() == 2
    });
    let again = last_play(&tv);
    assert!(!again.url.contains(".m3u8"), "the file: {}", again.url);
    assert_eq!(again.start, 1.5);
    assert_eq!(again.rate, 1.0);
    let (status, body) = get(&again.url);
    assert_eq!(status, 200);
    assert!(body == fixture_bytes("clip.mp4"), "as it is");
    assert!(view.read_with(&cx, |view, _| view.casting().is_some()));
}

/// A TV that says it can't play a file as it is goes on playing it, given
/// as HLS from where it was, and is given HLS alone from then on.
#[gpui::test]
fn a_tv_that_cant_play_the_file_as_it_is_is_given_hls_from_where_it_was(cx: &mut TestAppContext) {
    let tv = tv();
    let hls_only = Arc::new(HlsOnly::default());
    let (window, mut cx) = start_with(
        cx,
        &tv,
        ("clip-one-key.mp4", true),
        Clock::system(),
        Arc::clone(&hls_only),
    );
    paired_before(&mut cx, &tv);
    let view = block(window, &cx);
    cast(&mut cx, &tv);
    let file = last_play(&tv);
    let (status, body) = get(&file.url);
    assert_eq!(status, 200);
    assert!(body == fixture_bytes("clip-one-key.mp4"), "as it is");
    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });

    tv.state()
        .playback
        .insert("position".into(), Value::Real(1.5));
    let asked = tv.state().asked;
    wait(&mut cx, "it to be asked where it is", |_| {
        tv.state().asked > asked
    });
    let mut error = Dictionary::new();
    error.insert("domain".into(), "AVFoundationErrorDomain".into());
    error.insert("code".into(), Value::Integer((-11828).into()));
    tv.state()
        .playback
        .insert("error".into(), Value::Dictionary(error));
    wait(&mut cx, "it to be told to play again", |_| {
        plays(&tv).len() == 2
    });
    let again = last_play(&tv);
    assert!(again.url.ends_with("master.m3u8"), "HLS: {}", again.url);
    assert_eq!(again.start, 1.5, "from where it was");
    assert_eq!(again.rate, 1.0, "playing, as it was");
    assert!(
        tv.state().requests("POST", "/stop").is_empty(),
        "not stopped"
    );
    assert!(hls_only.contains(&tv.device().id));
    assert!(view.read_with(&cx, |view, _| view.casting().is_some()));
    assert_eq!(view.read_with(&cx, |view, _| view.noted()), None);
}

#[gpui::test]
fn the_blocks_controls_reach_it_and_its_status_moves_the_bar(cx: &mut TestAppContext) {
    let tv = tv();
    let (window, mut cx) = start(cx, &tv, "clip.mp4", false);
    paired_before(&mut cx, &tv);
    let view = block(window, &cx);
    cast(&mut cx, &tv);
    assert_eq!(last_play(&tv).rate, 1.0, "it plays, paused here or not");
    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });

    press(&mut cx, "space");
    wait(&mut cx, "it to pause", |_| rates(&tv).last() == Some(&0.0));
    press(&mut cx, "space");
    wait(&mut cx, "it to play", |_| rates(&tv).last() == Some(&1.0));
    // Back, as forward goes past the end of so short a clip.
    press(&mut cx, "left");
    wait(&mut cx, "it to seek", |_| {
        tv.state().seeks.last() == Some(&0.0)
    });
    press(&mut cx, "m");
    wait(&mut cx, "it to mute", |_| tv.state().volume_db <= -144.0);
    press(&mut cx, "m");
    press(&mut cx, "down");
    wait(&mut cx, "it to turn down", |_| {
        let db = tv.state().volume_db;
        db > -30.0 && db < 0.0
    });
    press(&mut cx, "space");
    wait(&mut cx, "it to pause", |_| rates(&tv).last() == Some(&0.0));
    assert!(
        !view.read_with(&cx, |view, _| view.player().is_playing()),
        "the shortcuts drive it, not the block's own playback"
    );

    tv.state()
        .playback
        .insert("position".into(), Value::Real(1.0));
    wait(&mut cx, "the bar to follow it", |cx| {
        view.read_with(cx, |view, _| (view.position() - 1.0).abs() < 1e-9)
    });
    assert!(!view.read_with(&cx, |view, _| view.is_playing()));

    // Played to the end, it stops.
    tv.state().playback = Dictionary::new();
    wait(&mut cx, "the bar to show the end", |cx| {
        view.read_with(cx, |view, _| {
            !view.is_playing() && (view.position() - 2.0).abs() < 1e-9
        })
    });
    assert!(
        view.read_with(&cx, |view, _| view.casting().is_some()),
        "the cast goes on at the end"
    );
    // Sent back from the end, it plays from there once told to.
    view.update(&mut cx, |view, _| view.seek(Seconds(1.0)));
    wait(&mut cx, "the bar to go there", |cx| {
        view.read_with(cx, |view, _| (view.position() - 1.0).abs() < 1e-9)
    });
    assert_eq!(plays(&tv).len(), 1, "not till it plays");
    press(&mut cx, "space");
    wait(&mut cx, "it to be told to play again", |_| {
        plays(&tv).len() == 2
    });
    let again = last_play(&tv);
    assert_eq!(again.start, 1.0, "from where it was sent");
    assert_eq!(again.rate, 1.0);
    wait(&mut cx, "it to be turned down again", |_| {
        // Each starts at full volume.
        let state = tv.state();
        let volume = state
            .requests
            .iter()
            .rposition(|request| request.method == "SET_PARAMETER");
        let given = state.requests.iter().rposition(|request| {
            request
                .command()
                .is_some_and(|command| kind(&command) == "insertPlayQueueItem")
        });
        volume > given
    });
    let db = tv.state().volume_db;
    assert!(db > -30.0 && db < 0.0, "as it was: {db} dB");

    tv.state().playback = Dictionary::new();
    wait(&mut cx, "the bar to show the end", |cx| {
        view.read_with(cx, |view, _| (view.position() - 2.0).abs() < 1e-9)
    });
    press(&mut cx, "space");
    wait(&mut cx, "it to be told to play again", |_| {
        plays(&tv).len() == 3
    });
    assert_eq!(last_play(&tv).start, 0.0, "from the start");
}

/// The seek bar shows what the TV loaded ahead of where it plays, under
/// the bar as it's dragged, and nothing of it once the TV says nothing or
/// the block plays here again.
#[gpui::test]
fn the_seek_bar_shows_what_the_tv_loaded(cx: &mut TestAppContext) {
    let tv = tv();
    let (window, mut cx) = start(cx, &tv, "clip.mp4", false);
    paired_before(&mut cx, &tv);
    let view = block(window, &cx);
    cast(&mut cx, &tv);
    press(&mut cx, "space");
    wait(&mut cx, "it to pause", |_| rates(&tv).last() == Some(&0.0));
    hover(&mut cx, "seek");
    assert!(!shows(&mut cx, "loaded"), "it says nothing of it");

    // Of the clip's two seconds, from a quarter in to three quarters.
    let says = |position: f64, loaded: &[(f64, f64)]| {
        let mut state = tv.state();
        state
            .playback
            .insert("position".into(), Value::Real(position));
        state.loads(loaded);
    };
    says(0.5, &[(0.25, 1.25)]);
    wait(&mut cx, "what's loaded to show", |cx| shows(cx, "loaded"));
    let bar = find(&mut cx, "seek");
    let loaded = find(&mut cx, "loaded");
    let shares = |at: Bounds<Pixels>| {
        let along = |x: Pixels| (x - bar.left()) / bar.size.width;
        (along(at.left()), along(at.right()))
    };
    let near = |(from, to): (f32, f32)| (from - 0.25).abs() < 0.02 && (to - 0.75).abs() < 0.02;
    assert!(near(shares(loaded)), "{:?}", shares(loaded));

    // Dragged to the start, the bar leaves it where it is.
    let start = point(bar.left() + px(1.), bar.center().y);
    cx.simulate_mouse_down(bar.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(start, MouseButton::Left, Modifiers::none());
    let loaded = find(&mut cx, "loaded");
    assert!(near(shares(loaded)), "{:?}", shares(loaded));
    // Let go there, the TV has yet to say what it loaded from there.
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(!shows(&mut cx, "loaded"));

    says(0.5, &[(0.25, 1.25)]);
    wait(&mut cx, "what's loaded to show", |cx| shows(cx, "loaded"));
    says(0.5, &[]);
    wait(&mut cx, "what's loaded to go", |cx| !shows(cx, "loaded"));
    says(0.5, &[(0.25, 1.25)]);
    wait(&mut cx, "what's loaded to show", |cx| shows(cx, "loaded"));
    view.update(&mut cx, |view, cx| view.end_cast(cx));
    cx.run_until_parked();
    hover(&mut cx, "seek");
    assert!(!shows(&mut cx, "loaded"), "it plays here");
}

#[gpui::test]
fn a_tv_that_forgot_this_computer_asks_for_its_pin_again(cx: &mut TestAppContext) {
    let tv = tv();
    let (window, mut cx) = start(cx, &tv, "clip.mp4", false);
    // Paired with another TV of the same id, as one reset since.
    let other = FakeReceiver::start(Kind::Tv { pin: PIN });
    let credentials = PinPairing::start(&other.device())
        .and_then(|pairing| pairing.finish(PIN))
        .expect("paired with the other");
    let device = tv.device();
    pairings(&mut cx).keep(&device.id, &device.name, Said::of(&device), &credentials);

    pick(&mut cx);
    wait(&mut cx, "a sheet to ask for the PIN", |cx| {
        wants_pin(window, cx)
    });
    assert!(tv.state().pin_shown);
    assert_eq!(
        pairings(&mut cx).credentials(&device.id).as_ref(),
        Some(&credentials),
        "kept till it's paired again"
    );
    cx.simulate_input(PIN);
    press(&mut cx, "enter");
    wait(&mut cx, "it to play once paired", |_| {
        !plays(&tv).is_empty()
    });
    assert_eq!(pairings(&mut cx).paired().len(), 1);
    assert_ne!(
        pairings(&mut cx).credentials(&device.id).as_ref(),
        Some(&credentials),
        "replaced once paired again"
    );
}

/// A TV that ends the session once it's played to the end, as one turned
/// off does, ends the cast, though nothing's asked of it then.
#[gpui::test]
fn a_tv_gone_after_playing_to_the_end_ends_the_cast(cx: &mut TestAppContext) {
    let tv = tv();
    let (window, mut cx) = start(cx, &tv, "clip.mp4", true);
    paired_before(&mut cx, &tv);
    let view = block(window, &cx);
    cast(&mut cx, &tv);
    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });
    tv.state().playback = Dictionary::new();
    wait(&mut cx, "the bar to show the end", |cx| {
        view.read_with(cx, |view, _| (view.position() - 2.0).abs() < 1e-9)
    });
    assert!(view.read_with(&cx, |view, _| view.casting().is_some()));

    tv.end_session();
    wait(&mut cx, "the cast to end", |cx| {
        view.read_with(cx, |view, _| view.casting().is_none())
    });
}

/// A TV that can't play what it was told to says so in what it's doing:
/// the cast ends saying it can't, rather than loading for good, and it's
/// stopped.
#[gpui::test]
fn a_tv_that_cant_play_it_ends_the_cast_saying_so(cx: &mut TestAppContext) {
    let tv = tv();
    let (window, mut cx) = start(cx, &tv, "clip.mp4", true);
    paired_before(&mut cx, &tv);
    let view = block(window, &cx);
    cast(&mut cx, &tv);
    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });

    let mut error = Dictionary::new();
    error.insert("domain".into(), "CoreMediaErrorDomain".into());
    error.insert("code".into(), Value::Integer((-16847).into()));
    let mut playback = Dictionary::new();
    playback.insert("error".into(), Value::Dictionary(error));
    tv.state().playback = playback;
    wait(&mut cx, "the cast to end", |cx| {
        view.read_with(cx, |view, _| view.casting().is_none())
    });
    let noted = view.read_with(&cx, |view, _| view.noted());
    assert_eq!(
        noted.as_deref(),
        Some(format!("Can't play on {}: it can't play this", tv.device().name).as_str())
    );
    assert_eq!(tv.state().requests("POST", "/stop").len(), 1);
}

/// A TV that never gets what it was given says nothing of why, and shows
/// a spinner: the cast ends once it's had long enough, saying so, and it's
/// stopped, which takes it back to where it was. The block waits here,
/// paused as it was, where it was sent.
#[gpui::test]
fn a_tv_that_never_starts_playing_it_is_stopped_and_the_cast_ends_saying_so(
    cx: &mut TestAppContext,
) {
    let tv = tv();
    tv.state().never_ready = true;
    let clock = Clock::stepped(Instant::now());
    let (window, mut cx) = start_timed_by(cx, &tv, "clip.mp4", false, clock.clone());
    paired_before(&mut cx, &tv);
    let view = block(window, &cx);
    view.update(&mut cx, |view, _| view.seek(Seconds(1.0)));
    cast(&mut cx, &tv);
    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });
    assert!(tv.state().requests("POST", "/stop").is_empty(), "not yet");
    let start = last_play(&tv).start;
    assert!(start >= 1.0, "from where the block was: {start}");
    assert!(
        view.read_with(&cx, |view, _| (view.position() - start).abs() < 1e-9),
        "where it was told to start, while it loads"
    );
    // Sent on while it loads, that's where it is.
    let sent = start + 0.5;
    view.update(&mut cx, |view, _| view.seek(Seconds(sent)));
    wait(&mut cx, "it to seek", |_| {
        tv.state().seeks.last() == Some(&sent)
    });
    // Not quite long enough: asked what it's doing again, it plays on.
    clock.step(START_LIMIT - Duration::from_secs(1));
    let asked = tv.state().asked;
    wait(&mut cx, "it to be asked again", |_| {
        tv.state().asked > asked
    });
    assert!(view.read_with(&cx, |view, _| view.casting().is_some()));
    assert!(tv.state().requests("POST", "/stop").is_empty(), "not yet");

    // Once it's had long enough.
    clock.step(Duration::from_secs(1));
    wait(&mut cx, "the cast to end", |cx| {
        view.read_with(cx, |view, _| view.casting().is_none())
    });
    let noted = view.read_with(&cx, |view, _| view.noted());
    assert_eq!(
        noted.as_deref(),
        Some(
            format!(
                "Can't play on {}: it didn't start playing",
                tv.device().name
            )
            .as_str()
        )
    );
    assert_eq!(tv.state().requests("POST", "/stop").len(), 1);
    let here = view.read_with(&cx, |view, _| view.player().position());
    assert!((here - sent).abs() < 0.1, "here, from {here}, not {sent}");
    // Paused, as it was: it never played there.
    assert!(!view.read_with(&cx, |view, _| view.player().is_playing()));
    testing::step_clock(&mut cx, CAST_POLL);
    let still = view.read_with(&cx, |view, _| view.player().position());
    assert!(
        (still - sent).abs() < 0.1,
        "still, from {still}, not {sent}"
    );
}

/// A TV paused before it's ready to play what it was given, as an Apple
/// TV 4K, holds it as loading till it's paused again: paused again, it's
/// cast to paused, past the time it has to start in, and plays when told.
#[gpui::test]
fn a_tv_paused_before_its_ready_stays_cast_to_paused(cx: &mut TestAppContext) {
    let tv = tv();
    tv.state().ready_after = usize::MAX;
    let clock = Clock::stepped(Instant::now());
    let (window, mut cx) = start_timed_by(cx, &tv, "clip.mp4", false, clock.clone());
    paired_before(&mut cx, &tv);
    let view = block(window, &cx);
    cast(&mut cx, &tv);
    press(&mut cx, "space");
    wait(&mut cx, "it to be paused", |_| rates(&tv) == [1.0, 0.0]);
    {
        let mut state = tv.state();
        state.ready_after = state.asked;
    }
    wait(&mut cx, "it to be paused again, ready now", |_| {
        rates(&tv) == [1.0, 0.0, 0.0]
    });

    clock.step(START_LIMIT + Duration::from_secs(1));
    let asked = tv.state().asked;
    wait(&mut cx, "it to be asked twice more", |_| {
        tv.state().asked >= asked + 2
    });
    assert!(view.read_with(&cx, |view, _| view.casting().is_some()));
    assert!(tv.state().requests("POST", "/stop").is_empty());
    assert!(!view.read_with(&cx, |view, _| view.is_playing()));
    assert_eq!(rates(&tv), [1.0, 0.0, 0.0], "once");

    press(&mut cx, "space");
    wait(&mut cx, "it to play", |_| rates(&tv).last() == Some(&1.0));
    wait(&mut cx, "the block to say it plays", |cx| {
        view.read_with(cx, |view, _| view.is_playing())
    });
}

/// Cast block `at` to `device` (`cast.to`), as its menu does.
fn cast_block(
    window: PlayerWindowHandle,
    at: usize,
    device: &airplay::Device,
    cx: &mut VisualTestContext,
) {
    let name = window
        .read_with(cx, |player_window, cx| {
            player_window.blocks()[at].read(cx).id().to_string()
        })
        .unwrap();
    let args = json!({"device": device.id, "kind": Protocol::AirPlay});
    let invocation = Invocation::new("cast.to").with_args(args).on_block(name);
    TestAppContext::update(cx, |cx| api::run(invocation, cx)).expect("cast.to");
}

#[gpui::test]
fn a_tv_forgotten_is_cast_to_no_longer(cx: &mut TestAppContext) {
    // Two TVs; the other one in the den.
    let (tv, den) = (tv(), tv());
    let mut den_tv = den.device();
    den_tv.id = "02:00:00:00:00:05".into();
    den_tv.name = "Den TV".into();
    let (window, mut cx) = testing::start(cx);
    let found = vec![tv.device(), den_tv.clone()];
    let target = AirPlayTarget::with(found, pairings(&mut cx));
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(target)])));
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], true);
    paired_before(&mut cx, &tv);
    paired_before_as(&mut cx, &den, &den_tv);
    cast_block(window, 0, &tv.device(), &mut cx);
    cast_block(window, 1, &den_tv, &mut cx);
    wait(&mut cx, "both to be told to play", |_| {
        !plays(&tv).is_empty() && !plays(&den).is_empty()
    });

    forget_tv(&mut cx);
    let casting = |at: usize, cx: &mut VisualTestContext| {
        window
            .read_with(cx, |player_window, cx| {
                let view = player_window.blocks()[at].read(cx);
                view.casting().map(|device| device.id.clone())
            })
            .unwrap()
    };
    assert_eq!(casting(0, &mut cx), None, "it plays here again");
    assert_eq!(casting(1, &mut cx), Some(den_tv.id), "the other plays on");
    wait(&mut cx, "the TV to be stopped", |_| {
        !tv.state().requests("POST", "/stop").is_empty()
    });
    assert!(den.state().requests("POST", "/stop").is_empty());
    let kept = pairings(&mut cx).paired();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].1, "Den TV");
}

/// A TV told with `/play` that says nothing of what it's doing, as tvOS 18
/// and later, which play nothing so told: the cast ends once it's had long
/// enough, and it's stopped.
#[gpui::test]
fn a_tv_that_says_nothing_of_what_it_was_told_to_play_is_stopped(cx: &mut TestAppContext) {
    let tv = tv();
    tv.state().no_queue = true;
    tv.state().refuse_playback_info = true;
    let (window, mut cx) = start(cx, &tv, "clip.mp4", true);
    paired_before(&mut cx, &tv);
    let view = block(window, &cx);
    pick(&mut cx);
    wait(&mut cx, "it to be told to play", |_| {
        !tv.state().requests("POST", "/play").is_empty()
    });
    wait(&mut cx, "the cast to end", |cx| {
        view.read_with(cx, |view, _| view.casting().is_none())
    });
    let noted = view.read_with(&cx, |view, _| view.noted());
    assert_eq!(
        noted.as_deref(),
        Some(
            format!(
                "Can't play on {}: it didn't start playing",
                tv.device().name
            )
            .as_str()
        )
    );
    assert_eq!(tv.state().requests("POST", "/stop").len(), 1);
}
