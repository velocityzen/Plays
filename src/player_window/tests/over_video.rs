//! The panels over the video, each shown or hidden in a block, in each
//! block in a window, or in every window as Settings → Appearance has them:
//! hidden bars aren't drawn, and hidden notes and the switcher leave
//! unsaid what a shortcut changed, but not what's wrong. A window showing
//! video only shows none of them.

use std::fs;
use std::time::{Duration, Instant};

use gpui::{
    Bounds, Decorations, Entity, Pixels, TestAppContext, Tiling, VisualTestContext, px, size,
};
use serde_json::{Value, json};

use super::open;
use crate::api::{self, Error, Invocation, Target};
use crate::block::Block;
use crate::files::{self, Folder};
use crate::media::tracks::TrackKind;
use crate::player_window::PlayerWindow;
use crate::player_window::{PlayerWindowHandle, TOOLBAR_SPACE};
use crate::settings::{OverVideo, Save, Settings};
use crate::testing::view_of;
use crate::testing::{self, OPEN_WAIT, click, hover, shows};
use crate::ui::theme::layout::{WINDOW_MIN_SIZE, WINDOW_SIZE};
use crate::ui::theme::motion::MOUSE_IDLE;

/// Run `command` as a deferred command does, outside any window's update.
fn run(cx: &mut VisualTestContext, command: &str) -> Result<Value, Error> {
    let done = TestAppContext::update(cx, |cx| api::run(Invocation::new(command), cx));
    cx.run_until_parked();
    done
}

/// One of the panels over the video, picked from what shows.
type Panel = fn(&mut OverVideo) -> &mut bool;

/// What shows over the video now.
fn shown(cx: &mut VisualTestContext) -> OverVideo {
    cx.update(|_, cx| cx.global::<Settings>().over_video)
}

/// `window`'s first block.
fn block(window: PlayerWindowHandle, cx: &VisualTestContext) -> Entity<Block> {
    window
        .read_with(cx, |player_window, _| player_window.players()[0].clone())
        .unwrap()
}

/// What `block` shows over its video.
fn in_block(block: &Entity<Block>, cx: &VisualTestContext) -> OverVideo {
    block.read_with(cx, |view, _| view.over_video())
}

/// What `window` shows over its blocks' videos, as those opened in it start
/// out.
fn in_window(window: PlayerWindowHandle, cx: &VisualTestContext) -> OverVideo {
    window
        .read_with(cx, |player_window, _| player_window.over_video())
        .unwrap()
}

/// Run `command` on `block`, by its name.
fn on_block(block: &Entity<Block>, command: &str, cx: &mut VisualTestContext) {
    let name = block.read_with(cx, |view, _| view.id().to_string());
    let done = TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).on_block(name), cx)
    });
    done.unwrap();
    cx.run_until_parked();
}

