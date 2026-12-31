//! Casting a block to a fake device, as someone at the screen would. The
//! stream server is the real one, serving this computer only, so what it
//! tells the device to fetch is fetched.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point};

use serde_json::json;

use super::open;
use crate::api::{self, Invocation, Target};
use crate::block::CAST_POLL;
use crate::block::{Block, Direction};
use crate::cast::fake::{Call, FakeTarget};
use crate::cast::target::{Load, State};
use crate::cast::{Casting, Device, Holds, Protocol, Shows};
use crate::pip::{self, PipEvent};
use crate::player_window::PlayerWindowHandle;
use crate::player_window::player_window_view::Ticking;
use crate::settings::{Save, Settings};
use crate::testing::view_of;
use crate::testing::{self, click, find, hover, painted, press, shows};
use crate::time::Seconds;
use media::Source;
use media::testing::made::in_own_folder;
use media::testing::{Gate, held_cover, held_open, http};
use media::tracks::TrackKind;

#[cfg(target_os = "macos")]
#[path = "casting+macos.rs"]
mod macos;

/// The app with a fake protocol that has found a TV, and `file` open in
/// its window, playing or paused.
fn start(
    cx: &mut TestAppContext,
    file: &str,
    playing: bool,
) -> (PlayerWindowHandle, VisualTestContext, FakeTarget, Device) {
    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    open(window, &mut cx, &[file], playing);
    if !playing {
        block(window, &cx).update(&mut cx, |view, cx| {
            view.pause();
            cx.notify();
        });
    }
    (window, cx, fake, tv)
}

pub(super) fn block(window: PlayerWindowHandle, cx: &VisualTestContext) -> Entity<Block> {
    window
        .read_with(cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap()
}

fn calls(fake: &FakeTarget, device: &Device) -> Vec<Call> {
    fake.screen(device).lock().calls.clone()
}

fn loads(fake: &FakeTarget, device: &Device) -> Vec<Load> {
    calls(fake, device)
        .into_iter()
        .filter_map(|call| match call {
            Call::Load(load) => Some(*load),
            _ => None,
        })
        .collect()
}

/// Have the device say it is at `position`, doing `state`.
fn say(fake: &FakeTarget, device: &Device, state: State, position: f64) {
    let screen = fake.screen(device);
    let mut screen = screen.lock();
    screen.status.state = state;
    screen.status.position = Seconds(position);
}

/// Run until `done`, waiting for `what`: the app's clock moves on a poll
/// at a time, once the players have what's due (`step_clock`), so the
/// block follows its device and the link asks it what it's doing. Where a
/// poll changes nothing, what's waited for comes from another thread, a
/// device's or a decoder's, and the clock moves on once it changes
/// something. A wait that never ends is the test job's to catch.
pub(super) fn wait(
    cx: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    log::debug!("waiting for {what}");
    loop {
        let seen = testing::changes();
        testing::step_clock(cx, CAST_POLL);
        if done(cx) {
            return;
        }
        testing::wait_for_change(seen);
    }
}

/// Cast the block to `device`, and wait for it to play there.
fn cast(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
    fake: &FakeTarget,
    device: &Device,
) -> Load {
    let view = block(window, cx);
    let to = device.clone();
    view.update(cx, |view, cx| view.cast_to(Some(to), cx));
    wait(cx, "the device to load it", |_| {
        !loads(fake, device).is_empty()
    });
    loads(fake, device).remove(0)
}

/// Whether the block plays, here or on the device it's cast to.
fn plays(view: &Entity<Block>, cx: &VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.is_playing())
}

/// Have the device play on at `position`, and wait for the block, which
/// waited as it was cast, to have seen that.
fn moves(
    fake: &FakeTarget,
    device: &Device,
    position: f64,
    view: &Entity<Block>,
    cx: &mut VisualTestContext,
) {
    assert!(view.read_with(cx, |view, _| view.would_wait()), "not yet");
    let asked = fake.screen(device).lock().asked;
    wait(cx, "the device to be asked where it starts", |_| {
        fake.screen(device).lock().asked > asked
    });
    say(fake, device, State::Playing, position);
    wait(cx, "the block to see it play there", |cx| {
        !view.read_with(cx, |view, _| view.would_wait())
    });
}

/// Whether anything listens where `url` is.
fn listening(url: &str) -> bool {
    let rest = url.strip_prefix("http://").expect("an http:// URL");
    let host = rest.split('/').next().expect("a host");
    TcpStream::connect(host).is_ok()
}

/// What `url` serves: its status and body.
pub(super) fn get(url: &str) -> (u16, Vec<u8>) {
    let rest = url.strip_prefix("http://").expect("an http:// URL");
    let (host, path) = rest.split_once('/').expect("a path");
    let mut stream = TcpStream::connect(host).expect("the stream server");
    write!(
        stream,
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a response head");
    let head = String::from_utf8_lossy(&response[..end]);
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, response[end + 4..].to_vec())
}

#[gpui::test]
fn the_cast_command_plays_on_a_device_found_by_its_id(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", true);
    let view = block(window, &cx);
    let run = |args: serde_json::Value, cx: &mut VisualTestContext| {
        let invocation = Invocation::new("cast.to").with_args(args);
        TestAppContext::update(cx, |cx| api::run(invocation, cx))
    };
    let casting = |cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| api::state("cast.to", &Target::default(), cx))
    };

    assert_eq!(
        run(json!({"device": tv.id, "kind": "DLNA"}), &mut cx),
        Err(api::Error::not_found("device", tv.id.clone())),
        "not found that way"
    );
    assert_eq!(
        run(json!({"device": "elsewhere"}), &mut cx),
        Err(api::Error::not_found("device", "elsewhere"))
    );
    assert_eq!(casting(&mut cx), Ok(serde_json::Value::Null));
    // Its kind in any case.
    let kind = Protocol::Fake.name().to_uppercase();
    assert_eq!(
        run(json!({"device": tv.id, "kind": kind}), &mut cx),
        Ok(serde_json::Value::Null)
    );
    wait(&mut cx, "the device to load it", |_| {
        !loads(&fake, &tv).is_empty()
    });
    assert_eq!(
        view.read_with(&cx, |view, _| view.casting().cloned()),
        Some(tv.clone())
    );
    assert_eq!(
        casting(&mut cx),
        Ok(json!({"id": tv.id, "kind": Protocol::Fake, "name": "Living Room"}))
    );
    // Cast to already: still by its id while it isn't found, its protocol
    // turned off.
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.casting.look_with.insert(Protocol::Fake, false);
        })
    });
    cx.run_until_parked();
    assert!(cx.update(|_, cx| Casting::devices(cx).is_empty()));
    assert_eq!(
        run(json!({"device": tv.id}), &mut cx),
        Ok(serde_json::Value::Null)
    );
    assert_eq!(
        view.read_with(&cx, |view, _| view.casting().cloned()),
        Some(tv.clone())
    );

    TestAppContext::update(&cx, |cx| api::run(Invocation::new("cast.stop"), cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(view.read_with(&cx, |view, _| view.casting().cloned()), None);
}

#[gpui::test]
fn the_cast_menu_closes_as_the_controls_are_hidden(cx: &mut TestAppContext) {
    let (_, mut cx, _, _) = start(cx, "clip.mp4", false);
    let show_controls = |on: bool, cx: &mut VisualTestContext| {
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.over_video.controls = on));
        cx.run_until_parked();
    };
    click(&mut cx, "cast");
    assert!(shows(&mut cx, "cast-0"), "the menu opens");
    show_controls(false, &mut cx);
    assert!(!shows(&mut cx, "cast-0"), "it goes with them");
    show_controls(true, &mut cx);
    hover(&mut cx, "block-0");
    assert!(shows(&mut cx, "cast"));
    assert!(!shows(&mut cx, "cast-0"), "closed when they're back");
}

