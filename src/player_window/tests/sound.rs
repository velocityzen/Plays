//! A block playing through an audio output of its own, picked from its
//! menu, and a window through the speakers of the screen it was sent or
//! dragged to, as someone at the screen would.

use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::{Bounds, DisplayId, TestAppContext, VisualTestContext, px, size};

use super::*;
use crate::api::commands::output;
use crate::api::commands::window::show_on_screen;
use crate::api::{self, Invocation};
use crate::audio::{AudioEngine, Bluetooth, Devices, Local, Route};
use crate::cast::fake::FakeTarget;
use crate::cast::{Casting, Shows};
use crate::media::output::{DeviceEvent, DeviceInfo, OpenError, Playing};
use crate::media::{AudioOutput, Mixer};
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::player_window::tests::open;
use crate::screens::{self, Screen};
use crate::settings::{AudioDevice, Save, ScreenSpeakers, Settings};
use crate::testing::{self, checked, click, find, fixture, hover, painted, shows, wait_until};
use crate::ui::theme::layout::WINDOW_SIZE;

/// Every block's mixer in `window`, and the device each plays through: its
/// own, or the speakers of the screen the window was sent to.
fn sound(
    window: PlayerWindowHandle,
    cx: &TestAppContext,
) -> (Vec<Arc<Mixer>>, Vec<Option<String>>) {
    window
        .read_with(cx, |player_window, cx| {
            let screen = player_window
                .screen_sound()
                .map(|device| device.name.clone());
            player_window
                .blocks
                .iter()
                .filter_map(|block| {
                    let view = block.read(cx);
                    let own = view.sound_device().map(|device| device.name.clone());
                    Some((view.player().mixer()?, own.or_else(|| screen.clone())))
                })
                .unzip()
        })
        .unwrap()
}

/// The outputs `outputs` lists, by id and name, as connected.
fn connected(outputs: &[(&str, &str)], cx: &mut VisualTestContext) {
    let devices = outputs
        .iter()
        .map(|&(id, name)| DeviceInfo {
            id: id.into(),
            name: name.into(),
            bluetooth: false,
            built_in_speakers: false,
        })
        .collect();
    cx.update(|_, cx| AudioEngine::set_devices(devices, cx));
}

/// The headings of the block's menu, top to bottom.
fn headings(cx: &mut VisualTestContext) -> Vec<String> {
    let mut headings: Vec<_> = painted(cx)
        .into_iter()
        .filter(|(text, _)| text.starts_with("Play "))
        .collect();
    headings.sort_by(|a, b| f32::from(a.1.origin.y).total_cmp(&f32::from(b.1.origin.y)));
    headings
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect()
}

/// Whether the row tagged `selector` is under the heading `heading`, the
/// last above it.
fn under(cx: &mut VisualTestContext, heading: &str, selector: &'static str) -> bool {
    let row = find(cx, selector).origin.y;
    painted(cx)
        .into_iter()
        .filter(|(text, bounds)| text.starts_with("Play ") && bounds.origin.y < row)
        .max_by(|a, b| f32::from(a.1.origin.y).total_cmp(&f32::from(b.1.origin.y)))
        .is_some_and(|(text, _)| text == heading)
}

#[gpui::test]
fn a_blocks_menu_says_where_its_picture_and_its_sound_play(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let fake = FakeTarget::default();
    let tv = fake.add("Den TV", Shows::Video);
    // A speaker cast to, whose id an AirPlay output's has too.
    let phantom = fake.add("Phantom", Shows::Sound);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    let airplay = format!("airplay:{}", phantom.id);
    connected(&[("desk", "Desk"), (&airplay, "Phantom")], &mut cx);
    click(&mut cx, "cast");
    assert_eq!(headings(&mut cx), ["Play Video On", "Play Audio On"]);
    assert!(under(&mut cx, "Play Video On", "cast-here"));
    assert!(under(&mut cx, "Play Video On", "cast-0"), "the TV");
    assert!(under(&mut cx, "Play Audio On", "sound-app"));
    assert!(under(&mut cx, "Play Audio On", "cast-1"), "the speaker");
    // As an output too, saying AirPlay, as the speaker cast to says DLNA.
    assert!(under(&mut cx, "Play Audio On", "sound-1"));
    assert!(shows(&mut cx, "sound-1-kind"));
    assert!(
        !shows(&mut cx, "sound-0-kind"),
        "this computer's own says nothing"
    );
    assert!(checked(&mut cx, "cast-here") && checked(&mut cx, "sound-app"));

    // Cast with its sound: that's where both play.
    let view = window
        .read_with(&cx, |player_window, _| player_window.blocks[0].clone())
        .unwrap();
    view.update(&mut cx, |view, cx| view.cast_to(Some(tv.clone()), cx));
    cx.run_until_parked();
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "cast-0") && !checked(&mut cx, "cast-here"));
    assert!(under(&mut cx, "Play Audio On", "sound-cast"));
    assert!(checked(&mut cx, "sound-cast"), "the TV plays its sound");
    assert!(!checked(&mut cx, "sound-app") && !checked(&mut cx, "sound-0"));

    // An output picked plays it here, through that.
    click(&mut cx, "sound-0");
    cx.run_until_parked();
    assert!(view.read_with(&cx, |view, _| view.casting().is_none()));
    assert_eq!(sound(window, &cx).1, [Some("Desk".into())]);
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "sound-0") && !checked(&mut cx, "sound-app"));
    click(&mut cx, "cast");

    // Its sound cast to the speaker: that's checked, not the output of
    // another kind with its id, nor its own.
    view.update(&mut cx, |view, cx| view.cast_to(Some(phantom.clone()), cx));
    cx.run_until_parked();
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "cast-1") && checked(&mut cx, "cast-here"));
    assert!(!checked(&mut cx, "sound-1") && !checked(&mut cx, "sound-0"));
    assert!(!shows(&mut cx, "sound-cast"), "listed once");
}