/// Run `command` on `window`, by its name.
fn on_window(window: PlayerWindowHandle, command: &str, cx: &mut VisualTestContext) {
    let name = window
        .read_with(cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    let done = TestAppContext::update(cx, |cx| {
        api::run(Invocation::new(command).in_window(name), cx)
    });
    done.unwrap();
    cx.run_until_parked();
}

/// Open another player window, with `files` in it.
fn open_player(cx: &mut VisualTestContext, files: &[&str]) -> PlayerWindowHandle {
    let window = TestAppContext::update(cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .expect("opening a window");
    cx.run_until_parked();
    let mut other = VisualTestContext::from_window(window.into(), cx);
    open(window, &mut other, files, false);
    window
}

#[gpui::test]
fn settings_show_or_hide_each_panel_in_every_window_and_block(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let block = block(window, &cx);
    let other = open_player(&mut cx, &["clip.mp4"]);
    let elsewhere = other
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    let all = OverVideo::default();
    assert!(all.controls && all.top_bar && all.track_switcher && all.notes);
    assert_eq!(shown(&mut cx), all, "each shows at first");
    let panels: [(&str, Panel); 4] = [
        ("app.controls.toggle", |s| &mut s.controls),
        ("app.top_bar.toggle", |s| &mut s.top_bar),
        ("app.track_switcher.toggle", |s| &mut s.track_switcher),
        ("app.notes.toggle", |s| &mut s.notes),
    ];
    let state = |command: &str, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| api::state(command, &Target::default(), cx))
    };
    // Kept as it changes, in a settings file of the test's own.
    let folder = Folder::for_test("over-video");
    cx.update(|_, cx| cx.set_global(folder.clone()));
    let saved = || -> Value {
        let file = fs::read_to_string(folder.file("settings.json").unwrap()).unwrap();
        serde_json::from_str::<Value>(&file).unwrap()["over_video"].clone()
    };
    for (command, panel) in panels {
        assert_eq!(state(command, &mut cx), Ok(json!(true)), "{command}");
        run(&mut cx, command).unwrap();
        let mut hidden = all;
        *panel(&mut hidden) = false;
        assert_eq!(shown(&mut cx), hidden, "{command} hides its own");
        assert_eq!(saved(), json!(hidden), "{command}: kept so");
        assert_eq!(state(command, &mut cx), Ok(json!(false)), "{command}");
        for (seen, what) in [
            (in_window(window, &cx), "this window"),
            (in_window(other, &cx), "the other"),
            (in_block(&block, &cx), "this block"),
            (in_block(&elsewhere, &cx), "the other's"),
        ] {
            assert_eq!(seen, hidden, "{command}: {what} too");
        }
        run(&mut cx, command).unwrap();
        assert_eq!(shown(&mut cx), all, "{command} shows it again");
        assert_eq!(in_block(&elsewhere, &cx), all, "{command}: everywhere");
    }
}

#[gpui::test]
fn a_block_shows_or_hides_its_own_panels(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], false);
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.players())
        .unwrap();
    let (block, beside) = (&blocks[0], &blocks[1]);
    let all = OverVideo::default();

    on_block(block, "block.controls.toggle", &mut cx);
    on_block(block, "block.notes.toggle", &mut cx);
    let own = OverVideo {
        controls: false,
        notes: false,
        ..all
    };
    assert_eq!(in_block(block, &cx), own);
    assert_eq!(in_block(beside, &cx), all, "the one beside keeps its own");
    assert_eq!(in_window(window, &cx), all, "and its window");
    assert_eq!(shown(&mut cx), all, "and Settings");
    let state = |block: &Entity<Block>, cx: &mut VisualTestContext| {
        let name = block.read_with(cx, |view, _| view.id().to_string());
        TestAppContext::update(cx, |cx| {
            let target = Target {
                block: Some(name),
                ..Target::default()
            };
            api::state("block.controls.toggle", &target, cx)
        })
    };
    assert_eq!(state(block, &mut cx), Ok(json!(false)));
    assert_eq!(state(beside, &mut cx), Ok(json!(true)));

    on_block(block, "block.ui.toggle", &mut cx);
    assert_eq!(
        in_block(block, &cx),
        OverVideo::NONE,
        "any shown: all hidden"
    );
    on_block(block, "block.ui.toggle", &mut cx);
    assert_eq!(in_block(block, &cx), all, "none shown: all shown");
    assert_eq!(in_block(beside, &cx), all);
}

#[gpui::test]
fn each_command_shows_or_hides_its_own_panel_in_a_block_and_a_window(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let block = block(window, &cx);
    let all = OverVideo::default();
    let panels: [(&str, Panel); 4] = [
        ("controls", |s| &mut s.controls),
        ("top_bar", |s| &mut s.top_bar),
        ("track_switcher", |s| &mut s.track_switcher),
        ("notes", |s| &mut s.notes),
    ];
    for (name, panel) in panels {
        let mut hidden = all;
        *panel(&mut hidden) = false;
        let command = format!("block.{name}.toggle");
        on_block(&block, &command, &mut cx);
        assert_eq!(in_block(&block, &cx), hidden, "{command}");
        assert_eq!(in_window(window, &cx), all, "{command}");
        on_block(&block, &command, &mut cx);
        assert_eq!(in_block(&block, &cx), all, "{command} again");
        for (switch, shown) in [("off", hidden), ("off", hidden), ("on", all), ("on", all)] {
            let command = format!("block.{name}.{switch}");
            on_block(&block, &command, &mut cx);
            assert_eq!(in_block(&block, &cx), shown, "{command}");
        }

        let command = format!("window.{name}.toggle");
        on_window(window, &command, &mut cx);
        assert_eq!(in_window(window, &cx), hidden, "{command}");
        assert_eq!(in_block(&block, &cx), hidden, "{command}");
        on_window(window, &command, &mut cx);
        assert_eq!(in_block(&block, &cx), all, "{command} again");
        for (switch, shown) in [("off", hidden), ("off", hidden), ("on", all), ("on", all)] {
            let command = format!("window.{name}.{switch}");
            on_window(window, &command, &mut cx);
            assert_eq!(in_window(window, &cx), shown, "{command}");
            assert_eq!(in_block(&block, &cx), shown, "{command}");
        }
    }
}

