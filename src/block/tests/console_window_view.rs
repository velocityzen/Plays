use std::path::PathBuf;

use gpui::{Decorations, Entity, SharedString, TestAppContext, Tiling, VisualTestContext, px};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Invocation};
use crate::testing::{self, click, fixture, scroll_to, shows};
use media::Source;
use media::tracks::TrackKind;

/// The app with a block playing `file` and its console window open, in
/// front: the player window's context, the block, and the console's.
pub(in crate::block) fn console_of(
    cx: &mut TestAppContext,
    file: &str,
) -> (VisualTestContext, Entity<Block>, VisualTestContext) {
    console_at(cx, fixture(file))
}

/// As `console_of`, the file at `path`.
fn console_at(
    cx: &mut TestAppContext,
    path: PathBuf,
) -> (VisualTestContext, Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![path], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    run(&mut cx, &block, "block.console.window.on", Value::Null);
    let handle = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<ConsoleWindowView>())
        .expect("a console window");
    let mut console = VisualTestContext::from_window(handle.into(), &cx);
    console.update(|window, _| window.activate_window());
    console.run_until_parked();
    (cx, block, console)
}

/// Run `command` on `block`, given `args`.
fn run(cx: &mut VisualTestContext, block: &Entity<Block>, command: &str, args: Value) {
    let name = block.read_with(cx, |block, _| block.id().to_string());
    TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).with_args(args).on_block(name), cx)
    })
    .unwrap();
    cx.run_until_parked();
}

/// What's drawn of the text in the element tagged `selector`.
pub(in crate::block) fn text_in(cx: &mut VisualTestContext, selector: &'static str) -> Vec<String> {
    let bounds = testing::find(cx, selector);
    testing::painted(cx)
        .into_iter()
        .filter(|(_, at)| bounds.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .collect()
}

/// Whether `text` is drawn anywhere in the window.
pub(in crate::block) fn drawn(cx: &mut VisualTestContext, text: &str) -> bool {
    testing::painted(cx).iter().any(|(drawn, _)| drawn == text)
}

/// The console window's title, as last set.
fn title(cx: &VisualTestContext) -> SharedString {
    let view = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<ConsoleWindowView>())
        .expect("a console window");
    view.read_with(cx, |view, _| view.title.clone()).unwrap()
}

/// Let the window catch up with what changed elsewhere, as it does on its
/// own while open.
pub(in crate::block) fn refreshed(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(REFRESH);
    cx.run_until_parked();
}

#[gpui::test]
fn says_what_the_console_says_under_a_heading_each(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_of(cx, "clip-languages.mkv");
    for heading in ["File", "Video", "Audio", "Subtitles"] {
        assert!(drawn(&mut console, heading), "{heading}");
    }
    for label in ["Format", "Time", "Decoder", "Shown", "Output", DELAY] {
        assert!(drawn(&mut console, label), "{label}");
    }
    assert_eq!(title(&console), "Console — clip-languages.mkv");
    let shows_console = block.read_with(&console, |block, _| block.shows_console());
    assert!(!shows_console, "and nothing over the video");
}

/// The heading of the group under `title`, tagged `fold-TITLE`, and its
/// rows, as the window drew them last: whether they're there.
fn open_in_last_frame(cx: &mut VisualTestContext, title: &str) -> bool {
    let rows = format!("fold-{title}-rows").leak();
    cx.debug_bounds(rows).is_some()
}

/// The icon drawn in the heading of the group under `title`.
fn chevron(cx: &mut VisualTestContext, title: &str) -> SharedString {
    let heading = testing::find(cx, format!("fold-{title}").leak());
    ui::testing::icons(cx)
        .into_iter()
        .find(|(_, at, _)| heading.contains(&at.center()))
        .expect("its chevron")
        .0
}

/// The console windows open, each with its block.
fn console_windows(cx: &mut VisualTestContext) -> Vec<(Entity<Block>, VisualTestContext)> {
    let windows: Vec<_> = cx
        .windows()
        .into_iter()
        .filter_map(|window| window.downcast::<ConsoleWindowView>())
        .collect();
    windows
        .into_iter()
        .map(|handle| {
            let block = handle
                .read_with(cx, |view, _| view.block.upgrade())
                .unwrap()
                .expect("its block");
            let console = VisualTestContext::from_window(handle.into(), cx);
            console.run_until_parked();
            (block, console)
        })
        .collect()
}