#[gpui::test]
fn a_bluetooth_output_says_so_on_a_blocks_menu(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["tone.m4a"], false);
    let output = |id: &str, name: &str, bluetooth| DeviceInfo {
        id: id.into(),
        name: name.into(),
        bluetooth,
        built_in_speakers: false,
    };
    let devices = vec![
        output("coreaudio:BuiltInSpeakerDevice", "Speakers", false),
        output("coreaudio:00-00-5E-00-53-01:output", "Radio", true),
    ];
    cx.update(|_, cx| AudioEngine::set_devices(devices, cx));
    click(&mut cx, "cast");
    // What's written on the row tagged `row`.
    let says = |cx: &mut VisualTestContext, row: &'static str| {
        let row = find(cx, row);
        painted(cx)
            .into_iter()
            .filter(|(_, bounds)| row.contains(&bounds.center()))
            .map(|(text, _)| text.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(says(&mut cx, "sound-1"), ["Radio", "Bluetooth"]);
    assert!(shows(&mut cx, "sound-1-kind"));
    assert_eq!(says(&mut cx, "sound-0"), ["Speakers"], "built in, nothing");
    assert!(!shows(&mut cx, "sound-0-kind"));
}

#[gpui::test]
fn a_blocks_picture_cast_checks_no_screen(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    cx.add_display(size(px(1920.), px(1080.)));
    let fake = FakeTarget::default();
    let tv = fake.add("Den TV", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "screen-0") != checked(&mut cx, "screen-1"));
    click(&mut cx, "cast");

    let view = window
        .read_with(&cx, |player_window, _| player_window.blocks[0].clone())
        .unwrap();
    view.update(&mut cx, |view, cx| view.cast_to(Some(tv.clone()), cx));
    cx.run_until_parked();
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "cast-0"));
    assert!(!checked(&mut cx, "screen-0") && !checked(&mut cx, "screen-1"));
}

#[gpui::test]
fn a_sound_files_menu_offers_every_device_for_its_sound(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["tone.m4a"], false);
    let fake = FakeTarget::default();
    fake.add("Den TV", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    click(&mut cx, "cast");
    assert_eq!(headings(&mut cx), ["Play Audio On"], "no picture to play");
    assert!(under(&mut cx, "Play Audio On", "cast-0"), "the TV plays it");
}

#[gpui::test]
fn the_app_playing_through_an_airplay_speaker_shows_on_a_blocks_menu(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let beamer = AudioDevice {
        id: "airplay:tv".into(),
        name: "Beamer".into(),
    };
    connected(&[("desk", "Desk"), ("airplay:tv", "Beamer")], &mut cx);
    click(&mut cx, "cast");
    assert!(!shows(&mut cx, "cast-selected"), "it plays here");
    let says = |cx: &mut VisualTestContext| {
        let output = find(cx, "sound-app-output");
        painted(cx)
            .into_iter()
            .find(|(_, bounds)| output.contains(&bounds.center()))
            .map(|(text, _)| text.to_string())
    };
    assert_eq!(says(&mut cx).as_deref(), Some("System Default"));

    // The menu still open.
    cx.dispatch_action(output::set_device(Some(&beamer)));
    cx.run_until_parked();
    assert!(shows(&mut cx, "cast-selected"), "lit, playing elsewhere");
    assert_eq!(says(&mut cx).as_deref(), Some("Beamer"));
    assert!(checked(&mut cx, "sound-app"), "as the app plays");
    let _ = window;
}

#[gpui::test]
fn a_block_plays_through_an_output_of_its_own(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let app = cx.update(|_, cx| AudioEngine::mixer(cx)).unwrap();
    let outputs = |cx: &mut VisualTestContext| cx.update(|_, cx| AudioEngine::other_outputs(cx));
    assert!(!shows(&mut cx, "cast"), "nothing to pick, with one output");

    connected(&[("desk", "Desk"), ("tv", "TV")], &mut cx);
    click(&mut cx, "cast");
    assert!(shows(&mut cx, "sound-app") && shows(&mut cx, "sound-1"));
    assert!(
        painted(&mut cx)
            .iter()
            .any(|(text, _)| *text == "Same as the App"),
        "as the palette and Audio → Block Output Device say"
    );
    assert!(!shows(&mut cx, "cast-here"), "nothing else to play on");
    assert!(!shows(&mut cx, "cast-selected"), "it plays as the app does");

    click(&mut cx, "sound-1");
    cx.run_until_parked();
    let (mixers, devices) = sound(window, &cx);
    assert_eq!(devices, [Some("TV".into())]);
    assert!(shows(&mut cx, "cast-selected"), "lit, playing elsewhere");
    assert!(!Arc::ptr_eq(&mixers[0], &app), "the block plays through it");
    assert_eq!(outputs(&mut cx), 1);
    let tv = mixers[0].clone();

    // Gone, it's listed still, checked, as the block waits for it.
    connected(&[("desk", "Desk")], &mut cx);
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "sound-missing"));
    assert_eq!(
        said_in(&mut cx, "sound-missing"),
        ["✓", "TV", crate::audio::outputs::NOT_CONNECTED],
        "as Audio → Block Output Device says"
    );
    click(&mut cx, "cast");
    connected(&[("desk", "Desk"), ("tv", "TV")], &mut cx);

    // A file opened beside it plays as the app does: only the block picked
    // plays through it.
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("tone.m4a")], cx)
        })
        .unwrap();
    wait_until(&mut cx, |cx| sound(window, cx).0.len() == 2);
    let (mixers, devices) = sound(window, &cx);
    assert!(Arc::ptr_eq(&mixers[0], &tv) && Arc::ptr_eq(&mixers[1], &app));
    assert_eq!(devices, [Some("TV".into()), None]);

    // Picked for it too, it shares the output.
    let name = |window: PlayerWindowHandle, at: usize, cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, cx| {
                player_window.blocks[at].read(cx).id().to_string()
            })
            .unwrap()
    };
    let (clip, tone) = (name(window, 0, &cx), name(window, 1, &cx));
    let pick = |block: &str, args| {
        Invocation::new("output.set_block_device")
            .with_args(args)
            .on_block(block)
    };
    let run = pick(&tone, serde_json::json!({"id": "tv"}));
    TestAppContext::update(&cx, |cx| api::run(run, cx)).unwrap();
    cx.run_until_parked();
    let (mixers, _) = sound(window, &cx);
    assert!(mixers.iter().all(|mixer| Arc::ptr_eq(mixer, &tv)));
    assert_eq!(outputs(&mut cx), 1, "one output for both");

    // A block popped out takes its device along.
    let before = cx.windows();
    hover(&mut cx, "block-1");
    click(&mut cx, "pop-out");
    cx.run_until_parked();
    let popped = cx
        .windows()
        .into_iter()
        .find(|window| !before.contains(window))
        .and_then(PlayerWindowHandle::of)
        .expect("a window for the block");
    assert_eq!(name(popped, 0, &cx), tone);
    let (mixers, devices) = sound(popped, &cx);
    assert_eq!(devices, [Some("TV".into())]);
    assert!(Arc::ptr_eq(&mixers[0], &tv));
    assert_eq!(outputs(&mut cx), 1);

    // The one left back to the app's output: the other keeps the device.
    let run = pick(&clip, serde_json::Value::Null);
    TestAppContext::update(&cx, |cx| api::run(run, cx)).unwrap();
    cx.run_until_parked();
    let (mixers, devices) = sound(window, &cx);
    assert_eq!(devices, [None]);
    assert!(Arc::ptr_eq(&mixers[0], &app));
    assert_eq!(outputs(&mut cx), 1);

    // Its last block closed, the output closes.
    popped
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(outputs(&mut cx), 0);
}