#[gpui::test]
fn a_window_shows_or_hides_its_blocks_panels_and_those_opened_in_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], false);
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.players())
        .unwrap();
    let other = open_player(&mut cx, &["clip.mp4"]);
    let elsewhere = other
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    let all = OverVideo::default();
    // One block shows the top bar but not the notes, on its own.
    on_block(&blocks[1], "block.top_bar.toggle", &mut cx);
    on_block(&blocks[1], "block.notes.toggle", &mut cx);

    on_window(window, "window.top_bar.toggle", &mut cx);
    let hidden = OverVideo {
        top_bar: false,
        ..all
    };
    assert_eq!(in_window(window, &cx), hidden);
    assert_eq!(in_block(&blocks[0], &cx), hidden, "each block in it");
    assert_eq!(
        in_block(&blocks[1], &cx),
        OverVideo {
            notes: false,
            ..hidden
        },
        "keeping what else it has its own"
    );
    assert_eq!(in_window(other, &cx), all, "not the other window");
    assert_eq!(in_block(&elsewhere, &cx), all, "nor its blocks");
    assert_eq!(shown(&mut cx), all, "nor Settings");

    // One opened in it starts out as it is.
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip-chapters.mkv")], cx);
        })
        .unwrap();
    let three = testing::wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.players().len() == 3)
            .unwrap()
    });
    assert!(three, "it opens");
    let opened = window
        .read_with(&cx, |player_window, _| player_window.players()[2].clone())
        .unwrap();
    assert_eq!(in_block(&opened, &cx), hidden);

    on_window(window, "window.ui.toggle", &mut cx);
    assert_eq!(
        in_window(window, &cx),
        OverVideo::NONE,
        "any shown: all hidden"
    );
    for block in [&blocks[0], &blocks[1], &opened] {
        assert_eq!(in_block(block, &cx), OverVideo::NONE);
    }
    on_window(window, "window.ui.toggle", &mut cx);
    assert_eq!(in_block(&blocks[1], &cx), all, "none shown: all shown");
    assert_eq!(in_window(other, &cx), all);
}

#[gpui::test]
fn every_window_and_block_follows_what_settings_change_and_keeps_the_rest(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], false);
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.players())
        .unwrap();
    let all = OverVideo::default();
    // The window hides the controls, but one block shows them again; the
    // other hides its notes.
    on_window(window, "window.controls.toggle", &mut cx);
    on_block(&blocks[0], "block.controls.toggle", &mut cx);
    on_block(&blocks[1], "block.notes.toggle", &mut cx);

    run(&mut cx, "app.controls.toggle").unwrap();
    let no_controls = OverVideo {
        controls: false,
        ..all
    };
    assert_eq!(in_window(window, &cx), no_controls);
    assert_eq!(in_block(&blocks[0], &cx), no_controls, "hidden everywhere");
    assert_eq!(
        in_block(&blocks[1], &cx),
        OverVideo {
            notes: false,
            ..no_controls
        },
        "the notes as they were"
    );

    run(&mut cx, "app.ui.toggle").unwrap();
    assert_eq!(shown(&mut cx), OverVideo::NONE, "any shown: all hidden");
    assert_eq!(in_window(window, &cx), OverVideo::NONE);
    assert_eq!(in_block(&blocks[1], &cx), OverVideo::NONE);
    run(&mut cx, "app.ui.toggle").unwrap();
    assert_eq!(shown(&mut cx), all, "none shown: all shown");
    assert_eq!(in_block(&blocks[1], &cx), all);

    // A window opened later starts out as Settings have it.
    run(&mut cx, "app.track_switcher.toggle").unwrap();
    let other = open_player(&mut cx, &["clip.mp4"]);
    let switcher_hidden = OverVideo {
        track_switcher: false,
        ..all
    };
    assert_eq!(in_window(other, &cx), switcher_hidden);
    let opened = other
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    assert_eq!(in_block(&opened, &cx), switcher_hidden);

    // What a window has of its own stays as Settings change another.
    on_window(other, "window.notes.toggle", &mut cx);
    run(&mut cx, "app.top_bar.toggle").unwrap();
    let kept = OverVideo {
        top_bar: false,
        notes: false,
        ..switcher_hidden
    };
    assert_eq!(in_window(other, &cx), kept);
    assert_eq!(in_block(&opened, &cx), kept);
}