/// A click on a group's heading folds it to the heading, its chevron
/// turned, and the others stay open; the window draws it at once. Closed
/// and opened again, the window opens with it folded, and a click opens
/// it again.
#[gpui::test]
fn a_group_folds_to_its_heading_and_opens_so_again(cx: &mut TestAppContext) {
    let (mut player, block, mut console) = console_of(cx, "clip-languages.mkv");
    let headings = ["File", "Video", "Audio", "Subtitles"];
    for heading in headings {
        assert!(open_in_last_frame(&mut console, heading), "{heading}");
    }
    assert_eq!(chevron(&mut console, "Video"), "icons/chevron-down.svg");
    click(&mut console, "fold-Video");
    console.run_until_parked();
    assert!(!open_in_last_frame(&mut console, "Video"), "drawn at once");
    assert!(drawn(&mut console, "Video"), "its heading stays");
    assert_eq!(chevron(&mut console, "Video"), "icons/chevron-right.svg");
    let kept = console.update(|_, cx| {
        (
            folded::CONSOLE.folded("Video", cx),
            folded::TELEMETRY.folded("Video", cx),
        )
    });
    assert_eq!(kept, (true, false), "kept as the console's");
    for heading in ["File", "Audio", "Subtitles"] {
        assert!(open_in_last_frame(&mut console, heading), "{heading}");
    }

    run(&mut player, &block, "block.console.window.off", Value::Null);
    run(&mut player, &block, "block.console.window.on", Value::Null);
    let [(_, mut console)] = console_windows(&mut player).try_into().ok().unwrap();
    console.update(|window, _| window.activate_window());
    assert!(!shows(&mut console, "fold-Video-rows"), "opens folded");
    assert!(shows(&mut console, "fold-Audio-rows"));
    click(&mut console, "fold-Video");
    console.run_until_parked();
    assert!(open_in_last_frame(&mut console, "Video"));
}

/// A group folded in one block's console window folds in another's at
/// once, and opened there, opens in both. The File group, at the top of
/// each, is in view to click.
#[gpui::test]
fn a_group_folded_in_one_console_window_folds_in_every_one(cx: &mut TestAppContext) {
    let (window, mut player) = testing::start(cx);
    let files = ["clip-languages.mkv", "clip.mp4"].map(fixture).to_vec();
    window
        .update(&mut player, |player_window, _, cx| {
            player_window.open_paths(files, cx)
        })
        .unwrap();
    testing::wait_until(&mut player, |cx| {
        testing::tick_and_check_started(window, 2, cx)
    });
    let blocks = window
        .read_with(&player, |player_window, _| player_window.all_blocks())
        .unwrap();
    for block in &blocks {
        run(&mut player, block, "block.console.window.on", Value::Null);
    }
    let [(_, mut one), (_, mut other)] = console_windows(&mut player).try_into().ok().unwrap();
    let front = |cx: &mut VisualTestContext| cx.update(|window, _| window.activate_window());
    front(&mut one);
    click(&mut one, "fold-File");
    one.run_until_parked();
    assert!(!open_in_last_frame(&mut one, "File"));
    assert!(!open_in_last_frame(&mut other, "File"), "at once");
    assert!(open_in_last_frame(&mut other, "Video"));
    front(&mut other);
    click(&mut other, "fold-File");
    other.run_until_parked();
    assert!(open_in_last_frame(&mut one, "File"));
    assert!(open_in_last_frame(&mut other, "File"));
}