#[gpui::test]
fn the_cast_button_is_lit_while_the_block_casts(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    assert!(shows(&mut cx, "cast"));
    assert!(!shows(&mut cx, "cast-selected"), "it plays here");
    cast(window, &mut cx, &fake, &tv);
    assert!(shows(&mut cx, "cast-selected"));

    // And while another file opens, drawn before it goes on there.
    let view = block(window, &cx);
    cx.update(|window, cx| {
        let next = testing::fixture("clip-ip.mkv");
        view.update(cx, |view, cx| view.play_instead(next, cx));
        assert!(view.read(cx).casting().is_some(), "about to go on casting");
        window.draw(cx).clear();
    });
    assert!(
        cx.debug_bounds("cast-selected").is_some(),
        "lit as it waits"
    );
    wait(&mut cx, "the next file to load there", |_| {
        loads(&fake, &tv).len() == 2
    });
    assert!(shows(&mut cx, "cast-selected"));

    TestAppContext::update(&cx, |cx| api::run(Invocation::new("cast.stop"), cx)).unwrap();
    cx.run_until_parked();
    assert!(!shows(&mut cx, "cast-selected"), "back here");
}

#[gpui::test]
fn a_name_too_long_for_the_menu_is_cut_short_with_an_ellipsis(cx: &mut TestAppContext) {
    let (_, mut cx, fake, _) = start(cx, "clip.mp4", false);
    let long = "Projector in the Basement Over the Old Fireplace";
    fake.add(long, Shows::Video);
    cx.update(|_, cx| Casting::refresh(cx));
    click(&mut cx, "cast");
    let row = find(&mut cx, "cast-0");
    let lines = painted(&mut cx);
    let (name, at) = lines
        .iter()
        .find(|(text, _)| text.starts_with("Projector"))
        .expect("the projector in the menu");
    let shown = name.strip_suffix('…').expect("cut short with an ellipsis");
    assert!(
        long.starts_with(shown) && shown.len() < long.len(),
        "{name}"
    );
    assert!(at.right() <= row.right(), "inside its row");
    // The kind beside it still shows whole.
    let kinds: Vec<_> = lines
        .iter()
        .filter(|(text, _)| text == Protocol::Fake.name())
        .collect();
    assert_eq!(kinds.len(), 2, "both devices say theirs");
    assert!(kinds.iter().all(|(_, at)| at.right() <= row.right()));
}

#[gpui::test]
fn picking_a_device_plays_the_file_there_from_where_it_is_and_pauses_the_block(
    cx: &mut TestAppContext,
) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", true);
    let view = block(window, &cx);
    let name = view.read_with(&cx, |view, _| view.id().to_string());
    cx.update(|_, cx| api::hooks::record(cx));

    click(&mut cx, "cast");
    click(&mut cx, "cast-0");
    wait(&mut cx, "the device to load it", |_| {
        !loads(&fake, &tv).is_empty()
    });
    assert_eq!(
        cx.update(|_, cx| api::hooks::recorded(cx)),
        [Invocation::new("cast.to")
            .with_args(json!({"device": tv.id, "kind": Protocol::Fake}))
            .on_block(name)],
        "the menu casts the block with cast.to"
    );

    let load = loads(&fake, &tv).remove(0);
    let (casting, playing_here, position_here) = view.read_with(&cx, |view, _| {
        (
            view.casting().cloned(),
            view.player().is_playing(),
            view.player().position(),
        )
    });
    assert_eq!(casting, Some(tv.clone()));
    assert!(!playing_here, "the block waits while the device plays");
    assert!(
        (load.start - position_here).abs() < 0.01,
        "it starts where the block was: {} against {position_here}",
        load.start
    );
    assert!(load.autoplay, "it plays there, as it played here");
    assert_eq!(load.mime, "video/mp4");
    assert_eq!(load.duration, Some(2.0));
    let (status, body) = get(&load.url);
    assert_eq!(status, 200);
    let file = std::fs::read(testing::fixture("clip.mp4")).unwrap();
    assert_eq!(body, file, "an MP4 the device plays goes as it is");

    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });
}

/// Picking a device is asking for the file to play there: a block that
/// waits, paused, plays there from where it is.
#[gpui::test]
fn a_paused_block_plays_on_the_device_from_where_it_is(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    view.update(&mut cx, |view, _| view.seek(Seconds(1.0)));
    assert!(!plays(&view, &cx));
    let load = cast(window, &mut cx, &fake, &tv);
    assert_eq!((load.start, load.autoplay), (1.0, true));
    assert!(plays(&view, &cx), "there");
    assert!(
        !view.read_with(&cx, |view, _| view.player().is_playing()),
        "not here"
    );
    // It played there, so it plays on here.
    moves(&fake, &tv, 1.25, &view, &mut cx);
    view.update(&mut cx, |view, cx| view.cast_to(None, cx));
    assert!(plays(&view, &cx));
}

/// A file at its end has nothing left to play: it plays from its start.
#[gpui::test]
fn a_block_that_ended_plays_on_the_device_from_the_start(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let bedroom = fake.add("Bedroom", Shows::Video);
    let view = block(window, &cx);
    view.update(&mut cx, |view, _| view.seek(Seconds(2.0)));
    let load = cast(window, &mut cx, &fake, &tv);
    assert_eq!((load.start, load.autoplay), (0.0, true));
    // Ended there, it does on another device.
    moves(&fake, &tv, 0.25, &view, &mut cx);
    say(&fake, &tv, State::Ended, 2.0);
    wait(&mut cx, "it to end there", |cx| !plays(&view, cx));
    let load = cast(window, &mut cx, &fake, &bedroom);
    assert_eq!((load.start, load.autoplay), (0.0, true));
}

/// Paused on one device, it plays on another picked then, and waits here,
/// paused, where that one can't be reached.
#[gpui::test]
fn a_block_paused_on_a_device_plays_on_another(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", true);
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);
    say(&fake, &tv, State::Paused, 1.25);
    wait(&mut cx, "it to be paused there", |cx| !plays(&view, cx));
    // Picked again, the one it's cast to is left as it is.
    view.update(&mut cx, |view, cx| view.cast_to(Some(tv.clone()), cx));
    cx.run_until_parked();
    assert!(!plays(&view, &cx));
    assert!(!calls(&fake, &tv).contains(&Call::Play));

    let kitchen = speaker(&fake, "Kitchen");
    let load = cast(window, &mut cx, &fake, &kitchen);
    assert_eq!((load.start, load.autoplay), (1.25, true));
    assert!(plays(&view, &cx));

    // Paused there too, and the next one picked can't be reached.
    say(&fake, &kitchen, State::Paused, 1.5);
    wait(&mut cx, "it to be paused there", |cx| !plays(&view, cx));
    let bedroom = fake.add("Bedroom", Shows::Video);
    fake.screen(&bedroom).lock().gone = true;
    view.update(&mut cx, |view, cx| view.cast_to(Some(bedroom), cx));
    wait(&mut cx, "the cast to end", |cx| {
        view.read_with(cx, |view, _| view.casting().is_none())
    });
    assert_eq!(view.read_with(&cx, |view, _| view.position()), 1.5);
    assert!(!plays(&view, &cx));
}