#[gpui::test]
fn hidden_bars_are_not_drawn_and_the_mouse_is_not_over_them(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip-subs.mkv"], false);
    let block = block(window, &cx);
    let view = view_of(window, &block, &cx);
    let over_bars = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.over_bars());
    let clearance =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.subtitle_clearance(cx));
    assert!(
        clearance(&mut cx) > px(0.),
        "subtitles keep clear of the controls"
    );
    hover(&mut cx, "block-0");
    for bar in ["block-title", "maximize", "seek", "volume"] {
        assert!(shows(&mut cx, bar), "{bar} shows at first");
    }

    hover(&mut cx, "seek");
    assert!(over_bars(&mut cx));
    run(&mut cx, "block.controls.toggle").unwrap();
    assert!(!shows(&mut cx, "seek") && !shows(&mut cx, "volume"));
    assert!(!over_bars(&mut cx), "nor over what isn't there");
    assert_eq!(clearance(&mut cx), px(0.), "nor of what isn't there");
    assert!(shows(&mut cx, "block-title") && shows(&mut cx, "maximize"));

    hover(&mut cx, "maximize");
    assert!(over_bars(&mut cx));
    run(&mut cx, "block.top_bar.toggle").unwrap();
    assert!(!shows(&mut cx, "block-title") && !shows(&mut cx, "maximize"));
    assert!(!over_bars(&mut cx));

    run(&mut cx, "block.controls.toggle").unwrap();
    hover(&mut cx, "block-0");
    assert!(shows(&mut cx, "seek") && !shows(&mut cx, "maximize"));
    // The tracks menu goes with the controls, and is closed when they're
    // back.
    click(&mut cx, "tracks");
    assert!(shows(&mut cx, "track-0"), "the menu opens");
    run(&mut cx, "block.controls.toggle").unwrap();
    assert!(!shows(&mut cx, "track-0"));
    run(&mut cx, "block.controls.toggle").unwrap();
    hover(&mut cx, "block-0");
    assert!(shows(&mut cx, "tracks") && !shows(&mut cx, "track-0"));
    run(&mut cx, "block.top_bar.toggle").unwrap();
    assert!(shows(&mut cx, "maximize"), "both again");
}

/// What a shortcut changes on a file with sound, video and subtitles,
/// each saying so in a note of its own: the subtitles shown, then hidden.
const CHANGES: [&str; 10] = [
    "block.audio.volume_up",
    "block.audio.mute.toggle",
    "block.playback.loop.toggle",
    "block.subtitles.toggle",
    "block.subtitles.toggle",
    "block.audio.later",
    "block.subtitles.later",
    "block.subtitles.bigger",
    "block.video.rotate_right",
    "block.video.reset_picture",
];