#[gpui::test]
fn a_block_closed_lets_go_of_its_output(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    connected(&[("desk", "Desk"), ("tv", "TV")], &mut cx);
    let outputs = |cx: &mut VisualTestContext| cx.update(|_, cx| AudioEngine::other_outputs(cx));
    let names: Vec<String> = window
        .read_with(&cx, |player_window, cx| {
            let views = player_window.blocks.iter().map(|block| block.read(cx));
            views.map(|view| view.id().to_string()).collect()
        })
        .unwrap();
    let run = |cx: &mut VisualTestContext, invocation: Invocation| {
        TestAppContext::update(cx, |cx| api::run(invocation, cx)).unwrap();
        cx.run_until_parked();
    };
    let pick = |block: &str| {
        Invocation::new("output.set_block_device")
            .with_args(serde_json::json!({"id": "tv"}))
            .on_block(block)
    };

    run(&mut cx, pick(&names[0]));
    assert_eq!(outputs(&mut cx), 1);
    run(&mut cx, Invocation::new("block.close").on_block(&names[0]));
    assert_eq!(outputs(&mut cx), 0, "closed with its block");

    run(&mut cx, pick(&names[1]));
    assert_eq!(outputs(&mut cx), 1);
    run(&mut cx, Invocation::new("block.close_all"));
    assert_eq!(outputs(&mut cx), 0, "closed with every block");
}

/// A block letting go of its output twice, as by closing it and then its
/// window, leaves the output to the block still playing through it.
#[gpui::test]
fn a_block_letting_go_of_its_output_twice_leaves_it_to_the_others(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    connected(&[("desk", "Desk"), ("tv", "TV")], &mut cx);
    let outputs = |cx: &mut VisualTestContext| cx.update(|_, cx| AudioEngine::other_outputs(cx));
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.blocks.clone())
        .unwrap();
    for block in &blocks {
        let pick = Invocation::new("output.set_block_device")
            .with_args(serde_json::json!({"id": "tv"}))
            .on_block(block.read_with(&cx, |view, _| view.id().to_string()));
        TestAppContext::update(&cx, |cx| api::run(pick, cx)).unwrap();
        cx.run_until_parked();
    }
    assert_eq!(outputs(&mut cx), 1);
    let tv = sound(window, &cx).0[1].clone();

    cx.update(|_, cx| {
        PlayerWindow::let_go_of_block_sound(&blocks[0], cx);
        PlayerWindow::let_go_of_block_sound(&blocks[0], cx);
    });
    cx.run_until_parked();
    assert_eq!(outputs(&mut cx), 1, "the other's still");
    let (mixers, devices) = sound(window, &cx);
    assert_eq!(devices[1].as_deref(), Some("TV"));
    assert!(Arc::ptr_eq(&mixers[1], &tv));

    cx.update(|_, cx| PlayerWindow::let_go_of_block_sound(&blocks[1], cx));
    cx.run_until_parked();
    assert_eq!(outputs(&mut cx), 0, "closed with the last");
}

/// Whether the window is full screen and away on another screen, once
/// it has drawn.
fn away(window: PlayerWindowHandle, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    window
        .read_with(cx, |player_window, _| player_window.is_away())
        .unwrap()
}

/// Have Output Device send the window full screen to screen `to`.
#[track_caller]
fn send(window: PlayerWindowHandle, to: u32, cx: &mut VisualTestContext) {
    cx.dispatch_action(show_on_screen(to));
    assert!(away(window, cx), "full screen on the other screen");
}

/// Leave full screen, which brings a window Output Device sent away back.
#[track_caller]
fn come_back(window: PlayerWindowHandle, cx: &mut VisualTestContext) {
    cx.update(|window, _| window.toggle_fullscreen());
    assert!(!away(window, cx), "back where it was");
}

