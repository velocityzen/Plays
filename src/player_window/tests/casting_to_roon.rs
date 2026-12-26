//! Casting a block to an output of the `roon` crate's fake server, found
//! as on the network, as someone at the screen would. The stream server is
//! the real one, serving this computer only.

use std::sync::Arc;
use std::time::Instant;

use gpui::{TestAppContext, VisualTestContext};
use roon::Clock;
use roon::fake::{FakeServer, TOKEN};

use super::casting::{block, get, wait};
use super::open;
use crate::cast::roon::RoonTarget;
use crate::cast::{AppRoonServers, Casting, Phase, RoonServers};
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, click, press, shows};

/// The app with `file` open in its window, playing, and a Roon target
/// that has found `fake`, enabled there before where `enabled`.
fn start(
    cx: &mut TestAppContext,
    fake: &FakeServer,
    file: &str,
    enabled: bool,
) -> (PlayerWindowHandle, VisualTestContext, Arc<RoonTarget>) {
    let (window, mut cx) = testing::start(cx);
    let servers = servers(&mut cx);
    if enabled {
        servers.keep(&fake.server().id, "Fake Server", TOKEN);
    }
    let clock = Clock::stepped(Instant::now());
    let target = Arc::new(RoonTarget::start_at(fake.queried_at(), servers, clock));
    let casting = Casting::local(vec![Arc::clone(&target) as _]);
    cx.update(|_, cx| cx.set_global(casting));
    if enabled {
        learn_zones(&mut cx, fake, &target);
    }
    cx.update(|_, cx| Casting::refresh(cx));
    open(window, &mut cx, &[file], true);
    (window, cx, target)
}

/// The servers the app keeps.
fn servers(cx: &mut VisualTestContext) -> Arc<RoonServers> {
    cx.update(|_, cx| Arc::clone(&cx.global::<AppRoonServers>().0))
}

/// Once `target` was told the zones of `fake`, the app looks again.
fn learn_zones(cx: &mut VisualTestContext, fake: &FakeServer, target: &RoonTarget) {
    assert!(fake.wait_for(|state| !state.asked("subscribe_zones").is_empty()));
    target.catch_up();
    cx.update(|_, cx| Casting::refresh(cx));
}

fn found(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| {
        let devices = Casting::devices(cx).iter();
        devices.map(|device| device.name.clone()).collect()
    })
}

/// Cast the block to the fake's output from the menu, and wait for the
/// server to be given the song: its URL.
fn cast(cx: &mut VisualTestContext, fake: &FakeServer) -> String {
    click(cx, "cast");
    click(cx, "cast-0");
    assert!(fake.wait_for(|state| state.playing.is_some()));
    fake.state().playing.as_ref().unwrap().url.clone()
}

/// Until Plays is enabled in Roon, the menu has the server, which says
/// how to; from then on, its outputs.
#[gpui::test]
fn a_server_found_asks_to_be_enabled_then_its_outputs_are_in_the_menu(cx: &mut TestAppContext) {
    let fake = FakeServer::start();
    let (window, mut cx, target) = start(cx, &fake, "tune.flac", false);
    let view = block(window, &cx);
    assert_eq!(found(&mut cx), ["Fake Server"]);
    click(&mut cx, "cast");
    click(&mut cx, "cast-0");
    wait(&mut cx, "the cast to end", |cx| {
        view.read_with(cx, |view, _| view.casting().is_none())
    });
    assert_eq!(
        view.read_with(&cx, |view, _| view.noted()).as_deref(),
        Some("Can't play on Fake Server: enable Plays in Roon first, in its Settings → Extensions")
    );

    fake.enable();
    learn_zones(&mut cx, &fake, &target);
    assert_eq!(found(&mut cx), ["Living Room"]);
    assert!(servers(&mut cx).knows(&fake.server().id), "from now on");
    cast(&mut cx, &fake);
}