#[gpui::test]
fn hidden_notes_and_switcher_leave_changes_unsaid_but_not_whats_wrong(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(
        window,
        &mut cx,
        &["clip-subs.mkv", "clip-chapters.mkv"],
        false,
    );
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.players())
        .unwrap();
    let noted = |block: &Entity<Block>, cx: &mut VisualTestContext| {
        block.read_with(cx, |view, _| view.noted())
    };
    let reels = |block: &Entity<Block>, cx: &mut VisualTestContext| {
        block.read_with(cx, |view, _| view.reels())
    };
    let subtitles = |view: &Block| {
        view.player()
            .info()
            .and_then(|info| info.selected(TrackKind::Subtitle))
    };
    let on = |block: &Entity<Block>, command: &str, cx: &mut VisualTestContext| {
        let name = block.read_with(cx, |view, _| view.id().to_string());
        TestAppContext::update(cx, |cx| {
            api::run(Invocation::new(command).on_block(name), cx)
        })
        .unwrap();
        cx.run_until_parked();
    };
    let (block, chapters) = (&blocks[0], &blocks[1]);
    run(&mut cx, "app.notes.toggle").unwrap();
    run(&mut cx, "app.track_switcher.toggle").unwrap();

    on(block, "block.audio.mute.toggle", &mut cx);
    assert!(
        block.read_with(&cx, |view, _| view.player().is_muted()),
        "it changed"
    );
    on(block, "block.audio.mute.toggle", &mut cx);
    for command in CHANGES {
        on(block, command, &mut cx);
        assert_eq!(noted(block, &mut cx), None, "{command}: unsaid");
    }
    on(chapters, "block.playback.next_chapter", &mut cx);
    assert_eq!(noted(chapters, &mut cx), None, "the chapter: unsaid");
    let before = block.read_with(&cx, |view, _| subtitles(view));
    on(block, "block.subtitles.next_track", &mut cx);
    let switched = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| subtitles(view)) != before
    });
    assert!(switched, "the track changed");
    assert!(
        !reels(block, &mut cx) && noted(block, &mut cx).is_none(),
        "unshown"
    );
    for command in REELS {
        on(block, command, &mut cx);
        assert!(
            !reels(block, &mut cx) && noted(block, &mut cx).is_none(),
            "{command}: unshown"
        );
    }
    on(block, "block.playback.next_chapter", &mut cx);
    assert_eq!(
        noted(block, &mut cx).as_deref(),
        Some("No chapters"),
        "why nothing happened"
    );

    run(&mut cx, "app.notes.toggle").unwrap();
    for command in CHANGES {
        let before = noted(block, &mut cx);
        on(block, command, &mut cx);
        let note = noted(block, &mut cx);
        assert!(note.is_some() && note != before, "{command}: {note:?}");
    }
    on(chapters, "block.playback.next_chapter", &mut cx);
    assert!(noted(chapters, &mut cx).is_some(), "the chapter");
    run(&mut cx, "app.track_switcher.toggle").unwrap();
    for command in ["block.subtitles.next_track"].into_iter().chain(REELS) {
        on(block, "block.playback.next_chapter", &mut cx);
        on(block, command, &mut cx);
        assert!(reels(block, &mut cx), "{command}");
    }
}

/// What rolls the switcher's reel, other than the tracks.
const REELS: [&str; 4] = [
    "block.playback.faster",
    "block.playback.slower",
    "block.video.next_aspect_ratio",
    "block.video.previous_crop",
];