#[gpui::test]
fn a_window_sent_to_a_screen_plays_through_its_speakers_until_it_comes_back(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let app = cx.update(|_, cx| AudioEngine::mixer(cx)).unwrap();
    // Two TVs, whose HDMI outputs are named after them, and a screen
    // without speakers. (The test window stays on a screen it was sent
    // to once it is back, as it has no frame to move.)
    let connect = || u32::from(cx.add_display(size(px(1920.), px(1080.))));
    let (den, attic, plain) = (connect(), connect(), connect());
    let named = |id: u32, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let screen = screens::list(cx).into_iter().find(|d| d.id == id);
            screen.expect("a screen").name
        })
    };
    let (den_tv, attic_tv) = (named(den, &mut cx), named(attic, &mut cx));
    cx.update(|_, cx| {
        let device = |id: &str, name: &str| DeviceInfo {
            id: id.into(),
            name: name.into(),
            bluetooth: false,
            built_in_speakers: false,
        };
        let devices = vec![
            device("desk", "Desk"),
            device("den", &den_tv),
            device("attic", &attic_tv),
        ];
        AudioEngine::set_devices(devices, cx);
    });
    let playing_through = |cx: &mut VisualTestContext| sound(window, cx).1[0].clone();

    send(window, den, &mut cx);
    let (mixers, devices) = sound(window, &cx);
    assert_eq!(devices[0].as_ref(), Some(&den_tv), "the TV's speakers");
    assert!(!Arc::ptr_eq(&mixers[0], &app));
    // Sent on, it follows; to a screen without speakers, it plays as it
    // did.
    send(window, attic, &mut cx);
    assert_eq!(playing_through(&mut cx).as_ref(), Some(&attic_tv));
    send(window, plain, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    send(window, den, &mut cx);
    assert_eq!(playing_through(&mut cx).as_ref(), Some(&den_tv));
    // Its speakers unpicked, as a TV forgotten is, the app's output.
    // Outside the window's update, as the app does.
    TestAppContext::update(&cx, |cx| AudioEngine::unpick("den", cx));
    cx.run_until_parked();
    assert_eq!(playing_through(&mut cx), None);
    come_back(window, &mut cx);
    let (mixers, devices) = sound(window, &cx);
    assert_eq!(devices, [None], "the app's output again");
    assert!(Arc::ptr_eq(&mixers[0], &app));
    assert_eq!(cx.update(|_, cx| AudioEngine::other_outputs(cx)), 0);

    // Full screen where it is, the sound stays.
    let here = cx.update(|window, cx| screens::of(window, cx)).unwrap();
    cx.dispatch_action(show_on_screen(here));
    cx.run_until_parked();
    assert!(cx.update(|window, _| window.is_fullscreen()));
    assert_eq!(playing_through(&mut cx), None);
    cx.update(|window, _| window.toggle_fullscreen());
    cx.run_until_parked();

    // An output picked for it, it keeps.
    cx.dispatch_action(output::set_block_device(Some(&AudioDevice {
        id: "desk".into(),
        name: "Desk".into(),
    })));
    send(window, attic, &mut cx);
    assert_eq!(playing_through(&mut cx).as_deref(), Some("Desk"));
    come_back(window, &mut cx);
    assert_eq!(playing_through(&mut cx).as_deref(), Some("Desk"));

    // An output picked while there, it keeps coming back.
    cx.dispatch_action(output::set_block_device(None));
    send(window, den, &mut cx);
    assert_eq!(playing_through(&mut cx).as_ref(), Some(&den_tv));
    cx.dispatch_action(output::set_block_device(Some(&AudioDevice {
        id: "desk".into(),
        name: "Desk".into(),
    })));
    cx.run_until_parked();
    come_back(window, &mut cx);
    assert_eq!(playing_through(&mut cx).as_deref(), Some("Desk"));

    // Settings say not to.
    cx.dispatch_action(output::set_block_device(None));
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.sound_follows_screen = false));
    send(window, attic, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    come_back(window, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
}

/// A laptop's screen the window is on, a screen with speakers named after
/// it, as a Studio Display's, and one without; the outputs the laptop's
/// speakers (`speakers`), that screen's (`studio`, named as the second
/// says) and AirPods (`airpods`), the app playing through the laptop's.
fn desk(cx: &mut VisualTestContext) -> ([DisplayId; 3], String) {
    let laptop = cx.update(|window, cx| window.display(cx)).unwrap().id();
    let studio = cx.add_display(size(px(2560.), px(1440.)));
    let plain = cx.add_display(size(px(1920.), px(1080.)));
    let speakers = cx.update(|_, cx| {
        let mut connected = screens::list(cx);
        for screen in &mut connected {
            screen.built_in = screen.id == u32::from(laptop);
        }
        let studio = connected.iter().find(|d| d.id == u32::from(studio));
        let speakers = format!("{} Speakers", studio.expect("a screen").name);
        screens::hooks::remember(connected, cx);
        speakers
    });
    laptop_speakers(true, &speakers, cx);
    app_plays_through("speakers", "MacBook Pro Speakers", cx);
    ([laptop, studio, plain], speakers)
}

/// The outputs `desk` lists, the laptop's its speakers or, with `false`,
/// headphones plugged into it; `studio`, the screen's.
fn laptop_speakers(speakers: bool, studio: &str, cx: &mut VisualTestContext) {
    let device = |id: &str, name: &str, built_in_speakers| DeviceInfo {
        id: id.into(),
        name: name.into(),
        bluetooth: id == "airpods",
        built_in_speakers,
    };
    let devices = vec![
        device("speakers", "MacBook Pro Speakers", speakers),
        device("studio", studio, false),
        device("airpods", "AirPods", false),
    ];
    cx.update(|_, cx| AudioEngine::set_devices(devices, cx));
}

/// Have the app play through output `id`, named `name`.
fn app_plays_through(id: &str, name: &str, cx: &mut VisualTestContext) {
    let device = AudioDevice {
        id: id.into(),
        name: name.into(),
    };
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.audio_output.device = Some(device)));
}