#[gpui::test]
fn a_song_roon_plays_goes_as_it_is_and_plays_there(cx: &mut TestAppContext) {
    let fake = FakeServer::start();
    let (window, mut cx, target) = start(cx, &fake, "tune.flac", true);
    let view = block(window, &cx);
    let url = cast(&mut cx, &fake);
    let (status, body) = get(&url);
    assert_eq!(status, 200);
    assert_eq!(body, std::fs::read(testing::fixture("tune.flac")).unwrap());

    fake.plays();
    fake.is_at(0);
    target.catch_up();
    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here") && view.read_with(cx, |view, _| view.is_playing())
    });
    press(&mut cx, "space");
    wait(&mut cx, "it to be paused there", |cx| {
        !view.read_with(cx, |view, _| view.is_playing())
    });
    assert!(fake.wait_for(|state| !state.asked("control").is_empty()));
    assert_eq!(fake.state().asked("control")[0]["control"], "pause");
}

#[gpui::test]
fn a_song_roon_refuses_goes_again_as_a_wav(cx: &mut TestAppContext) {
    let fake = FakeServer::start();
    let (window, mut cx, target) = start(cx, &fake, "tune.flac", true);
    let view = block(window, &cx);
    assert!(cast(&mut cx, &fake).ends_with(".flac"));
    let served = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| match view.picture_cast()?.1 {
            Phase::On { serves, .. } => Some(serves),
            _ => None,
        })
    };
    wait(&mut cx, "it to be cast", |cx| served(cx).is_some());
    let file = served(&mut cx);
    fake.finish("MediaError");
    target.catch_up();
    wait(&mut cx, "it to be served otherwise", |cx| {
        served(cx).is_some_and(|serves| Some(serves) != file)
    });
    assert!(fake.wait_for(|state| state.playing.is_some()));
    let url = fake.state().playing.as_ref().unwrap().url.clone();
    assert!(url.ends_with("sound.wav"), "{url}");
    assert_eq!(&get(&url).1[..4], b"RIFF");
}

/// Roon takes no sound without its length, so what it doesn't play goes
/// as a WAV of the length the file says.
#[gpui::test]
fn a_song_roon_doesnt_play_goes_as_a_wav_of_its_length(cx: &mut TestAppContext) {
    let fake = FakeServer::start();
    let (_, mut cx, _) = start(cx, &fake, "western-tags.mkv", true);
    let url = cast(&mut cx, &fake);
    assert!(url.ends_with("sound.wav"), "{url}");
    let (status, body) = get(&url);
    assert_eq!(status, 200);
    assert_eq!(&body[..4], b"RIFF");
    let said = u32::from_le_bytes(body[4..8].try_into().unwrap());
    assert_eq!(said as usize + 8, body.len(), "all it said there'd be");
}

/// Roon's outputs are for music, so a video with nothing else to be cast
/// to has no cast button.
#[gpui::test]
fn a_video_isnt_offered_roons_outputs(cx: &mut TestAppContext) {
    let fake = FakeServer::start();
    let (_, mut cx, _) = start(cx, &fake, "clip.mp4", true);
    assert_eq!(found(&mut cx), ["Living Room"], "it's there");
    assert!(shows(&mut cx, "play"), "the controls");
    assert!(!shows(&mut cx, "cast"));
}

/// Forgotten in Settings, a server is let go of, and what it played plays
/// here again.
#[gpui::test]
fn a_server_forgotten_plays_nothing_more(cx: &mut TestAppContext) {
    let fake = FakeServer::start();
    let (window, mut cx, _) = start(cx, &fake, "tune.flac", true);
    let view = block(window, &cx);
    cast(&mut cx, &fake);
    let mut settings = testing::open_settings(&mut cx);
    click(&mut settings, "pane-Casting");
    click(&mut settings, "forget-Fake Server");
    assert!(!shows(&mut settings, "forget-Fake Server"), "it goes");
    assert!(!servers(&mut cx).knows(&fake.server().id));
    assert!(view.read_with(&cx, |view, _| view.casting().is_none()));
    assert!(fake.wait_for(|state| state.ended == 1), "it's let go of");
}