#[gpui::test]
fn picks_its_tracks_and_adds_files(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_of(cx, "clip-languages.mkv");
    let picked = |console: &mut VisualTestContext, kind| {
        block.read_with(console, |block, _| block.picked(kind))
    };
    assert_eq!(picked(&mut console, TrackKind::Audio), Some(1));
    assert!(shows(&mut console, "audio-track-1") && shows(&mut console, "audio-track-2"));
    assert!(testing::checked(&mut console, "audio-track-1"));
    assert!(!testing::checked(&mut console, "audio-track-2"));
    assert!(
        !shows(&mut console, "video-track-1"),
        "one video track, nothing to pick"
    );

    scroll_to(&mut console, "audio-track-2");
    click(&mut console, "audio-track-2");
    testing::wait_until(&mut console, |cx| {
        block.read_with(cx, |block, _| block.picked(TrackKind::Audio)) == Some(2)
    });
    refreshed(&mut console);
    assert!(
        testing::checked(&mut console, "audio-track-2"),
        "checked as it plays"
    );
    assert!(!testing::checked(&mut console, "audio-track-1"));

    scroll_to(&mut console, "subtitles-track-2");
    click(&mut console, "subtitles-track-2");
    testing::wait_until(&mut console, |cx| {
        block.read_with(cx, |block, _| block.picked(TrackKind::Subtitle)) == Some(2)
    });
    scroll_to(&mut console, "subtitles-track-off");
    click(&mut console, "subtitles-track-off");
    testing::wait_until(&mut console, |cx| {
        block
            .read_with(cx, |block, _| block.picked(TrackKind::Subtitle))
            .is_none()
    });

    let name = block.read_with(&console, |block, _| block.id().to_string());
    console.update(|_, cx| api::hooks::intercept(cx));
    for (button, command) in [
        ("add-audio-file", "block.audio.add_file"),
        ("add-subtitle-file", "block.subtitles.add_file"),
    ] {
        scroll_to(&mut console, button);
        click(&mut console, button);
        console.run_until_parked();
        assert_eq!(
            console.update(|_, cx| api::hooks::recorded(cx)),
            [Invocation::new(command)
                .with_args(Value::Null)
                .on_block(&name)],
            "{button} asks for a file"
        );
    }
}

#[gpui::test]
fn fits_reshapes_and_crops_its_picture(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_of(cx, "clip.mp4");
    let picture = |console: &mut VisualTestContext| {
        block.read_with(console, |block, _| {
            let adjustments = block.adjustments();
            (
                block.fit(),
                adjustments.aspect.map(|ratio| ratio.name),
                adjustments.crop.map(|ratio| ratio.name),
            )
        })
    };
    assert_eq!(picture(&mut console), (VideoFit::Fit, None, None));

    click(&mut console, "fit-Fill");
    click(&mut console, "aspect-ratio-16:9");
    click(&mut console, "crop-2.39:1");
    console.run_until_parked();
    assert_eq!(
        picture(&mut console),
        (VideoFit::Fill, Some("16:9"), Some("2.39:1"))
    );

    click(&mut console, "fit-Fit");
    click(&mut console, "aspect-ratio-Original");
    click(&mut console, "crop-None");
    console.run_until_parked();
    assert_eq!(picture(&mut console), (VideoFit::Fit, None, None), "back");
}

#[gpui::test]
fn moves_the_delays_earlier_later_and_back(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_of(cx, "clip-languages.mkv");
    // In milliseconds: they're kept as f32.
    let delays = |console: &mut VisualTestContext| {
        block.read_with(console, |block, _| {
            let player = block.player();
            let ms = |seconds: f64| (seconds * 1000.0).round() as i64;
            (ms(player.audio_delay()), ms(player.subtitle_delay()))
        })
    };
    assert_eq!(text_in(&mut console, "audio-delay"), ["+0.00 s"]);
    assert!(
        !shows(&mut console, "subtitles-delay"),
        "subtitles that don't show have none"
    );

    // At none, Reset does nothing.
    console.update(|_, cx| api::hooks::record(cx));
    scroll_to(&mut console, "audio-reset-delay");
    click(&mut console, "audio-reset-delay");
    console.run_until_parked();
    assert_eq!(console.update(|_, cx| api::hooks::recorded(cx)), []);

    click(&mut console, "audio-later");
    click(&mut console, "audio-later");
    click(&mut console, "audio-earlier");
    console.run_until_parked();
    assert_eq!(delays(&mut console).0, 50);
    assert_eq!(text_in(&mut console, "audio-delay"), ["+0.05 s"]);
    click(&mut console, "audio-reset-delay");
    console.run_until_parked();
    assert_eq!(delays(&mut console).0, 0, "back");

    scroll_to(&mut console, "subtitles-track-1");
    click(&mut console, "subtitles-track-1");
    testing::wait_until(&mut console, |cx| {
        block.read_with(cx, |block, _| block.picked(TrackKind::Subtitle)) == Some(1)
    });
    refreshed(&mut console);
    console.update(|_, cx| api::hooks::recorded(cx));
    scroll_to(&mut console, "subtitles-reset-delay");
    click(&mut console, "subtitles-reset-delay");
    console.run_until_parked();
    assert_eq!(
        console.update(|_, cx| api::hooks::recorded(cx)),
        [],
        "none to undo"
    );
    scroll_to(&mut console, "subtitles-earlier");
    click(&mut console, "subtitles-earlier");
    console.run_until_parked();
    assert_eq!(delays(&mut console).1, -100);
    assert_eq!(text_in(&mut console, "subtitles-delay"), ["-0.1 s"]);
    click(&mut console, "subtitles-reset-delay");
    console.run_until_parked();
    assert_eq!(delays(&mut console).1, 0);
}