/// Drag the window onto screen `to`, as someone at the screen would, or
/// as macOS puts it back.
fn drag(to: DisplayId, cx: &mut VisualTestContext) {
    cx.simulate_move_to(to);
    cx.run_until_parked();
    let on = cx.update(|window, cx| screens::of(window, cx));
    assert_eq!(on, Some(u32::from(to)), "on the screen dragged to");
}

#[gpui::test]
fn a_window_dragged_to_another_screen_takes_its_sound_from_speakers_to_speakers(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let app = cx.update(|_, cx| AudioEngine::mixer(cx)).unwrap();
    let ([laptop, studio, plain], speakers) = desk(&mut cx);
    let playing_through = |cx: &mut VisualTestContext| sound(window, cx).1[0].clone();
    let others = |cx: &mut VisualTestContext| cx.update(|_, cx| AudioEngine::other_outputs(cx));

    drag(studio, &mut cx);
    let (mixers, devices) = sound(window, &cx);
    assert_eq!(devices, [Some(speakers.clone())]);
    assert!(!Arc::ptr_eq(&mixers[0], &app));
    assert!(!cx.update(|window, _| window.is_fullscreen()), "only moved");
    // To a screen without speakers, the app's output; and on again.
    drag(plain, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    assert_eq!(others(&mut cx), 0, "the screen's let go of");
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx).as_ref(), Some(&speakers));
    // Back, the laptop's speakers the app plays through.
    drag(laptop, &mut cx);
    let (mixers, devices) = sound(window, &cx);
    assert_eq!(devices, [None]);
    assert!(Arc::ptr_eq(&mixers[0], &app));
    assert_eq!(others(&mut cx), 0);

    // Not from headphones plugged into the laptop, nor from AirPods.
    laptop_speakers(false, &speakers, &mut cx);
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    drag(laptop, &mut cx);
    laptop_speakers(true, &speakers, &mut cx);
    app_plays_through("airpods", "AirPods", &mut cx);
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    drag(laptop, &mut cx);

    // From the screen's speakers the app plays through to the laptop's,
    // and back to playing as the app does.
    app_plays_through("studio", &speakers, &mut cx);
    drag(studio, &mut cx);
    drag(laptop, &mut cx);
    assert_eq!(
        playing_through(&mut cx).as_deref(),
        Some("MacBook Pro Speakers")
    );
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx), None, "as the app plays");
    app_plays_through("speakers", "MacBook Pro Speakers", &mut cx);
    drag(laptop, &mut cx);

    // The app's output changed while it follows the screen's speakers:
    // from those still, to the laptop's; and on, to the app's again.
    drag(studio, &mut cx);
    app_plays_through("airpods", "AirPods", &mut cx);
    drag(laptop, &mut cx);
    assert_eq!(
        playing_through(&mut cx).as_deref(),
        Some("MacBook Pro Speakers")
    );
    app_plays_through("speakers", "MacBook Pro Speakers", &mut cx);
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx).as_ref(), Some(&speakers));
    drag(laptop, &mut cx);
    assert_eq!(playing_through(&mut cx), None);

    // A block with an output of its own keeps it.
    let airpods = AudioDevice {
        id: "airpods".into(),
        name: "AirPods".into(),
    };
    cx.dispatch_action(output::set_block_device(Some(&airpods)));
    cx.run_until_parked();
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx).as_deref(), Some("AirPods"));
    drag(laptop, &mut cx);
    cx.dispatch_action(output::set_block_device(None));
    cx.run_until_parked();

    // Settings say not to.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.sound_follows_screen = false));
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
}

#[gpui::test]
fn a_window_output_device_sent_away_comes_back_to_the_sound_it_had(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let ([laptop, studio, _], speakers) = desk(&mut cx);
    let playing_through = |cx: &mut VisualTestContext| sound(window, cx).1[0].clone();
    // The app plays through the screen's speakers, the window on the
    // laptop never moved.
    app_plays_through("studio", &speakers, &mut cx);
    send(window, u32::from(studio), &mut cx);
    assert_eq!(playing_through(&mut cx).as_ref(), Some(&speakers));
    come_back(window, &mut cx);
    // Put back where it was, as macOS does: no move of its own.
    drag(laptop, &mut cx);
    assert_eq!(playing_through(&mut cx), None, "as the app plays");

    // Dragged there, then sent full screen to the laptop's screen, whose
    // speakers no output is named after: as it was.
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    send(window, u32::from(laptop), &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    come_back(window, &mut cx);
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
}

#[gpui::test]
fn a_blocks_menu_checks_the_speakers_its_window_follows(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let ([laptop, studio, _], _) = desk(&mut cx);
    let playing_through = |cx: &mut VisualTestContext| sound(window, cx).1[0].clone();
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "sound-app"));
    assert!(!shows(&mut cx, "sound-1-follows"));
    click(&mut cx, "cast");

    drag(studio, &mut cx);
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "sound-1") && shows(&mut cx, "sound-1-follows"));
    assert_eq!(
        said_in(&mut cx, "sound-1-follows"),
        [crate::audio::outputs::FOLLOWS_SCREEN],
        "as Audio → Block Output Device says"
    );
    assert!(!checked(&mut cx, "sound-app") && !checked(&mut cx, "sound-0"));
    assert!(!shows(&mut cx, "sound-0-follows"));
    click(&mut cx, "cast");

    // Its sound cast to a speaker: that's checked instead.
    let fake = FakeTarget::default();
    let phantom = fake.add("Phantom", Shows::Sound);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    let view = window
        .read_with(&cx, |player_window, _| player_window.blocks[0].clone())
        .unwrap();
    view.update(&mut cx, |view, cx| view.cast_to(Some(phantom.clone()), cx));
    cx.run_until_parked();
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "cast-0") && !checked(&mut cx, "sound-1"));
    assert!(!shows(&mut cx, "sound-1-follows"));
    click(&mut cx, "cast");
    view.update(&mut cx, |view, cx| view.cast_to(None, cx));
    cx.run_until_parked();

    // Same as the App picked, it plays as the app does, there too, moved
    // on the screen or not.
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "sound-1"), "followed again");
    click(&mut cx, "sound-app");
    cx.run_until_parked();
    assert_eq!(playing_through(&mut cx), None);
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "sound-app") && !checked(&mut cx, "sound-1"));
    assert!(!shows(&mut cx, "sound-1-follows"));
    click(&mut cx, "cast");
    cx.simulate_resize(size(px(800.), px(500.)));
    cx.run_until_parked();
    assert_eq!(playing_through(&mut cx), None);
    drag(laptop, &mut cx);
    assert_eq!(playing_through(&mut cx), None);

    // An output of its own picked instead: that's checked, not the
    // speakers its window follows, the screen back to Default as Settings
    // → Audio puts it.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.screen_speakers.clear()));
    drag(studio, &mut cx);
    click(&mut cx, "cast");
    click(&mut cx, "sound-2");
    cx.run_until_parked();
    click(&mut cx, "cast");
    assert!(checked(&mut cx, "sound-2") && !checked(&mut cx, "sound-1"));
    assert!(!shows(&mut cx, "sound-1-follows"));
    // Picked again, from Audio → Block Output Device, its window follows
    // still.
    cx.dispatch_action(output::set_block_device(Some(&AudioDevice {
        id: "airpods".into(),
        name: "AirPods".into(),
    })));
    cx.run_until_parked();
    let follows = window.read_with(&cx, |player_window, _| {
        player_window.screen_sound().is_some()
    });
    assert!(follows.unwrap());
}