/// A device that can't be reached plays nothing, and then nor does a block
/// that waited, paused: it waits where it was, or where it was sought to
/// meanwhile. One that played plays on.
#[gpui::test]
fn a_block_waits_on_where_no_device_played_it(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let bedroom = fake.add("Bedroom", Shows::Video);
    let kitchen = speaker(&fake, "Kitchen");
    for device in [&tv, &bedroom, &kitchen] {
        fake.screen(device).lock().gone = true;
    }
    let view = block(window, &cx);
    // Where it is once the cast to `device` is over, and whether it plays.
    let after = |cx: &mut VisualTestContext, device: &Device| {
        wait(cx, "the cast to end", |cx| {
            view.read_with(cx, |view, _| view.casting().is_none())
        });
        let noted = view.read_with(cx, |view, _| view.noted()).expect("why");
        let cant = format!("Can't play on {}: ", device.name);
        assert!(noted.starts_with(&cant), "{noted}");
        (
            view.read_with(cx, |view, _| view.position()),
            plays(&view, cx),
        )
    };
    let to = |cx: &mut VisualTestContext, device: &Device| {
        view.update(cx, |view, cx| view.cast_to(Some(device.clone()), cx));
        assert!(plays(&view, cx), "about to, there");
    };
    let seek = |cx: &mut VisualTestContext, time| {
        view.update(cx, |view, _| view.seek(Seconds(time)));
    };

    seek(&mut cx, 1.0);
    for device in [&tv, &kitchen] {
        to(&mut cx, device);
        assert_eq!(after(&mut cx, device), (1.0, false), "{}", device.name);
    }
    // At its end, it was to play from the start, and waits there.
    seek(&mut cx, 2.0);
    to(&mut cx, &tv);
    assert_eq!(after(&mut cx, &tv), (0.0, false));
    // Sought while it's connected to.
    to(&mut cx, &tv);
    seek(&mut cx, 0.5);
    assert_eq!(after(&mut cx, &tv), (0.5, false));
    // Another picked while it's connected to.
    to(&mut cx, &tv);
    to(&mut cx, &bedroom);
    assert_eq!(after(&mut cx, &bedroom), (0.5, false));
    // Played here again, before it's there.
    to(&mut cx, &tv);
    view.update(&mut cx, |view, cx| view.cast_to(None, cx));
    assert!(!plays(&view, &cx));
    // Told to play while it's connected to, it plays, here then.
    to(&mut cx, &tv);
    view.update(&mut cx, |view, _| view.play());
    assert!(after(&mut cx, &tv).1);
    // Playing here, it plays on.
    to(&mut cx, &tv);
    assert!(after(&mut cx, &tv).1);
}

/// Another device picked as the file just opened is about to be cast to
/// the one before: where it was to play, it does here if the new one can't.
#[gpui::test]
fn a_file_about_to_play_on_a_device_plays_here_where_another_cant(cx: &mut TestAppContext) {
    for plays_on in [true, false] {
        let (window, mut cx, fake, tv) = start(cx, "clip-subs.mkv", true);
        let bedroom = fake.add("Bedroom", Shows::Video);
        fake.screen(&bedroom).lock().gone = true;
        let view = block(window, &cx);
        cast(window, &mut cx, &fake, &tv);
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.autoplay = false));
        if !plays_on {
            say(&fake, &tv, State::Paused, 0.5);
            wait(&mut cx, "it to be paused there", |cx| !plays(&view, cx));
        }
        open_neighbor(&view, &mut cx, 1);
        view.update(&mut cx, |view, cx| {
            assert_eq!(view.casting(), Some(&tv), "about to go there");
            view.cast_to(Some(bedroom), cx);
        });
        wait(&mut cx, "the cast to end", |cx| {
            view.read_with(cx, |view, _| view.casting().is_none())
        });
        assert_eq!(plays(&view, &cx), plays_on);
    }
}

/// Paused here, a block's window doesn't tick. A cast starting wakes it,
/// and cast, paused there, it ticks now and then, to follow the device.
#[gpui::test]
fn a_block_casting_keeps_its_window_ticking_now_and_then(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let ticking = |cx: &mut VisualTestContext| {
        window
            .read_with(cx, |player_window, cx| player_window.ticking(cx))
            .unwrap()
    };
    let ticks = |cx: &VisualTestContext| {
        window
            .view()
            .read_with(cx, |view, _| view.hooks.ticks)
            .unwrap()
    };
    wait(&mut cx, "the block to settle, paused", |cx| {
        testing::tick(window, cx);
        ticking(cx) == Ticking::Not
    });
    // The tick it set before comes, then it waits.
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    let paused = ticks(&cx);
    cast(window, &mut cx, &fake, &tv);
    assert!(ticks(&cx) > paused, "a cast starting wakes it");
    say(&fake, &tv, State::Paused, 0.5);
    let view = block(window, &cx);
    wait(&mut cx, "it to be paused there", |cx| !plays(&view, cx));
    assert_eq!(ticking(&mut cx), Ticking::NowAndThen);
}

#[gpui::test]
fn the_blocks_controls_reach_the_device_and_its_status_moves_the_bar(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);

    press(&mut cx, "space");
    wait(&mut cx, "the device to pause", |_| {
        calls(&fake, &tv).contains(&Call::Pause)
    });
    press(&mut cx, "right");
    wait(&mut cx, "the device to seek", |_| {
        calls(&fake, &tv)
            .iter()
            .any(|call| matches!(call, Call::Seek(_)))
    });
    press(&mut cx, "m");
    wait(&mut cx, "the device to mute", |_| {
        calls(&fake, &tv)
            .iter()
            .any(|call| matches!(call, Call::Volume(_, true)))
    });
    press(&mut cx, "space");
    wait(&mut cx, "the device to play", |_| {
        calls(&fake, &tv).contains(&Call::Play)
    });
    assert!(
        !view.read_with(&cx, |view, _| view.player().is_playing()),
        "the shortcuts drive the device, not the block's own playback"
    );

    say(&fake, &tv, State::Paused, 1.25);
    wait(&mut cx, "the bar to follow the device", |cx| {
        view.read_with(cx, |view, _| (view.position() - 1.25).abs() < 1e-9)
    });
}

#[gpui::test]
fn the_slider_and_frame_steps_leave_the_player_here_alone_while_it_casts(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip-subs.mkv", false);
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);
    let here = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let player = view.player();
            (player.position(), player.is_playing())
        })
    };
    let before = here(&mut cx);

    // The device seeks once the slider is let go; meanwhile only the bar
    // moves.
    let bar = find(&mut cx, "seek");
    let at = |fraction: f32| point(bar.left() + bar.size.width * fraction, bar.center().y);
    cx.simulate_mouse_move(at(0.5), None, Modifiers::none());
    cx.simulate_mouse_down(at(0.5), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(0.8), MouseButton::Left, Modifiers::none());
    assert_eq!(here(&mut cx), before, "the slider doesn't scrub here");
    cx.simulate_mouse_up(at(0.8), MouseButton::Left, Modifiers::none());
    wait(&mut cx, "the device to seek", |_| {
        calls(&fake, &tv)
            .iter()
            .any(|call| matches!(call, Call::Seek(_)))
    });

    view.update(&mut cx, |view, cx| view.step_frame(Direction::Forward, cx));
    assert_eq!(
        here(&mut cx),
        before,
        "nothing of it reaches the player here"
    );
}

const DELAY_STAYS: &str = "The audio delay stays on this computer";
const ADJUSTMENTS_STAY: &str =
    "Gamma, crop, rotation, flips and aspect ratio stay on this computer";

/// Delays go to the device, the media served again with them from where
/// it is, and stay with the block for once it plays here again.
#[gpui::test]
fn delays_reach_the_device_and_stay_with_the_block(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip-subs.mkv", false);
    let view = block(window, &cx);
    let first = cast(window, &mut cx, &fake, &tv);
    say(&fake, &tv, State::Paused, 1.25);
    wait(&mut cx, "the bar to follow the TV", |cx| {
        view.read_with(cx, |view, _| (view.position() - 1.25).abs() < 1e-9)
    });

    view.update(&mut cx, |view, cx| view.shift_audio(Seconds(0.05), cx));
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 2
    });
    let delayed = loads(&fake, &tv).remove(1);
    assert_ne!(delayed.url, first.url);
    assert!((delayed.start - 1.25).abs() < 0.01, "from where it was");
    view.update(&mut cx, |view, cx| view.shift_subtitles(Seconds(0.1), cx));
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 3
    });
    let (audio, subtitles) = view.read_with(&cx, |view, _| {
        (view.player().audio_delay(), view.player().subtitle_delay())
    });
    assert!((audio - 0.05).abs() < 1e-6 && (subtitles - 0.1).abs() < 1e-6);
    assert!(stays_here(window, &mut cx).is_empty());

    // Synced to a speed too.
    use media::fitting::{Fit, Speed, speeds};
    let speed = speeds()
        .into_iter()
        .find(|speed| {
            matches!(
                speed,
                Speed::Rates {
                    from: "25",
                    to: "23.976",
                    ..
                }
            )
        })
        .unwrap();
    view.update(&mut cx, |view, cx| {
        view.sync_to(Fit { speed, offset: 0.1 }, cx);
    });
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 4
    });
}