#[gpui::test]
fn a_screenshot_saved_is_unsaid_with_notes_hidden_but_one_failed_is_not(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let block = block(window, &cx);
    let folder = files::test_folder("over-video-shots");
    fs::create_dir_all(&folder).unwrap();
    let not_a_folder = folder.join("not-a-folder");
    fs::write(&not_a_folder, b"").unwrap();
    let shoot = |into: &std::path::Path, notes: bool, cx: &mut VisualTestContext| {
        let into = into.to_owned();
        cx.update(|_, cx| {
            Settings::update(cx, Save::Later, |s| {
                s.screenshots.folder = Some(into);
                s.over_video.notes = notes;
            });
        });
        let name = block.read_with(cx, |view, _| view.id().to_string());
        TestAppContext::update(cx, |cx| {
            api::run(
                Invocation::new("block.video.take_screenshot").on_block(name),
                cx,
            )
        })
        .unwrap();
    };
    let noted = |cx: &mut VisualTestContext| block.read_with(cx, |view, _| view.noted());
    // Besides the file that isn't a folder.
    let saved = || fs::read_dir(&folder).unwrap().count() - 1;
    // A frame to take, once one is drawn.
    let start = Instant::now();
    while block.read_with(&cx, |view, _| view.player().frame().is_none()) {
        assert!(start.elapsed() < OPEN_WAIT, "no picture to take");
        shows(&mut cx, "block-0");
        std::thread::sleep(Duration::from_millis(5));
    }

    shoot(&folder, false, &mut cx);
    assert!(testing::wait_until(&mut cx, |_| saved() == 1), "saved");
    assert_eq!(noted(&mut cx), None, "saved, unsaid");

    shoot(&not_a_folder, false, &mut cx);
    let failed = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.noted()).is_some()
    });
    assert!(failed, "it says it failed");
    let note = noted(&mut cx).unwrap();
    assert!(note.starts_with("Screenshot failed"), "{note}");

    shoot(&folder, true, &mut cx);
    let said = testing::wait_until(&mut cx, |cx| {
        block
            .read_with(cx, |view, _| view.noted())
            .is_some_and(|note| note.contains("saved"))
    });
    assert!(said, "saved, said so: {:?}", noted(&mut cx));
    let _ = fs::remove_dir_all(&folder);
}

/// The mouse resting over a playing picture, as gpui's clock tells, hides
/// the pointer and fades the controls; moved, they're back.
#[gpui::test]
fn a_mouse_resting_over_the_picture_fades_the_controls(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let middle = gpui::point(WINDOW_SIZE.width / 2., WINDOW_SIZE.height / 2.);
    cx.simulate_mouse_move(middle, None, gpui::Modifiers::none());
    cx.run_until_parked();
    let resting = |cx: &VisualTestContext| {
        window
            .view()
            .read_with(cx, |view, cx| {
                view.grid.slots[0].view.read(cx).layout().mouse_idle
            })
            .unwrap()
    };
    assert!(!resting(&cx));
    cx.executor().advance_clock(MOUSE_IDLE / 2);
    cx.run_until_parked();
    assert!(!resting(&cx), "not for long enough");
    cx.executor().advance_clock(MOUSE_IDLE);
    cx.run_until_parked();
    assert!(resting(&cx));
    cx.simulate_mouse_move(
        middle + gpui::point(px(5.), px(5.)),
        None,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(!resting(&cx), "moved");

    // Moved again halfway, it rests a whole while from then.
    cx.executor().advance_clock(MOUSE_IDLE / 2);
    cx.simulate_mouse_move(middle, None, gpui::Modifiers::none());
    cx.executor().advance_clock(MOUSE_IDLE * 3 / 4);
    cx.run_until_parked();
    assert!(!resting(&cx), "from the last move");
    cx.executor().advance_clock(MOUSE_IDLE / 2);
    cx.run_until_parked();
    assert!(resting(&cx));
}

#[gpui::test]
fn set_ui_shows_just_the_panels_named_and_inspect_says_which(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.players())
        .unwrap();
    let name = window
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    let set = |cx: &mut VisualTestContext, invocation: Invocation| {
        let done = TestAppContext::update(cx, |cx| api::run(invocation, cx));
        cx.run_until_parked();
        done.unwrap()
    };
    let notes = OverVideo {
        notes: true,
        ..OverVideo::NONE
    };

    // The first block's controls hidden of its own: the window's set shows
    // the same in each, whatever each showed.
    on_block(&blocks[0], "block.controls.toggle", &mut cx);
    let window_set = |visible: Value| {
        Invocation::new("window.set_ui")
            .with_args(json!({ "visible": visible }))
            .in_window(name.clone())
    };
    set(&mut cx, window_set(json!(["notes"])));
    assert_eq!(in_window(window, &cx), notes);
    for block in &blocks {
        assert_eq!(in_block(block, &cx), notes);
    }
    set(&mut cx, window_set(json!(OverVideo::default().visible())));
    for block in &blocks {
        assert_eq!(
            in_block(block, &cx),
            OverVideo::default(),
            "each, the first too"
        );
    }
    // None, and again none: as asked, not flipped.
    for _ in 0..2 {
        set(&mut cx, window_set(json!([])));
        assert_eq!(in_window(window, &cx), OverVideo::NONE);
        assert_eq!(in_block(&blocks[1], &cx), OverVideo::NONE);
    }

    // A block's, the other's left as it is.
    let block_name = blocks[0].read_with(&cx, |view, _| view.id().to_string());
    let block_set = Invocation::new("block.set_ui")
        .with_args(json!({"visible": ["top_bar", "controls"]}))
        .on_block(block_name.clone());
    set(&mut cx, block_set);
    let bars = OverVideo {
        controls: true,
        top_bar: true,
        ..OverVideo::NONE
    };
    assert_eq!(in_block(&blocks[0], &cx), bars);
    assert_eq!(in_block(&blocks[1], &cx), OverVideo::NONE);

    // As inspect says, and the commands' state.
    let inspected = set(
        &mut cx,
        Invocation::new("block.inspect").on_block(block_name.clone()),
    );
    assert_eq!(inspected["visible"], json!(["controls", "top_bar"]));
    let inspected = set(
        &mut cx,
        Invocation::new("window.inspect").in_window(name.clone()),
    );
    assert_eq!(inspected["visible"], json!([]));
    let state = |command: &str, target: Target, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| api::state(command, &target, cx)).unwrap()
    };
    let target = Target {
        window: None,
        block: Some(block_name),
    };
    assert_eq!(
        state("block.set_ui", target, &mut cx),
        json!(["controls", "top_bar"])
    );
    let target = Target {
        window: Some(name),
        block: None,
    };
    assert_eq!(state("window.set_ui", target, &mut cx), json!([]));
}