/// Set what a window moved to `screen` does with its sound, as Settings
/// → Audio does.
fn set_screen(screen: DisplayId, choice: ScreenSpeakers, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        let screen = screens::list(cx)
            .into_iter()
            .find(|d| d.id == u32::from(screen));
        let name = screen.expect("a screen").name;
        Settings::update(cx, Save::Later, |s| {
            s.screen_speakers.insert(name, choice);
        });
    });
}

#[gpui::test]
fn a_screen_set_to_never_or_always_plays_as_it_says(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let ([laptop, studio, _], speakers) = desk(&mut cx);
    let playing_through = |cx: &mut VisualTestContext| sound(window, cx).1[0].clone();

    // Never: as the app plays, dragged or sent there.
    set_screen(studio, ScreenSpeakers::Never, &mut cx);
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    drag(laptop, &mut cx);
    send(window, u32::from(studio), &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    come_back(window, &mut cx);
    drag(laptop, &mut cx);

    // Always: from anything, AirPods too, whatever the switch says.
    app_plays_through("airpods", "AirPods", &mut cx);
    set_screen(studio, ScreenSpeakers::Default, &mut cx);
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx), None, "not from AirPods");
    drag(laptop, &mut cx);
    set_screen(studio, ScreenSpeakers::Always, &mut cx);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.sound_follows_screen = false));
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx).as_ref(), Some(&speakers));
    // To a screen on Default while the switch is off, as the app plays.
    drag(laptop, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    send(window, u32::from(studio), &mut cx);
    assert_eq!(playing_through(&mut cx).as_ref(), Some(&speakers));
    come_back(window, &mut cx);
    drag(laptop, &mut cx);
    // A laptop's screen, its speakers, sent or dragged there; the app's
    // output, as the app plays.
    set_screen(laptop, ScreenSpeakers::Always, &mut cx);
    drag(studio, &mut cx);
    let laptops = Some("MacBook Pro Speakers");
    send(window, u32::from(laptop), &mut cx);
    assert_eq!(playing_through(&mut cx).as_deref(), laptops);
    come_back(window, &mut cx);
    drag(studio, &mut cx);
    drag(laptop, &mut cx);
    assert_eq!(playing_through(&mut cx).as_deref(), laptops);
    app_plays_through("studio", &speakers, &mut cx);
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx), None);
    drag(laptop, &mut cx);

    // A block with an output of its own keeps it.
    cx.dispatch_action(output::set_block_device(Some(&AudioDevice {
        id: "airpods".into(),
        name: "AirPods".into(),
    })));
    cx.run_until_parked();
    drag(studio, &mut cx);
    assert_eq!(playing_through(&mut cx).as_deref(), Some("AirPods"));
}

#[gpui::test]
fn same_as_the_app_picked_as_a_window_follows_a_screens_speakers_sets_it_to_never(
    cx: &mut TestAppContext,
) {
    let (first, mut cx) = testing::start(cx);
    open(first, &mut cx, &["clip.mp4"], false);
    let ([laptop, studio, _], speakers) = desk(&mut cx);
    let second = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let mut second_cx = VisualTestContext::from_window(second.into(), &cx);
    open(second, &mut second_cx, &["clip.mp4"], false);
    let playing_through = |window, cx: &mut VisualTestContext| sound(window, cx).1[0].clone();
    let picked = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<Settings>().screen_speakers.clone())
    };
    let studios = speakers.trim_end_matches(" Speakers").to_owned();
    let never = BTreeMap::from([(studios, ScreenSpeakers::Never)]);

    // An output named after a screen, but no speakers behind it, as a
    // monitor's over HDMI can be: Same as the App, picked from Audio →
    // Block Output Device, plays both windows following it as the app
    // does, and sets the screen to Never.
    drag(studio, &mut cx);
    drag(studio, &mut second_cx);
    assert_eq!(
        playing_through(second, &mut second_cx).as_ref(),
        Some(&speakers)
    );
    cx.dispatch_action(output::set_block_device(None));
    cx.run_until_parked();
    assert_eq!(playing_through(first, &mut cx), None);
    assert_eq!(
        playing_through(second, &mut second_cx),
        None,
        "the other too"
    );
    assert_eq!(cx.update(|_, cx| AudioEngine::other_outputs(cx)), 0);
    assert_eq!(picked(&mut cx), never);
    drag(laptop, &mut cx);
    drag(studio, &mut cx);
    assert_eq!(playing_through(first, &mut cx), None);
    drag(laptop, &mut cx);

    // A window following other speakers, the laptop's, keeps them.
    set_screen(studio, ScreenSpeakers::Always, &mut cx);
    app_plays_through("studio", &speakers, &mut cx);
    drag(laptop, &mut second_cx);
    let laptops = Some("MacBook Pro Speakers");
    assert_eq!(playing_through(second, &mut second_cx).as_deref(), laptops);
    app_plays_through("speakers", "MacBook Pro Speakers", &mut cx);
    drag(studio, &mut cx);
    assert_eq!(playing_through(first, &mut cx).as_ref(), Some(&speakers));
    cx.dispatch_action(output::set_block_device(None));
    cx.run_until_parked();
    assert_eq!(playing_through(first, &mut cx), None);
    assert_eq!(playing_through(second, &mut second_cx).as_deref(), laptops);
    assert_eq!(picked(&mut cx), never, "Always too");

    // Playing as the app does, nothing to set.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.screen_speakers.clear()));
    cx.dispatch_action(output::set_block_device(None));
    cx.run_until_parked();
    assert_eq!(picked(&mut cx), BTreeMap::new());
}