/// Set before the block casts, a delay goes with it from the first: the
/// file, which would go as it is, is repackaged to delay its sound.
#[gpui::test]
fn a_delay_set_before_casting_goes_from_the_first(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| view.shift_audio(Seconds(0.05), cx));
    let load = cast(window, &mut cx, &fake, &tv);
    assert!(load.segments.is_some(), "{load:?}");
    assert_eq!(loads(&fake, &tv).len(), 1);
}

/// A device that takes only files gets them as they are: the sound
/// isn't delayed there, nor the picture adjusted, and the block says so.
#[gpui::test]
fn a_device_that_takes_only_files_keeps_the_delay_and_adjustments_here(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    fake.screen(&tv).lock().profile = stream_server::Profile {
        hls: None,
        ..stream_server::Profile::default()
    };
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);
    view.update(&mut cx, |view, cx| {
        view.shift_audio(Seconds(0.05), cx);
        view.rotate(1, cx);
    });
    wait(&mut cx, "the block to say they stay", |cx| {
        stays_here(window, cx) == [ADJUSTMENTS_STAY, DELAY_STAYS]
    });
    view.update(&mut cx, |view, cx| view.turn_night_mode(|_| true, cx));
    wait(&mut cx, "the block to say they all stay", |cx| {
        stays_here(window, cx) == [ADJUSTMENTS_STAY, DELAY_STAYS, EFFECTS_STAY]
    });
    assert_eq!(loads(&fake, &tv).len(), 1, "the file goes as it is");
}

const EFFECTS_STAY: &str = "The sound effects stay on this computer";
const PAUSES_STAY: &str = "Skip Silence stays on this computer";

/// The sound effects go to a device that plays the picture and to one that
/// plays the sound alone. Neither skips silence, and the block says so.
#[gpui::test]
fn sound_effects_reach_the_device(cx: &mut TestAppContext) {
    for sound_only in [false, true] {
        let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
        let device = match sound_only {
            true => speaker(&fake, "Kitchen"),
            false => tv,
        };
        let view = block(window, &cx);
        let plain = cast(window, &mut cx, &fake, &device);
        assert_eq!(plain.picture_here, sound_only);
        assert_eq!(get(&plain.url).0, 200);

        view.update(&mut cx, |view, cx| view.turn_night_mode(|_| true, cx));
        wait(&mut cx, "it to load again", |_| {
            loads(&fake, &device).len() == 2
        });
        let (status, _) = get(&loads(&fake, &device)[1].url);
        assert_eq!(status, 200);
        assert_eq!(stays_here(window, &mut cx), [""; 0]);

        view.update(&mut cx, |view, cx| view.turn_skip_silence(|_| true, cx));
        wait(&mut cx, "the block to say it stays", |cx| {
            stays_here(window, cx) == [PAUSES_STAY]
        });
        cx.run_until_parked();
        assert_eq!(loads(&fake, &device).len(), 2, "for nothing");

        view.update(&mut cx, |view, cx| {
            view.turn_skip_silence(|_| false, cx);
            view.turn_night_mode(|_| false, cx);
        });
        wait(&mut cx, "it to load again", |_| {
            loads(&fake, &device).len() == 3
        });
        assert_eq!(stays_here(window, &mut cx), [""; 0]);
        let ended = view.update(&mut cx, |view, cx| view.end_cast(cx));
        assert!(ended);
    }
}

/// Effects that are on before the block casts go with it from the first, and
/// so does what the block knows of how loud the file is.
#[gpui::test]
fn sound_effects_on_before_casting_go_from_the_first(cx: &mut TestAppContext) {
    for sound_only in [false, true] {
        let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
        let device = match sound_only {
            true => speaker(&fake, "Kitchen"),
            false => tv,
        };
        let view = block(window, &cx);
        view.update(&mut cx, |view, cx| view.turn_same_loudness(|_| true, cx));
        let loudness =
            |cx: &VisualTestContext| view.read_with(cx, |view, _| view.player().info()?.loudness());
        wait(&mut cx, "it to be measured", |cx| loudness(cx).is_some());
        let load = cast(window, &mut cx, &fake, &device);
        assert_eq!(load.picture_here, sound_only);
        cx.run_until_parked();
        assert_eq!(loads(&fake, &device).len(), 1);
        assert_eq!(stays_here(window, &mut cx), [""; 0]);
        let ended = view.update(&mut cx, |view, cx| view.end_cast(cx));
        assert!(ended);
    }
}

/// Measured while it's cast, the file is made as loud there as others are.
#[gpui::test]
fn how_loud_a_file_is_reaches_the_device_once_known(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);
    view.update(&mut cx, |view, cx| view.turn_same_loudness(|_| true, cx));
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 2
    });
    view.read_with(&cx, |view, _| {
        let loudness = view.player().info().unwrap().loudness();
        assert!(loudness.is_some_and(|loudness| loudness != -18.0));
    });
    assert_eq!(stays_here(window, &mut cx), [""; 0]);
}

const DEBLOCKING_STAYS: &str = "Deblocking stays on this computer";
const DEBANDING_STAYS: &str = "Debanding stays on this computer";

/// Deblocking and debanding go only where the video's re-encoded for
/// something else: a file going as it is, the block says they stay here, and
/// nothing's served again for them. Deinterlacing's left to the device, unsaid.
#[gpui::test]
fn deblocking_and_debanding_stay_here_where_the_video_goes_as_it_is(cx: &mut TestAppContext) {
    use crate::settings::{Debanding, Deblocking};

    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    fake.screen(&tv).lock().profile = stream_server::Profile {
        hls: None,
        ..stream_server::Profile::default()
    };
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);
    view.update(&mut cx, |view, cx| view.turn_deinterlace(|_| true, cx));
    view.update(&mut cx, |view, cx| {
        view.set_deblocking(Deblocking::Light, cx)
    });
    wait(&mut cx, "the block to say it stays", |cx| {
        stays_here(window, cx) == [DEBLOCKING_STAYS]
    });
    view.update(&mut cx, |view, cx| view.set_debanding(Debanding::Light, cx));
    wait(&mut cx, "the block to say both stay", |cx| {
        stays_here(window, cx) == [DEBLOCKING_STAYS, DEBANDING_STAYS]
    });
    view.update(&mut cx, |view, cx| view.rotate(1, cx));
    wait(&mut cx, "the block to say they stay", |cx| {
        stays_here(window, cx) == [ADJUSTMENTS_STAY, DEBLOCKING_STAYS, DEBANDING_STAYS]
    });
    view.update(&mut cx, |view, cx| view.set_deblocking(Deblocking::Off, cx));
    view.update(&mut cx, |view, cx| view.set_debanding(Debanding::Off, cx));
    wait(&mut cx, "the block to say only they stay", |cx| {
        stays_here(window, cx) == [ADJUSTMENTS_STAY]
    });
    // The link does what it's sent as the test runs what's ready.
    cx.run_until_parked();
    assert_eq!(loads(&fake, &tv).len(), 1, "the file goes as it is");
}

/// What a Picture in Picture window's button asks of `view`.
fn pip_button(
    cx: &mut VisualTestContext,
    window: PlayerWindowHandle,
    block: &Entity<Block>,
    event: PipEvent,
) {
    let view = view_of(window, block, cx);
    view.update_in(cx, |view, window, cx| view.on_pip_event(event, window, cx));
}