#[gpui::test]
fn video_only_shows_no_panel_nor_note_till_its_off_and_keeps_what_was_set(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip-subs.mkv"], false);
    let block = block(window, &cx);
    let view = view_of(window, &block, &cx);
    let name = window
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    let in_this = |command: &str| Invocation::new(command).in_window(name.clone());
    let run_here = |cx: &mut VisualTestContext, invocation: Invocation| {
        let done = TestAppContext::update(cx, |cx| api::run(invocation, cx));
        cx.run_until_parked();
        done.unwrap()
    };
    let target = Target {
        window: Some(name.clone()),
        block: None,
    };
    let state = |cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| api::state("window.video_only.toggle", &target, cx))
            .unwrap()
    };
    let clearance =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.subtitle_clearance(cx));
    // What's noted is drawn, where it's drawn at all.
    let noted_drawn = |cx: &mut VisualTestContext| {
        let noted = block.read_with(cx, |view, _| view.noted()).expect("noted");
        testing::painted(cx)
            .iter()
            .any(|(text, _)| text.as_ref() == noted)
    };
    let bars = ["block-title", "maximize", "seek", "volume"];
    // The block's top bar hidden of its own, which video only keeps.
    on_block(&block, "block.top_bar.toggle", &mut cx);
    let set = OverVideo {
        top_bar: false,
        ..OverVideo::default()
    };
    assert_eq!(state(&mut cx), json!(false));

    run_here(&mut cx, in_this("window.video_only.toggle"));
    assert_eq!(state(&mut cx), json!(true));
    let inspected = run_here(&mut cx, in_this("window.inspect"));
    assert_eq!(inspected["video_only"], json!(true));
    hover(&mut cx, "block-0");
    for bar in bars {
        assert!(!shows(&mut cx, bar), "{bar}");
    }
    assert_eq!(clearance(&mut cx), px(0.), "no controls to keep clear of");
    on_block(&block, "block.audio.volume_up", &mut cx);
    assert!(!noted_drawn(&mut cx), "the note is unseen");
    assert_eq!(in_block(&block, &cx), set, "the block's, kept");
    assert_eq!(in_window(window, &cx), OverVideo::default(), "the window's");
    // Shown or hidden meanwhile, as they'll show after.
    on_block(&block, "block.top_bar.toggle", &mut cx);
    assert!(!shows(&mut cx, "block-title"));

    // On, and on again: as asked, not flipped.
    for _ in 0..2 {
        run_here(&mut cx, in_this("window.video_only.on"));
        assert_eq!(state(&mut cx), json!(true));
    }
    for _ in 0..2 {
        run_here(&mut cx, in_this("window.video_only.off"));
        assert_eq!(state(&mut cx), json!(false));
    }
    hover(&mut cx, "block-0");
    for bar in bars {
        assert!(shows(&mut cx, bar), "{bar} again");
    }
    assert!(clearance(&mut cx) > px(0.));
    on_block(&block, "block.audio.volume_up", &mut cx);
    assert!(noted_drawn(&mut cx), "a note again");
    let inspected = run_here(&mut cx, in_this("window.inspect"));
    assert_eq!(inspected["video_only"], json!(false));
}