/// This computer's outputs, faked: its speakers, the system's default,
/// and the speakers of the screen `add_display` connects first, named
/// after it.
fn computers_outputs() -> Vec<DeviceInfo> {
    let device = |id: &str, name: &str, built_in_speakers| DeviceInfo {
        id: id.into(),
        name: name.into(),
        bluetooth: false,
        built_in_speakers,
    };
    vec![
        device("speakers", "MacBook Pro Speakers", true),
        device("studio", "Screen 2 Speakers", false),
    ]
}

/// Play through output `id` of `computers_outputs`, or the default.
fn open_computers_output(
    output: &mut AudioOutput,
    id: Option<&str>,
    _: Box<dyn Fn(DeviceEvent) + Send>,
) -> Result<Playing, OpenError> {
    let outputs = computers_outputs();
    let device = match id {
        Some(id) => outputs.iter().find(|device| device.id == id),
        None => outputs.first(),
    };
    let device = device.ok_or(OpenError::Missing)?;
    output.play_nowhere();
    Ok(Playing {
        id: id.map(str::to_owned),
        name: device.name.clone(),
        rate: 48_000,
        channels: 2,
    })
}

#[gpui::test]
fn a_window_dragged_follows_from_the_speakers_the_app_plays_through(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        let devices = Devices {
            local: Local {
                list: computers_outputs,
                is_connected: |_| true,
                open: open_computers_output,
                watch: drop,
            },
            bluetooth: Bluetooth::NONE,
            speakers: None,
        };
        AudioEngine::start_with(devices, cx);
    });
    let playing = |cx: &mut TestAppContext| {
        cx.read(|cx| match AudioEngine::route(cx) {
            Some(Route::Device { playing, .. }) => Some(playing.clone()),
            _ => None,
        })
    };
    wait_until(&mut cx, |cx| {
        playing(cx).is_some() && cx.read(|cx| AudioEngine::devices(cx).len() == 2)
    });
    open(window, &mut cx, &["clip.mp4"], false);
    let laptop = cx.update(|window, cx| window.display(cx)).unwrap().id();
    let studio = cx.add_display(size(px(2560.), px(1440.)));
    cx.update(|_, cx| {
        let mut connected = screens::list(cx);
        for screen in &mut connected {
            screen.built_in = screen.id == u32::from(laptop);
        }
        let named = connected.iter().find(|d| d.id == u32::from(studio));
        assert_eq!(named.unwrap().name, "Screen 2", "as its speakers say");
        screens::hooks::remember(connected, cx);
    });
    let playing_through = |cx: &mut VisualTestContext| sound(window, cx).1[0].clone();

    // System Default, which is the laptop's speakers.
    assert_eq!(playing(&mut cx).unwrap().id, None);
    drag(studio, &mut cx);
    assert_eq!(
        playing_through(&mut cx).as_deref(),
        Some("Screen 2 Speakers")
    );
    drag(laptop, &mut cx);
    assert_eq!(playing_through(&mut cx), None);

    // Picked in Settings.
    app_plays_through("speakers", "MacBook Pro Speakers", &mut cx);
    wait_until(&mut cx, |cx| {
        playing(cx).is_some_and(|playing| playing.id.as_deref() == Some("speakers"))
    });
    drag(studio, &mut cx);
    assert_eq!(
        playing_through(&mut cx).as_deref(),
        Some("Screen 2 Speakers")
    );
}

// Which output is a screen's speakers, without a window.

fn outputs(names: &[&str]) -> Vec<DeviceInfo> {
    names
        .iter()
        .enumerate()
        .map(|(index, name)| DeviceInfo {
            id: format!("output-{index}"),
            name: (*name).to_owned(),
            bluetooth: false,
            built_in_speakers: false,
        })
        .collect()
}

fn speakers(screen: &str, names: &[&str]) -> Option<String> {
    speakers_of(screen, &outputs(names)).map(|device| device.name.clone())
}

/// The speakers `window` plays through, sent or dragged to their screen,
/// or opened there, if any.
fn screen_sound(window: PlayerWindowHandle, cx: &TestAppContext) -> Option<String> {
    window
        .read_with(cx, |player_window, _| {
            (player_window.screen_sound()).map(|device| device.name.clone())
        })
        .unwrap()
}

/// A window opened on screen `on`, once it's made.
fn opened_on(on: DisplayId, cx: &mut VisualTestContext) -> PlayerWindowHandle {
    let window = cx
        .update(|_, cx| {
            let bounds = Bounds::centered(Some(on), WINDOW_SIZE, cx);
            PlayerWindow::open_window_at(Some(on), bounds, cx)
        })
        .expect("opening a window");
    cx.run_until_parked();
    let on_screen = window.update(cx, |_, window, cx| screens::of(window, cx));
    assert_eq!(on_screen.unwrap(), Some(u32::from(on)), "opened there");
    window
}