/// Each effect of the sound has a switch: the boost of the center channel
/// only where there is one, or where it's still on.
#[gpui::test]
fn turns_the_sounds_effects_on_and_off(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_at(cx, testing::surround_sound());
    let effects = |console: &mut VisualTestContext| {
        block.read_with(console, |block, _| {
            (block.effects().night_mode, block.effects().dialogue_boost)
        })
    };
    let flip = |console: &mut VisualTestContext, switch| {
        scroll_to(console, switch);
        click(console, switch);
        console.run_until_parked();
    };
    flip(&mut console, "night-mode");
    assert_eq!(effects(&mut console), (true, false));
    flip(&mut console, "dialogue-boost");
    assert_eq!(effects(&mut console), (true, true));
    assert!(drawn(&mut console, "night mode · dialogue boost"));
    flip(&mut console, "night-mode");
    assert_eq!(effects(&mut console), (false, true));
    let same_loudness = |console: &mut VisualTestContext| {
        block.read_with(console, |block, _| block.effects().same_loudness)
    };
    flip(&mut console, "same-loudness");
    assert!(same_loudness(&mut console));
    flip(&mut console, "same-loudness");
    assert!(!same_loudness(&mut console));
    let skips = |console: &mut VisualTestContext| {
        block.read_with(console, |block, _| block.effects().skip_silence)
    };
    flip(&mut console, "skip-silence");
    assert!(skips(&mut console));

    // A mono file after it.
    block.update(&mut console, |block, cx| {
        block.play_instead(fixture("tone.m4a"), cx)
    });
    testing::wait_until(&mut console, |cx| {
        block.read_with(cx, |block, _| block.player().is_known())
    });
    refreshed(&mut console);
    flip(&mut console, "dialogue-boost");
    assert_eq!(effects(&mut console), (false, false), "it still turns off");
    refreshed(&mut console);
    flip(&mut console, "dialogue-boost");
    assert_eq!(effects(&mut console), (false, false), "nothing to boost");
    assert!(skips(&mut console), "for each file");
    flip(&mut console, "skip-silence");
    assert!(!skips(&mut console));
}

#[gpui::test]
fn keeps_up_with_what_changes_elsewhere(cx: &mut TestAppContext) {
    let (mut player, block, mut console) = console_of(cx, "clip-languages.mkv");
    run(&mut player, &block, "block.audio.later", Value::Null);
    run(
        &mut player,
        &block,
        "block.rename",
        json!({"label": "Intro"}),
    );
    refreshed(&mut console);
    assert_eq!(text_in(&mut console, "audio-delay"), ["+0.05 s"]);
    assert_eq!(title(&console), "Console — Intro", "named as it is");
}

#[gpui::test]
fn a_sound_file_has_no_picture_or_tracks_to_change(cx: &mut TestAppContext) {
    let (_, _, mut console) = console_of(cx, "tone.m4a");
    assert!(drawn(&mut console, "Audio"));
    assert!(!drawn(&mut console, "Video") && !drawn(&mut console, "Subtitles"));
    for none in [
        "fit",
        "aspect-ratio",
        "crop",
        "audio-track-1",
        "add-audio-file",
        "add-subtitle-file",
    ] {
        assert!(!shows(&mut console, none), "{none}");
    }
    assert!(
        shows(&mut console, "audio-delay"),
        "its sound's delay changes"
    );
}