#[gpui::test]
fn video_only_sheds_the_toolbars_height_where_the_window_is_free_to_and_takes_it_back(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    let video_only = |on: bool, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
    };
    let bounds = |cx: &mut VisualTestContext| cx.update(|window, _| window.bounds());
    let shorter = |bounds: Bounds<Pixels>, by: Pixels| Bounds {
        size: size(bounds.size.width, bounds.size.height - by),
        ..bounds
    };

    // Free, it's shorter by the toolbar's height, its top where it was,
    // and as it was after: from the commands too.
    let was = bounds(&mut cx);
    on_window(window, "window.video_only.on", &mut cx);
    assert_eq!(bounds(&mut cx), shorter(was, TOOLBAR_SPACE));
    on_window(window, "window.video_only.off", &mut cx);
    assert_eq!(bounds(&mut cx), was);

    // Resized meanwhile, the toolbar's height is added back all the same.
    video_only(true, &mut cx);
    let resized = size(px(900.), px(600.));
    cx.simulate_resize(resized);
    video_only(false, &mut cx);
    let grown = size(resized.width, resized.height + TOOLBAR_SPACE);
    assert_eq!(bounds(&mut cx).size, grown);

    // No shorter than its least height, and given back just what it shed.
    for above in [px(0.), px(10.)] {
        let near = size(px(900.), WINDOW_MIN_SIZE.height + above);
        cx.simulate_resize(near);
        video_only(true, &mut cx);
        let shed = TOOLBAR_SPACE.min(above);
        assert_eq!(bounds(&mut cx).size.height, near.height - shed, "{above:?}");
        video_only(false, &mut cx);
        assert_eq!(bounds(&mut cx).size, near, "{above:?}");
    }

    // Maximized, full screen or tiled, its size isn't its own: left be.
    let maximize = |cx: &mut VisualTestContext| cx.update(|window, _| window.zoom_window());
    let full_screen =
        |cx: &mut VisualTestContext| cx.update(|window, _| window.toggle_fullscreen());
    let tiling = |tiling: Tiling| {
        move |cx: &mut VisualTestContext| cx.simulate_decorations(Decorations::Client { tiling })
    };
    let left_half = Tiling {
        top: true,
        bottom: true,
        left: true,
        right: false,
    };
    let (tile, float) = (tiling(left_half), tiling(Tiling::default()));
    float(&mut cx);
    cx.simulate_resize(resized);
    type Turn<'a> = &'a dyn Fn(&mut VisualTestContext);
    let held: [(&str, Turn, Turn); 3] = [
        ("maximized", &maximize, &maximize),
        ("full screen", &full_screen, &full_screen),
        ("tiled", &tile, &float),
    ];
    for (how, hold, free) in held {
        let was = bounds(&mut cx);
        hold(&mut cx);
        video_only(true, &mut cx);
        assert_eq!(bounds(&mut cx), was, "{how}");
        video_only(false, &mut cx);
        assert_eq!(bounds(&mut cx), was, "{how}, after");
        free(&mut cx);
        // Shed free, but held as it's turned off, it's left be.
        video_only(true, &mut cx);
        hold(&mut cx);
        video_only(false, &mut cx);
        assert_eq!(
            bounds(&mut cx),
            shorter(was, TOOLBAR_SPACE),
            "{how} after shedding"
        );
        free(&mut cx);
        cx.simulate_resize(was.size);
    }
}