#[gpui::test]
fn picture_in_pictures_buttons_drive_the_device_and_it_isnt_offered(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    if pip::supported() {
        wait(&mut cx, "a picture", |cx| {
            view.read_with(cx, |view, _| view.player().frame().is_some())
        });
        hover(&mut cx, "block-0");
        assert!(shows(&mut cx, "pip"), "offered while it plays here");
    }
    cast(window, &mut cx, &fake, &tv);
    if pip::supported() {
        hover(&mut cx, "block-0");
        assert!(!shows(&mut cx, "pip"), "no picture here to show");
    }

    pip_button(&mut cx, window, &view, PipEvent::SetPlaying(true));
    wait(&mut cx, "the device to play", |_| {
        calls(&fake, &tv).contains(&Call::Play)
    });
    pip_button(&mut cx, window, &view, PipEvent::Skip(Seconds(1.0)));
    wait(&mut cx, "the device to seek", |_| {
        calls(&fake, &tv)
            .iter()
            .any(|call| matches!(call, Call::Seek(_)))
    });
    pip_button(&mut cx, window, &view, PipEvent::SetPlaying(false));
    wait(&mut cx, "the device to pause", |_| {
        calls(&fake, &tv).contains(&Call::Pause)
    });
    assert!(
        !view.read_with(&cx, |view, _| view.player().is_playing()),
        "the block's own playback stays paused"
    );
}

#[gpui::test]
fn picture_in_pictures_buttons_drive_a_speaker_the_sound_is_cast_to(cx: &mut TestAppContext) {
    let (window, mut cx, fake, _) = start(cx, "clip.mp4", false);
    let speaker = speaker(&fake, "Kitchen");
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &speaker);

    pip_button(&mut cx, window, &view, PipEvent::SetPlaying(true));
    wait(&mut cx, "the speaker to play", |_| {
        calls(&fake, &speaker).contains(&Call::Play)
    });
    say(&fake, &speaker, State::Playing, 0.5);
    pip_button(&mut cx, window, &view, PipEvent::SetPlaying(false));
    wait(&mut cx, "the speaker to pause", |_| {
        calls(&fake, &speaker).contains(&Call::Pause)
    });
}

#[gpui::test]
fn ending_the_cast_plays_on_here_from_where_the_device_was(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", true);
    let view = block(window, &cx);
    let load = cast(window, &mut cx, &fake, &tv);
    say(&fake, &tv, State::Paused, 1.5);
    wait(&mut cx, "the bar to follow the device", |cx| {
        view.read_with(cx, |view, _| (view.position() - 1.5).abs() < 1e-9)
    });

    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });
    let name = view.read_with(&cx, |view, _| view.id().to_string());
    cx.update(|_, cx| api::hooks::record(cx));
    click(&mut cx, "play-here");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| api::hooks::recorded(cx)),
        [Invocation::new("cast.stop").on_block(name)]
    );

    let (casting, position, playing) = view.read_with(&cx, |view, _| {
        (
            view.casting().cloned(),
            view.player().position(),
            view.player().is_playing(),
        )
    });
    assert_eq!(casting, None);
    assert!((position - 1.5).abs() < 0.05, "it goes on at {position}");
    assert!(!playing, "paused, as the device was");
    wait(&mut cx, "the device to stop", |_| {
        calls(&fake, &tv).contains(&Call::Stop)
    });
    // With no cast left, the stream server stops listening.
    wait(&mut cx, "the stream server to stop", |_| {
        !listening(&load.url)
    });
}

#[gpui::test]
fn a_device_going_away_ends_the_cast(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);
    say(&fake, &tv, State::Paused, 0.75);
    wait(&mut cx, "the bar to follow the device", |cx| {
        view.read_with(cx, |view, _| (view.position() - 0.75).abs() < 1e-9)
    });

    fake.remove(&tv);
    wait(&mut cx, "the cast to end", |cx| {
        view.read_with(cx, |view, _| view.casting().is_none())
    });
    let position = view.read_with(&cx, |view, _| view.player().position());
    assert!(
        (position - 0.75).abs() < 0.05,
        "it goes on here from where the device was, not {position}"
    );
    cx.update(|_, cx| Casting::refresh(cx));
    assert!(
        !shows(&mut cx, "cast"),
        "with no devices left, there is nothing to cast to"
    );
}

#[gpui::test]
fn turning_its_protocol_off_leaves_a_cast_going(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);

    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.casting.look_with.insert(Protocol::Fake, false);
        })
    });
    cx.run_until_parked();
    assert!(
        cx.update(|_, cx| Casting::devices(cx).is_empty()),
        "nothing more is found"
    );
    press(&mut cx, "space");
    wait(&mut cx, "the device to pause", |_| {
        calls(&fake, &tv).contains(&Call::Pause)
    });
    assert_eq!(
        view.read_with(&cx, |view, _| view.casting().cloned()),
        Some(tv)
    );
}

#[gpui::test]
fn subtitles_picked_on_the_block_change_on_the_device(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip-subs.mkv", false);
    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, None, cx)
    });
    let load = cast(window, &mut cx, &fake, &tv);
    assert_eq!(load.subtitles, None);
    assert!(load.url.ends_with("master.m3u8"), "Matroska goes as HLS");

    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(2), cx)
    });
    wait(&mut cx, "the device to get the subtitles", |_| {
        calls(&fake, &tv)
            .iter()
            .any(|call| matches!(call, Call::Subtitles(Some(_))))
    });
    let Some(Call::Subtitles(Some(subtitles))) = calls(&fake, &tv)
        .into_iter()
        .find(|call| matches!(call, Call::Subtitles(Some(_))))
    else {
        unreachable!()
    };
    assert_eq!(subtitles.name, "English");
    assert_eq!(subtitles.language.as_deref(), Some("eng"));
    let (status, vtt) = get(&subtitles.webvtt_url);
    assert_eq!(status, 200);
    let vtt = String::from_utf8(vtt).unwrap();
    assert!(vtt.starts_with("WEBVTT"), "{vtt}");
    assert!(vtt.contains("First"), "the file's cues: {vtt}");

    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, None, cx)
    });
    wait(&mut cx, "the device to hide them", |_| {
        calls(&fake, &tv).last() == Some(&Call::Subtitles(None))
    });
    assert_eq!(
        loads(&fake, &tv).len(),
        1,
        "subtitles change without loading again"
    );
}

#[gpui::test]
fn another_track_loads_it_again_with_the_subtitles(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip-subs.mkv", false);
    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(2), cx)
    });
    let first = cast(window, &mut cx, &fake, &tv);
    let subtitles = first.subtitles.clone().expect("the subtitles go along");

    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Audio, Some(1), cx)
    });
    wait(&mut cx, "it to load again", |_| {
        loads(&fake, &tv).len() == 2
    });
    let again = loads(&fake, &tv).remove(1);
    assert_ne!(again.url, first.url);
    let kept = again.subtitles.expect("the subtitles still go along");
    assert_eq!(kept.name, subtitles.name);
    assert_ne!(kept.webvtt_url, subtitles.webvtt_url, "served with it");
}

const BITMAPS_STAY: &str = "Bitmap subtitles stay on this computer";

fn stays_here(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> Vec<&'static str> {
    block(window, cx).read_with(cx, |view, cx| view.cast_stays_here(cx))
}

#[gpui::test]
fn bitmap_subtitles_stay_here_on_a_device_that_takes_only_files(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip-dvdsub.mkv", false);
    // It gets the file itself, which nothing draws them into.
    fake.screen(&tv).lock().profile = stream_server::Profile {
        files: vec![stream_server::Container::Matroska],
        hls: None,
        stream: false,
        ..stream_server::Profile::default()
    };
    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, None, cx)
    });
    let load = cast(window, &mut cx, &fake, &tv);
    assert_eq!(load.subtitles, None);
    assert!(stays_here(window, &mut cx).is_empty());

    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(2), cx)
    });
    wait(&mut cx, "the device to be told", |_| {
        calls(&fake, &tv).last() == Some(&Call::Subtitles(None))
    });
    assert_eq!(loads(&fake, &tv).len(), 1, "the file goes as it is");
    assert_eq!(stays_here(window, &mut cx), [BITMAPS_STAY]);
}