#[gpui::test]
fn a_video_with_no_sound_or_subtitles_can_take_them_from_files(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_of(cx, "clip-ip.mkv");
    for heading in ["Audio", "Subtitles"] {
        assert!(drawn(&mut console, heading), "{heading}");
    }
    assert!(drawn(&mut console, "None") && drawn(&mut console, "Off"));
    assert!(
        !shows(&mut console, "audio-delay") && !shows(&mut console, "subtitles-delay"),
        "nothing to delay"
    );
    assert!(
        !shows(&mut console, "audio-track-1") && !shows(&mut console, "subtitles-track-off"),
        "no tracks to pick"
    );
    assert!(!drawn(&mut console, "Audio tracks") && !drawn(&mut console, "Subtitles tracks"));

    let name = block.read_with(&console, |block, _| block.id().to_string());
    console.update(|_, cx| api::hooks::intercept(cx));
    scroll_to(&mut console, "add-audio-file");
    click(&mut console, "add-audio-file");
    scroll_to(&mut console, "add-subtitle-file");
    click(&mut console, "add-subtitle-file");
    console.run_until_parked();
    assert_eq!(
        console.update(|_, cx| api::hooks::recorded(cx)),
        [
            Invocation::new("block.audio.add_file")
                .with_args(Value::Null)
                .on_block(&name),
            Invocation::new("block.subtitles.add_file")
                .with_args(Value::Null)
                .on_block(&name),
        ]
    );
}

#[gpui::test]
fn lists_tracks_only_where_theres_a_choice(cx: &mut TestAppContext) {
    let (_, _, mut console) = console_of(cx, "clip-subs.mkv");
    for one in ["video-track-1", "audio-track-1"] {
        assert!(
            !shows(&mut console, one),
            "{one}: the one track, nothing to pick"
        );
    }
    assert!(!drawn(&mut console, "Audio tracks"));
    for listed in ["subtitles-track-off", "subtitles-track-1", "add-audio-file"] {
        assert!(shows(&mut console, listed), "{listed}");
    }
    assert!(drawn(&mut console, "Subtitles tracks"));
}

#[gpui::test]
fn resets_subtitles_sped_up_or_slowed_down_with_no_delay(cx: &mut TestAppContext) {
    use media::fitting::{Fit, Speed, speeds};

    let (_, block, mut console) = console_of(cx, "clip-languages.mkv");
    scroll_to(&mut console, "subtitles-track-1");
    click(&mut console, "subtitles-track-1");
    testing::wait_until(&mut console, |cx| {
        block.read_with(cx, |block, _| block.picked(TrackKind::Subtitle)) == Some(1)
    });
    let speed = speeds()
        .into_iter()
        .find(|speed| matches!(speed, Speed::Rates { from: "25", .. }))
        .unwrap();
    block.update(&mut console, |block, cx| {
        block.sync_to(Fit { speed, offset: 0.0 }, cx);
    });
    refreshed(&mut console);
    let speed_of = |console: &mut VisualTestContext| {
        block.read_with(console, |block, _| block.player().subtitle_speed())
    };
    assert_eq!(speed_of(&mut console), speed);
    scroll_to(&mut console, "subtitles-reset-delay");
    click(&mut console, "subtitles-reset-delay");
    console.run_until_parked();
    assert_eq!(speed_of(&mut console), Speed::AsTimed, "reset");
}

/// The icon drawn in the button tagged `id`.
fn icon_in(cx: &mut VisualTestContext, id: &'static str) -> SharedString {
    let button = testing::find(cx, id);
    ui::testing::icons(cx)
        .into_iter()
        .find(|(_, at, _)| button.contains(&at.center()))
        .expect("its icon")
        .0
}