/// A window that opens on a screen plays as one dragged there from the
/// screen whose speakers the app plays through would: through its
/// speakers, as Settings say for it. Not on one without, nor where the
/// app plays through AirPods, nor where Settings say never.
#[gpui::test]
fn a_window_that_opens_on_a_screen_plays_through_its_speakers(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let ([laptop, studio, plain], speakers) = desk(&mut cx);
    let opened = |on, cx: &mut VisualTestContext| screen_sound(opened_on(on, cx), cx);
    assert_eq!(opened(studio, &mut cx), Some(speakers.clone()));
    assert_eq!(opened(plain, &mut cx), None, "no speakers");
    assert_eq!(opened(laptop, &mut cx), None, "as the app plays");
    app_plays_through("airpods", "AirPods", &mut cx);
    assert_eq!(opened(studio, &mut cx), None, "from AirPods");
    app_plays_through("speakers", "MacBook Pro Speakers", &mut cx);
    let name = cx.update(|_, cx| {
        let connected = screens::connected(cx);
        let screen = connected
            .iter()
            .find(|screen| screen.id == u32::from(studio));
        screen.expect("a screen").name.clone()
    });
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.screen_speakers.insert(name, ScreenSpeakers::Never);
        })
    });
    assert_eq!(opened(studio, &mut cx), None, "never there");
}

/// A window that opens as the app starts, before its outputs are listed
/// or the one it plays through is known, plays through its screen's
/// speakers once they are; and stays as it is as they change after.
#[gpui::test]
fn a_window_that_opens_before_the_outputs_are_known_follows_its_screen_once_they_are(
    cx: &mut TestAppContext,
) {
    let (_, mut cx) = testing::start(cx);
    let ([_, studio, _], speakers) = desk(&mut cx);
    cx.update(|_, cx| AudioEngine::set_devices(Vec::new(), cx));
    let window = opened_on(studio, &mut cx);
    assert_eq!(screen_sound(window, &cx), None, "none listed");
    laptop_speakers(true, &speakers, &mut cx);
    cx.run_until_parked();
    assert_eq!(screen_sound(window, &cx), Some(speakers.clone()), "listed");

    // The app's output not known yet.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.audio_output.device = None));
    let window = opened_on(studio, &mut cx);
    assert_eq!(screen_sound(window, &cx), None, "the app's not known");
    app_plays_through("speakers", "MacBook Pro Speakers", &mut cx);
    cx.run_until_parked();
    assert_eq!(screen_sound(window, &cx), Some(speakers.clone()), "known");
    // Then it's where it was: the app's output going elsewhere is no move.
    app_plays_through("airpods", "AirPods", &mut cx);
    cx.run_until_parked();
    assert_eq!(screen_sound(window, &cx), Some(speakers));
}

#[test]
fn a_screens_speakers_are_the_output_named_after_it() {
    let mac = ["MacBook Pro Speakers", "AirPods Pro", "LG TV SSCR2"];
    assert_eq!(
        speakers("LG TV SSCR2", &mac).as_deref(),
        Some("LG TV SSCR2")
    );
    assert_eq!(
        speakers("lg tv  sscr2", &mac).as_deref(),
        Some("LG TV SSCR2")
    );
    assert_eq!(
        speakers("Built-in Retina Display", &mac),
        None,
        "none of its own"
    );

    assert_eq!(
        speakers("Studio Display", &["Studio Display Speakers", "AirPods"]).as_deref(),
        Some("Studio Display Speakers"),
    );
    assert_eq!(
        speakers("DELL U2720Q (DP-1)", &["DELL U2720Q", "Headphones"]).as_deref(),
        Some("DELL U2720Q"),
        "a screen named with its connector too",
    );
    assert_eq!(
        speakers("LG TV", &["LG TV SSCR2", "LG TV Soundbar"]),
        None,
        "not one of two",
    );
    assert_eq!(
        speakers("LG TV", &["LG TV", "LG TV Soundbar"]).as_deref(),
        Some("LG TV"),
        "the one named as it is, first",
    );
    assert_eq!(speakers("TV", &["TVS Speakers"]), None, "word for word");
    assert_eq!(speakers("", &["Speakers"]), None);
}

#[test]
fn a_laptops_screen_has_the_laptops_speakers() {
    let screen = |name: &str, built_in| Screen {
        id: 1,
        name: name.into(),
        bounds: Bounds::default(),
        built_in,
    };
    let mut devices = outputs(&["MacBook Pro Speakers", "Studio Display Speakers"]);
    devices[0].built_in_speakers = true;
    let of = |screen: &Screen, devices: &[DeviceInfo]| {
        super::speakers(screen, devices).map(|device| device.name.clone())
    };
    let laptop = screen("Built-in Retina Display", true);
    assert_eq!(
        of(&laptop, &devices).as_deref(),
        Some("MacBook Pro Speakers")
    );
    assert_eq!(
        of(&screen("Studio Display", false), &devices).as_deref(),
        Some("Studio Display Speakers"),
    );
    assert_eq!(
        of(&screen("DELL U2720Q", false), &devices),
        None,
        "not the laptop's"
    );
    // Headphones plugged into it, as macOS says.
    devices[0].built_in_speakers = false;
    assert_eq!(of(&laptop, &devices), None);
}

/// The text painted in what `selector` finds, in the order it's painted.
fn said_in(cx: &mut VisualTestContext, selector: &'static str) -> Vec<String> {
    let found = find(cx, selector);
    painted(cx)
        .into_iter()
        .filter(|(_, bounds)| found.contains(&bounds.center()))
        .map(|(text, _)| text.to_string())
        .collect()
}