/// Open the file before (`-1`) or after (`1`) the block's in its folder,
/// once it knows which they are.
fn open_neighbor(view: &Entity<Block>, cx: &mut VisualTestContext, direction: i32) {
    wait(cx, "the block to look through its folder", |cx| {
        view.read_with(cx, |view, _| view.knows_neighbors())
    });
    view.update(cx, |view, cx| view.open_neighbor(direction, cx));
}

#[gpui::test]
fn the_next_file_goes_to_the_device_with_the_subtitles_beside_it(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip-subs.mkv", false);
    let view = block(window, &cx);
    let first = cast(window, &mut cx, &fake, &tv);
    assert_eq!(first.subtitles, None, "none are picked in that one");
    open_neighbor(&view, &mut cx, 1);
    wait(&mut cx, "the next file to load there", |_| {
        loads(&fake, &tv).len() == 2
    });
    let next = loads(&fake, &tv).remove(1);
    let subtitles = next.subtitles.expect("clip.srt goes along");
    let (status, vtt) = get(&subtitles.webvtt_url);
    assert_eq!(status, 200);
    assert!(String::from_utf8_lossy(&vtt).starts_with("WEBVTT"));
    assert_eq!(
        view.read_with(&cx, |view, _| view.casting().cloned()),
        Some(tv)
    );
}

/// The next file plays on the device where the one before did, and waits
/// there where that waited and files open paused; so it does here, if the
/// device goes away before it's seen to play it.
#[gpui::test]
fn the_next_file_plays_on_the_device_or_waits_as_it_would_here(cx: &mut TestAppContext) {
    for plays_on in [true, false] {
        let (window, mut cx, fake, tv) = start(cx, "clip-subs.mkv", true);
        let view = block(window, &cx);
        cast(window, &mut cx, &fake, &tv);
        cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.autoplay = false));
        if !plays_on {
            say(&fake, &tv, State::Paused, 0.5);
            wait(&mut cx, "it to be paused there", |cx| !plays(&view, cx));
        }
        open_neighbor(&view, &mut cx, 1);
        wait(&mut cx, "the next file to load there", |_| {
            loads(&fake, &tv).len() == 2
        });
        assert_eq!(loads(&fake, &tv).remove(1).autoplay, plays_on);
        assert_eq!(plays(&view, &cx), plays_on);
        assert!(!view.read_with(&cx, |view, _| view.would_wait()));

        fake.remove(&tv);
        wait(&mut cx, "the cast to end", |cx| {
            view.read_with(cx, |view, _| view.casting().is_none())
        });
        assert_eq!(plays(&view, &cx), plays_on);
    }
}

#[gpui::test]
fn the_next_file_goes_to_the_device_once_the_subtitles_beside_it_are_found(
    cx: &mut TestAppContext,
) {
    // In a folder of its own, its subtitles on a share slow to answer.
    let srt = std::fs::read(testing::fixture("clip.srt")).unwrap();
    let next = in_own_folder(
        &testing::fixture("clip.mp4"),
        "cast-slow-beside",
        &[("clip.srt", srt)],
    );
    let first = next.with_file_name("clip-subs.mkv");
    std::fs::copy(testing::fixture("clip-subs.mkv"), &first).unwrap();
    let held = held_open(next.with_file_name("clip.srt"));
    let (window, mut cx, fake, tv) = start(cx, first.to_str().unwrap(), false);
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);
    open_neighbor(&view, &mut cx, 1);
    // The share answers once it's asked for the file, no time passing.
    cx.run_until_parked();
    held.wait_reached(1);
    held.open();
    wait(&mut cx, "the next file to load there", |_| {
        loads(&fake, &tv).len() == 2
    });
    let next = loads(&fake, &tv).remove(1);
    assert!(next.subtitles.is_some(), "clip.srt didn't go along");
}

/// The app casting a song to a TV, about to go on with the next in its
/// folder, whose cover is on a share slow to answer: held at the gate, all
/// else of it known. What the TV was told to load, and the block.
fn next_with_its_cover_held(
    cx: &mut TestAppContext,
    test: &str,
) -> (
    VisualTestContext,
    impl Fn() -> Vec<Load> + use<>,
    Entity<Block>,
    Arc<Gate>,
) {
    let tiff = std::fs::read(media::testing::root().join("resources/macos/dmg-background.tiff"));
    let next = in_own_folder(
        &testing::fixture("tone.m4a"),
        test,
        &[("cover.tiff", tiff.unwrap())],
    );
    let first = next.with_file_name("a.m4a");
    std::fs::copy(&next, &first).unwrap();
    let (window, mut cx, fake, tv) = start(cx, first.to_str().unwrap(), false);
    let view = block(window, &cx);
    let known = |cx: &mut VisualTestContext, all: bool| {
        testing::wait_until(cx, |cx| {
            view.read_with(cx, |view, _| {
                let player = view.player();
                let known = player.is_known() && player.subtitles_settled();
                known && player.cover_known() == all
            })
        });
    };
    known(&mut cx, true);
    assert!(cast(window, &mut cx, &fake, &tv).cover.is_some());
    let held = held_cover(next.with_file_name("cover.tiff"));
    open_neighbor(&view, &mut cx, 1);
    cx.run_until_parked();
    held.wait_reached(1);
    known(&mut cx, false);
    testing::step_clock(&mut cx, Duration::from_millis(500));
    assert_eq!(loads(&fake, &tv).len(), 1, "it waits for the cover");
    (cx, move || loads(&fake, &tv), view, held)
}

#[gpui::test]
fn the_next_file_goes_to_the_device_once_its_cover_is_found(cx: &mut TestAppContext) {
    let (mut cx, loads, view, held) = next_with_its_cover_held(cx, "cast-slow-cover");
    held.open();
    // The share answers, no time passing.
    testing::wait_until(&mut cx, |cx| {
        view.read_with(cx, |view, _| view.player().cover_known())
    });
    wait(&mut cx, "the next file to load there", |_| {
        loads().len() == 2
    });
    let cover = loads().remove(1).cover.expect("its cover");
    assert_eq!(get(&cover.url).0, 200);
}

#[gpui::test]
fn the_next_file_goes_without_a_cover_that_takes_too_long(cx: &mut TestAppContext) {
    let (mut cx, loads, _, held) = next_with_its_cover_held(cx, "cast-no-cover");
    testing::step_clock(&mut cx, Duration::from_secs(2));
    wait(&mut cx, "the next file to load there", |_| {
        loads().len() == 2
    });
    assert_eq!(loads().remove(1).cover, None);
    held.open();
}

#[gpui::test]
fn the_previous_files_sound_goes_to_the_speaker_its_picture_staying_here(cx: &mut TestAppContext) {
    let (window, mut cx, fake, _) = start(cx, "clip.mp4", false);
    let speaker = speaker(&fake, "Kitchen");
    let view = block(window, &cx);
    assert!(cast(window, &mut cx, &fake, &speaker).picture_here);
    open_neighbor(&view, &mut cx, -1);
    wait(&mut cx, "the previous file to load there", |_| {
        loads(&fake, &speaker).len() == 2
    });
    let previous = loads(&fake, &speaker).remove(1);
    assert!(previous.picture_here, "only its sound goes");
    assert_eq!(previous.mime, "audio/aac");
    assert!(view.read_with(&cx, |view, _| view.casts_sound_only()));
    assert!(
        !shows(&mut cx, "play-here"),
        "the picture stays on the block"
    );
}