/// Above its groups, the block's transport, as its controls have it: play
/// or pause, by what the block does, the skips, and the file after. At the
/// first file of its folder, the file before is disabled, and a click on
/// it sends nothing.
#[gpui::test]
fn its_transport_runs_the_blocks_commands_as_its_controls_do(cx: &mut TestAppContext) {
    let (first, _) = testing::episodes();
    let (_, block, mut console) = console_at(cx, first);
    assert!(block.read_with(&console, |block, _| block.is_playing()));
    assert_eq!(icon_in(&mut console, "play"), "icons/pause.svg");
    click(&mut console, "play");
    testing::wait_until(&mut console, |cx| {
        !block.read_with(cx, |block, _| block.is_playing())
    });
    refreshed(&mut console);
    assert_eq!(icon_in(&mut console, "play"), "icons/play.svg", "paused");

    let name = block.read_with(&console, |block, _| block.id().to_string());
    console.update(|_, cx| api::hooks::intercept(cx));
    for id in ["previous", "skip-back", "play", "skip-forward", "next"] {
        click(&mut console, id);
    }
    console.run_until_parked();
    let sent: Vec<_> = console
        .update(|_, cx| api::hooks::recorded(cx))
        .into_iter()
        .map(|sent| (sent.command, sent.target.block))
        .collect();
    let on_it = |command: &str| (command.to_owned(), Some(name.clone()));
    assert_eq!(
        sent,
        [
            on_it("block.playback.seek_backward"),
            on_it("block.playback.play_pause"),
            on_it("block.playback.seek_forward"),
            on_it("block.playback.next_file"),
        ]
    );
}

/// A stream's first group is "Stream", and its first line its URL; a
/// file's is "File".
#[gpui::test]
fn a_streams_first_group_is_called_stream(cx: &mut TestAppContext) {
    let (_, block, mut console) = console_of(cx, "clip.mp4");
    assert!(drawn(&mut console, "File"));
    assert!(!drawn(&mut console, "Stream"));
    // A server that never answers: the stream stays opening.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/clip.mp4", silent.local_addr().unwrap());
    let stream = Source::parse_url(&url).unwrap();
    block.update(&mut console, |block, cx| block.switch_to(stream, false, cx));
    refreshed(&mut console);
    assert!(drawn(&mut console, "Stream"));
    assert!(drawn(&mut console, "URL"));
    assert!(!drawn(&mut console, "File"));
    assert!(open_in_last_frame(&mut console, "Stream"));
}

/// How tall the text `label` is drawn, where it is.
fn drawn_height(cx: &mut VisualTestContext, label: &str) -> Option<gpui::Pixels> {
    testing::painted(cx)
        .into_iter()
        .find(|(drawn, _)| drawn == label)
        .map(|(_, at)| at.size.height)
}

/// At its smallest, each row fits: its label on one line, as tall as a
/// label of one word, and what changes it inside its group, as its
/// transport is inside the window. On macOS, whose font is the same
/// everywhere, a little narrower the aspect ratio's doesn't: it's no wider
/// than it needs.
#[test]
fn at_its_smallest_each_row_fits() {
    let cx = &mut TestAppContext::with_native_text();
    let (_, _, mut console) = console_of(cx, "clip-languages.mkv");
    console.simulate_resize(WINDOW_MIN_SIZE);
    console.run_until_parked();
    let transport = testing::find(&mut console, "transport");
    assert!(transport.right() <= WINDOW_MIN_SIZE.width, "{transport:?}");
    scroll_to(&mut console, "fit");
    let line = drawn_height(&mut console, "Fit").expect("Fit");
    for (group, label, control) in [
        ("Video", "Fit", "fit"),
        ("Video", "Aspect ratio", "aspect-ratio"),
        ("Video", "Crop", "crop"),
        ("Audio", DELAY, "audio-reset-delay"),
        ("Audio", "Dialogue boost", "dialogue-boost"),
        ("Subtitles", "Subtitles tracks", "subtitles-track-1"),
    ] {
        scroll_to(&mut console, control);
        assert_eq!(drawn_height(&mut console, label), Some(line), "{label}");
        let rows = testing::find(&mut console, format!("fold-{group}-rows").leak());
        let bounds = testing::find(&mut console, control);
        assert!(
            bounds.right() <= rows.right(),
            "{control}: {bounds:?} in {rows:?}"
        );
    }

    if !cfg!(target_os = "macos") {
        return;
    }
    let narrower = WINDOW_MIN_SIZE.width - gpui::px(20.);
    console.simulate_resize(gpui::size(narrower, WINDOW_MIN_SIZE.height));
    console.run_until_parked();
    scroll_to(&mut console, "aspect-ratio");
    let rows = testing::find(&mut console, "fold-Video-rows");
    let aspect = testing::find(&mut console, "aspect-ratio");
    let label = drawn_height(&mut console, "Aspect ratio");
    assert!(
        aspect.right() > rows.right() || label != Some(line),
        "{narrower:?}: {aspect:?} in {rows:?}, its label {label:?} tall"
    );
}