/// A speaker taking MP4 files, and a stream of AAC for the sound of
/// anything else.
fn speaker(fake: &FakeTarget, name: &str) -> Device {
    let speaker = fake.add(name, Shows::Sound);
    fake.screen(&speaker).lock().profile = stream_server::Profile {
        hls: None,
        hls_subtitles: false,
        sound_stream: vec![stream_server::Container::Aac],
        video: Vec::new(),
        max_size: None,
        ..stream_server::Profile::default()
    };
    speaker
}

/// With the picture here, its delay is done here, the picture following
/// the sound that much later or earlier: a speaker gets the sound as it
/// would without one.
#[gpui::test]
fn a_speaker_gets_the_sound_as_it_is_whatever_the_delay_here(cx: &mut TestAppContext) {
    let (window, mut cx, fake, _) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    let kitchen = speaker(&fake, "Kitchen");
    let (status, plain) = get(&cast(window, &mut cx, &fake, &kitchen).url);
    assert_eq!(status, 200);
    view.update(&mut cx, |view, cx| {
        view.shift_audio(Seconds(-0.5), cx);
        view.seek_to(Seconds(1.0), cx);
    });
    wait(&mut cx, "the speaker to seek", |_| {
        calls(&fake, &kitchen).contains(&Call::Seek(1.0))
    });
    assert_eq!(loads(&fake, &kitchen).len(), 1, "it isn't served again");
    let hall = speaker(&fake, "Hall");
    let (_, delayed) = get(&cast(window, &mut cx, &fake, &hall).url);
    assert!(!plain.is_empty());
    assert!(
        delayed == plain,
        "{} bytes, not {}",
        delayed.len(),
        plain.len()
    );
}

#[gpui::test]
fn speakers_are_offered_for_anything_with_sound_music_players_for_songs(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "tone.m4a", false);
    let speaker = speaker(&fake, "Kitchen");
    fake.add("Attic", Shows::Music);
    cx.update(|_, cx| Casting::refresh(cx));
    let offered = |cx: &mut VisualTestContext, holds| {
        cx.update(|_, cx| {
            Casting::devices_for(cx, holds)
                .into_iter()
                .map(|device| device.name)
                .collect::<Vec<_>>()
        })
    };
    let music = offered(&mut cx, Holds::Music);
    assert_eq!(music, ["Attic", "Kitchen", "Living Room"]);
    assert_eq!(offered(&mut cx, Holds::Any), ["Kitchen", "Living Room"]);
    assert_eq!(offered(&mut cx, Holds::Picture), ["Living Room"]);

    let load = cast(window, &mut cx, &fake, &speaker);
    assert_eq!(load.mime, "audio/mp4");
    assert!(!load.picture_here, "sound alone goes as it is");
    let (_, body) = get(&load.url);
    assert_eq!(body, std::fs::read(testing::fixture("tone.m4a")).unwrap());
    assert!(loads(&fake, &tv).is_empty());
}

#[gpui::test]
fn a_video_without_sound_doesnt_go_to_a_speaker(cx: &mut TestAppContext) {
    let (window, mut cx, fake, _) = start(cx, "clip-ip.mkv", false);
    let speaker = speaker(&fake, "Kitchen");
    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| view.cast_to(Some(speaker.clone()), cx));
    assert_eq!(view.read_with(&cx, |view, _| view.casting().cloned()), None);
    cx.run_until_parked();
    assert!(calls(&fake, &speaker).is_empty());
}

/// A music player isn't in the menu for a video, nor cast to by a command,
/// which says why; the TV it's cast to plays it on.
#[gpui::test]
fn a_video_doesnt_go_to_a_music_player(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", true);
    let attic = fake.add("Attic", Shows::Music);
    cx.update(|_, cx| Casting::refresh(cx));
    let view = block(window, &cx);
    click(&mut cx, "cast");
    assert!(shows(&mut cx, "cast-0"), "the TV");
    assert!(!shows(&mut cx, "cast-1"), "it alone");
    press(&mut cx, "escape");

    cast(window, &mut cx, &fake, &tv);
    let to = Invocation::new("cast.to").with_args(json!({"device": attic.id}));
    TestAppContext::update(&cx, |cx| api::run(to, cx)).unwrap();
    view.read_with(&cx, |view, _| {
        assert_eq!(view.casting(), Some(&tv));
        assert_eq!(
            view.noted().as_deref(),
            Some("Attic plays only music, and this is a video")
        );
    });
    cx.run_until_parked();
    assert!(calls(&fake, &attic).is_empty());
}

/// Picked before it's known what the file holds, a music player waits for
/// that: it plays a song, and a video plays on here.
#[gpui::test]
fn a_file_not_yet_known_goes_to_a_music_player_once_it_proves_a_song(cx: &mut TestAppContext) {
    for (file, goes) in [("tone.m4a", true), ("clip.mp4", false)] {
        let (window, mut cx) = testing::start(cx);
        let fake = FakeTarget::default();
        let attic = fake.add("Attic", Shows::Music);
        cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
        let (gate, body) = (Arc::new(Gate::default()), testing::fixture(file));
        let (held, folder) = (Arc::clone(&gate), body.parent().unwrap().to_owned());
        let at = http::serve_made(folder, move |_| {
            held.pass();
            std::fs::read(&body).ok()
        });
        let source = Source::Url(format!("http://{at}/{file}"));
        window
            .update(&mut cx, |player_window, _, cx| {
                player_window.open_sources(vec![source], cx)
            })
            .unwrap();
        cx.run_until_parked();
        gate.wait_reached(1);
        let view = block(window, &cx);
        let to = attic.clone();
        view.update(&mut cx, |view, cx| view.cast_to(Some(to), cx));
        cx.run_until_parked();
        assert!(calls(&fake, &attic).is_empty(), "{file}: not yet");
        gate.open();
        wait(&mut cx, "it to go there, or stay here", |cx| {
            !loads(&fake, &attic).is_empty()
                || view.read_with(cx, |view, _| view.casting().is_none())
        });
        assert_eq!(!loads(&fake, &attic).is_empty(), goes, "{file}");
        assert!(plays(&view, &cx), "{file}: there or here");
    }
}

/// With a music player, a video next in the playlist plays here.
#[gpui::test]
fn a_music_player_goes_on_to_no_video(cx: &mut TestAppContext) {
    let mp4 = std::fs::read(testing::fixture("clip.mp4")).unwrap();
    let song = in_own_folder(
        &testing::fixture("tune.flac"),
        "a-video-after-a-song",
        &[("video.mp4", mp4)],
    );
    let video = song.with_file_name("video.mp4");
    let (window, mut cx, fake, _) = start(cx, song.to_str().unwrap(), true);
    let attic = fake.add("Attic", Shows::Music);
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &attic);
    open_neighbor(&view, &mut cx, 1);
    wait(&mut cx, "the cast to end", |cx| {
        view.read_with(cx, |view, _| view.casting().is_none())
    });
    view.read_with(&cx, |view, _| {
        assert_eq!(view.file(), Some(video.as_path()));
        assert!(view.player().is_playing(), "here");
        let said = view.noted();
        assert_eq!(
            said.as_deref(),
            Some("Attic plays only music, and this is a video")
        );
    });
    assert_eq!(loads(&fake, &attic).len(), 1);
}

#[gpui::test]
fn the_sound_going_to_a_speaker_is_said_unless_notes_are_hidden(cx: &mut TestAppContext) {
    let (window, mut cx, fake, _) = start(cx, "clip.mp4", false);
    let kitchen = speaker(&fake, "Kitchen");
    let view = block(window, &cx);
    let noted = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.noted());
    cast(window, &mut cx, &fake, &kitchen);
    wait(&mut cx, "a note on where the sound is", |cx| {
        noted(cx).is_some()
    });
    assert_eq!(noted(&mut cx).as_deref(), Some("Sound on Kitchen"));
    view.update(&mut cx, |view, cx| view.end_cast(cx));

    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.over_video.notes = false));
    let bedroom = speaker(&fake, "Bedroom");
    cast(window, &mut cx, &fake, &bedroom);
    // Heard there: it's on.
    say(&fake, &bedroom, State::Playing, 0.5);
    wait(&mut cx, "the picture to be where the sound is", |cx| {
        view.read_with(cx, |view, _| (view.player().position() - 0.5).abs() < 1e-9)
    });
    assert_ne!(noted(&mut cx).as_deref(), Some("Sound on Bedroom"));
}

#[gpui::test]
fn a_videos_sound_goes_to_a_speaker_and_the_picture_here_follows_it(cx: &mut TestAppContext) {
    let (window, mut cx, fake, _) = start(cx, "clip.mp4", false);
    let speaker = speaker(&fake, "Kitchen");
    let view = block(window, &cx);
    let load = cast(window, &mut cx, &fake, &speaker);
    assert!(load.picture_here);
    assert!(load.autoplay, "it plays there, paused here or not");
    assert_eq!(load.mime, "audio/aac");
    assert_eq!(load.subtitles, None);
    let (status, body) = get(&load.url);
    assert_eq!(status, 200);
    assert!(
        body.len() > 7 && body[0] == 0xFF && body[1] & 0xF0 == 0xF0,
        "the sound alone, as ADTS"
    );
    assert!(view.read_with(&cx, |view, _| view.player().is_sound_elsewhere()));

    // Paused there, then playing, but not yet heard moving: the picture
    // waits, where it is.
    say(&fake, &speaker, State::Paused, 0.5);
    wait(&mut cx, "the picture to be where the sound is", |cx| {
        view.read_with(cx, |view, _| {
            !view.is_playing() && (view.player().position() - 0.5).abs() < 1e-9
        })
    });
    say(&fake, &speaker, State::Playing, 0.5);
    wait(&mut cx, "it to be heard playing", |cx| plays(&view, cx));
    assert!(!view.read_with(&cx, |view, _| view.player().is_playing()));
    assert!(
        !shows(&mut cx, "play-here"),
        "the picture stays on the block, not a panel saying where it went"
    );

    // Heard moving, the picture plays with it.
    say(&fake, &speaker, State::Playing, 0.6);
    wait(&mut cx, "the picture to play with the sound", |cx| {
        view.read_with(cx, |view, _| view.player().is_playing())
    });
    // Paused, as from its own buttons: the picture stops where it did.
    // Within a frame of it, a still picture stays where it is, so the
    // speaker stops where the picture can't be: behind it, at a time it
    // has passed already.
    say(&fake, &speaker, State::Paused, 0.4);
    wait(&mut cx, "the picture to stop where the sound did", |cx| {
        view.read_with(cx, |view, _| {
            !view.player().is_playing() && (view.player().position() - 0.4).abs() < 1e-9
        })
    });

    // The block's controls reach the speaker, and stop the picture at once.
    press(&mut cx, "space");
    wait(&mut cx, "the speaker to play", |_| {
        calls(&fake, &speaker).contains(&Call::Play)
    });
    say(&fake, &speaker, State::Playing, 1.3);
    wait(&mut cx, "the picture to play with the sound", |cx| {
        view.read_with(cx, |view, _| view.player().is_playing())
    });
    press(&mut cx, "space");
    assert!(!view.read_with(&cx, |view, _| view.player().is_playing()));
    wait(&mut cx, "the speaker to pause", |_| {
        calls(&fake, &speaker).contains(&Call::Pause)
    });
    // Behind the picture again, which played on from 1.3.
    say(&fake, &speaker, State::Paused, 1.2);
    wait(&mut cx, "the picture to be where the sound stopped", |cx| {
        view.read_with(cx, |view, _| (view.player().position() - 1.2).abs() < 1e-9)
    });

    view.update(&mut cx, |view, cx| view.cast_to(None, cx));
    let (casting, position, playing, elsewhere) = view.read_with(&cx, |view, _| {
        (
            view.casting().cloned(),
            view.player().position(),
            view.player().is_playing(),
            view.player().is_sound_elsewhere(),
        )
    });
    assert_eq!(casting, None);
    assert!((position - 1.2).abs() < 1e-9, "it stays at {position}");
    assert!(!playing, "paused, as the speaker was");
    assert!(!elsewhere, "the sound is back here");
    wait(&mut cx, "the speaker to stop", |_| {
        calls(&fake, &speaker).contains(&Call::Stop)
    });
}

#[gpui::test]
fn the_picture_here_shows_where_the_slider_is_dragged_and_the_speaker_goes_there(
    cx: &mut TestAppContext,
) {
    let (window, mut cx, fake, _) = start(cx, "clip.mp4", false);
    let speaker = speaker(&fake, "Kitchen");
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &speaker);
    say(&fake, &speaker, State::Paused, 0.25);
    wait(&mut cx, "the picture to be where the sound is", |cx| {
        view.read_with(cx, |view, _| (view.player().position() - 0.25).abs() < 1e-9)
    });

    let bar = find(&mut cx, "seek");
    let at = |fraction: f32| point(bar.left() + bar.size.width * fraction, bar.center().y);
    cx.simulate_mouse_move(at(0.5), None, Modifiers::none());
    cx.simulate_mouse_down(at(0.5), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(0.8), MouseButton::Left, Modifiers::none());
    let shown = view.read_with(&cx, |view, _| view.player().position());
    assert!(shown > 1.2, "the picture shows {shown}");
    // However often the block hears where the speaker is meanwhile.
    for _ in 0..10 {
        cx.executor().advance_clock(CAST_POLL);
        cx.run_until_parked();
    }
    let position = view.read_with(&cx, |view, _| view.player().position());
    assert_eq!(position, shown, "it stays where the slider is");
    assert!(
        !calls(&fake, &speaker)
            .iter()
            .any(|call| matches!(call, Call::Seek(_))),
        "the speaker waits for the slider to be let go"
    );

    cx.simulate_mouse_up(at(0.8), MouseButton::Left, Modifiers::none());
    wait(&mut cx, "the speaker to seek", |_| {
        calls(&fake, &speaker)
            .iter()
            .any(|call| matches!(call, Call::Seek(_)))
    });
    let sought = calls(&fake, &speaker)
        .into_iter()
        .find_map(|call| match call {
            Call::Seek(time) => Some(time),
            _ => None,
        });
    assert_eq!(sought, Some(shown), "where the picture showed");
}

#[gpui::test]
fn quitting_stops_the_device(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    let view = block(window, &cx);
    cast(window, &mut cx, &fake, &tv);
    say(&fake, &tv, State::Playing, 1.5);
    wait(&mut cx, "the bar to follow the device", |cx| {
        view.read_with(cx, |view, _| (view.position() - 1.5).abs() < 1e-9)
    });
    let stopping = window
        .update(&mut cx, |player_window, _, cx| player_window.stop_casts(cx))
        .unwrap();
    assert_eq!(stopping.len(), 1);
    cx.executor()
        .block_test(futures::future::join_all(stopping));
    assert_eq!(calls(&fake, &tv).last(), Some(&Call::Stop));
    // Where to resume is where the device was, not where the cast began.
    let kept = window
        .update(&mut cx, |player_window, _, cx| player_window.progress(cx))
        .unwrap();
    let [kept] = kept.as_slice() else {
        panic!("one file's progress, not {kept:?}");
    };
    let position = kept.position;
    assert!((position - 1.5).abs() < 0.05, "kept {position}");
}

#[gpui::test]
fn closing_the_last_window_quits_once_the_device_has_stopped(cx: &mut TestAppContext) {
    let (window, mut cx, fake, tv) = start(cx, "clip.mp4", false);
    cast(window, &mut cx, &fake, &tv);
    window
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    // What the app waits for as it quits.
    let stopping = TestAppContext::update(&cx, crate::app::stop_all_casts);
    assert_eq!(
        stopping.len(),
        1,
        "the closed window's device is waited for"
    );
    cx.executor()
        .block_test(futures::future::join_all(stopping));
    assert_eq!(calls(&fake, &tv).last(), Some(&Call::Stop));
}