/// Its transport is in the middle of its title bar, which shows no title:
/// the title names the window in the Window menu. As the console scrolls
/// under it, the transport stays where it is.
#[gpui::test]
fn its_transport_stays_in_its_title_bar_as_the_console_scrolls(cx: &mut TestAppContext) {
    let (_, _, mut console) = console_of(cx, "clip-languages.mkv");
    console.simulate_resize(WINDOW_MIN_SIZE);
    console.run_until_parked();
    let transport = testing::find(&mut console, "transport");
    let width = console.update(|window, _| window.viewport_size().width);
    assert!(
        (transport.center().x - width / 2.).abs() <= px(0.5),
        "in the middle: {transport:?} in {width:?}"
    );
    let heading = testing::find(&mut console, "fold-File");
    assert!(transport.bottom() <= heading.top(), "above the groups");
    let title = title(&console);
    assert_eq!(title, "Console — clip-languages.mkv");
    let shown = testing::painted(&mut console);
    assert!(
        !shown.iter().any(|(text, _)| *text == title),
        "no title shown"
    );

    scroll_to(&mut console, "subtitles-track-1");
    let scrolled = testing::find(&mut console, "fold-File");
    assert!(scrolled.top() < heading.top(), "the console scrolled");
    assert_eq!(testing::find(&mut console, "transport"), transport);
}

/// Where the app draws the window's decorations, its title bar moves the
/// window on each side of the transport, but a click on a button in it
/// runs the button and doesn't move it. The transport is in the middle of
/// the window, clear of the window's own buttons. Where the system draws
/// the decorations, the system's title bar moves the window.
#[gpui::test]
fn where_the_app_draws_the_decorations_its_title_bar_moves_the_window(cx: &mut TestAppContext) {
    let (_, _, mut console) = console_of(cx, "clip.mp4");
    click(&mut console, "drag-start");
    assert_eq!(console.moves(), 0, "the system's title bar moves it");

    console.simulate_decorations(Decorations::Client {
        tiling: Tiling::default(),
    });
    console.run_until_parked();
    click(&mut console, "drag-start");
    click(&mut console, "drag-end");
    assert_eq!(console.moves(), 2);
    console.update(|_, cx| api::hooks::intercept(cx));
    click(&mut console, "play");
    console.run_until_parked();
    assert_eq!(console.moves(), 2, "its buttons don't move it");
    let sent: Vec<_> = console
        .update(|_, cx| api::hooks::recorded(cx))
        .into_iter()
        .map(|sent| sent.command)
        .collect();
    assert_eq!(sent, ["block.playback.play_pause"]);

    let transport = testing::find(&mut console, "transport");
    let frame = testing::find(&mut console, "framed-window");
    assert!(
        (transport.center().x - frame.center().x).abs() <= px(0.5),
        "in the middle: {transport:?} in {frame:?}"
    );
    let minimize = testing::find(&mut console, "minimize-window");
    assert!(
        transport.right() <= minimize.left(),
        "{transport:?} before {minimize:?}"
    );
}

/// Its first group starts where its title bar ends, so the transport has
/// as much room under it as over it.
#[gpui::test]
fn its_first_group_starts_where_its_title_bar_ends(cx: &mut TestAppContext) {
    let (_, _, mut console) = console_of(cx, "clip-languages.mkv");
    let bar = testing::find(&mut console, "drag-start");
    let transport = testing::find(&mut console, "transport");
    let heading = testing::find(&mut console, "fold-File");
    assert_eq!(heading.top(), bar.bottom(), "{heading:?} under {bar:?}");
    assert_eq!(
        heading.top() - transport.bottom(),
        transport.top() - bar.top()
    );
}
