use std::sync::Arc;
use std::time::Duration;

use gpui::{Bounds, Entity, Modifiers, OwnedMenuItem, TestAppContext, VisualTestContext};

use super::*;
use crate::api::Invocation;
use crate::audio::AudioEngine;
use crate::block::Block;
use crate::cast::fake::FakeTarget;
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::player_window::all;
use crate::settings::{Save, Settings, SeveralFiles, VideoFit};
use crate::testing;
use media::Player;
use media::testing::held_open;
use media::testing::made::in_own_folder;
use ui::theme::layout::WINDOW_SIZE;

/// Each action item's name and whether it is checked.
fn listed(menu: &Menu) -> Vec<(String, bool)> {
    menu.items
        .iter()
        .filter_map(|item| match item {
            MenuItem::Action { name, checked, .. } => Some((name.to_string(), *checked)),
            _ => None,
        })
        .collect()
}

fn device(id: &str, name: &str) -> DeviceInfo {
    DeviceInfo {
        id: id.into(),
        name: name.into(),
        bluetooth: false,
        built_in_speakers: false,
    }
}

/// The items checked in `menu`.
fn checked(menu: &Menu) -> Vec<String> {
    listed(menu)
        .into_iter()
        .filter(|(_, checked)| *checked)
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn lists_the_chapters_checking_the_one_the_block_is_in() {
    assert!(
        chapter_menu(&[], &Value::Null).is_none(),
        "none for a file without"
    );
    let names = ["Opening".to_owned(), "Middle".to_owned()];
    let menu = chapter_menu(&names, &json!(2)).unwrap();
    assert_eq!(
        listed(&menu),
        [("Opening".into(), false), ("Middle".into(), true)]
    );
}

#[gpui::test]
fn the_plays_menu_installs_the_command_line_tool_after_settings(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    let state = TestAppContext::update(&cx, MenuState::now);
    let names: Vec<String> = listed(&plays_menu(&state))
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let mut expected = vec!["About Plays", "Check for Updates…", "Settings…"];
    // Elsewhere Plays is installed where the system keeps programs.
    if cfg!(target_os = "macos") {
        expected.push("Install Command Line Tool");
    }
    expected.push("Quit Plays");
    assert_eq!(names, expected);
}

#[gpui::test]
fn lists_the_screens_as_last_looked_at(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    // Looked at as the system says they changed, not each time the menus
    // are made: asking is slow on X11.
    TestAppContext::update(&cx, |cx| {
        let mut seen = screens::list(cx);
        seen.push(screen(7, "Projector"));
        screens::hooks::remember(seen, cx);
    });
    let state = TestAppContext::update(&cx, MenuState::now);
    assert_eq!(
        state.screens.last().map(|screen| screen.name.as_str()),
        Some("Projector"),
        "{:?}",
        state.screens
    );
}

/// A screen connected is listed at once, and gone as it goes: the system
/// says so, and the menus hear it, with no wait.
#[gpui::test]
fn lists_a_screen_as_soon_as_it_connects(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| screens::watch(cx));
    let listed = |cx: &mut VisualTestContext| -> Vec<u32> {
        cx.run_until_parked();
        cx.update(|_, cx| {
            let menus = cx.try_global::<MenuState>();
            menus.map_or_else(Vec::new, |menus| {
                menus.screens.iter().map(|screen| screen.id).collect()
            })
        })
    };
    let projector = cx.add_display(gpui::size(gpui::px(1280.), gpui::px(720.)));
    assert!(listed(&mut cx).contains(&u32::from(projector)), "connected");
    cx.remove_display(projector);
    assert!(!listed(&mut cx).contains(&u32::from(projector)), "gone");
}

/// Whether `menu` picks track `number` of `kind`, or none, with the item
/// named `name`.
fn picks(menu: &Menu, name: &str, kind: TrackKind, number: Option<usize>) -> bool {
    menu.items.iter().any(|item| match item {
        MenuItem::Action {
            name: named,
            action,
            ..
        } => named == name && action.partial_eq(&pick_track(kind, number)),
        _ => false,
    })
}

#[test]
fn lists_the_tracks_checking_the_one_playing() {
    let tracks = ["English".to_owned(), "German".to_owned()];
    for kind in TRACK_KINDS {
        assert!(
            track_menu(kind, &[], &Value::Null, false).is_none(),
            "{kind:?}: none for a file without, nor Off alone"
        );
    }

    let audio = track_menu(TrackKind::Audio, &tracks, &json!(2), false).unwrap();
    assert_eq!(audio.name, "Audio Track");
    assert_eq!(
        listed(&audio),
        [("English".into(), false), ("German".into(), true)]
    );
    assert!(picks(&audio, "German", TrackKind::Audio, Some(2)));
    let video = track_menu(TrackKind::Video, &tracks[..1], &json!(1), false).unwrap();
    assert_eq!(video.name, "Video Track");
    assert_eq!(listed(&video), [("English".into(), true)]);
    assert!(picks(&video, "English", TrackKind::Video, Some(1)));

    let subtitles = track_menu(TrackKind::Subtitle, &tracks, &Value::Null, false).unwrap();
    assert_eq!(subtitles.name, "Subtitle Track");
    assert_eq!(
        listed(&subtitles),
        [
            ("Off".into(), true),
            ("English".into(), false),
            ("German".into(), false)
        ]
    );
    assert!(picks(&subtitles, "Off", TrackKind::Subtitle, None));
    assert!(picks(&subtitles, "English", TrackKind::Subtitle, Some(1)));
    let subtitles = track_menu(TrackKind::Subtitle, &tracks, &json!(1), false).unwrap();
    assert_eq!(checked(&subtitles), ["English"]);

    // One past them, or not a number, checks none.
    for picked in [json!(3), json!("German")] {
        let audio = track_menu(TrackKind::Audio, &tracks, &picked, false).unwrap();
        assert!(checked(&audio).is_empty(), "{picked}");
    }
}

/// Whether `menu` ends with a separator, then Add File… running `command`
/// with no path, to ask for one.
fn adds_with(menu: &Menu, command: &str) -> bool {
    match &menu.items[..] {
        [
            ..,
            MenuItem::Separator,
            MenuItem::Action { name, action, .. },
        ] => name == "Add File…" && action.partial_eq(&Run::command(command)),
        _ => false,
    }
}

#[test]
fn offers_to_add_another_file_s_sound_or_subtitles_to_a_picture() {
    let tracks = ["English".to_owned()];
    let audio = track_menu(TrackKind::Audio, &tracks, &json!(1), true).unwrap();
    assert_eq!(
        listed(&audio),
        [("English".into(), true), ("Add File…".into(), false)]
    );
    assert!(adds_with(&audio, "block.audio.add_file"));
    let subtitles = track_menu(TrackKind::Subtitle, &tracks, &json!(1), true).unwrap();
    assert!(adds_with(&subtitles, "block.subtitles.add_file"));
    assert_eq!(
        listed(&subtitles),
        [
            ("Off".into(), false),
            ("English".into(), true),
            ("Add File…".into(), false)
        ]
    );

    // With none of its own, there's still one to add.
    let audio = track_menu(TrackKind::Audio, &[], &Value::Null, true).unwrap();
    assert_eq!(listed(&audio), [("Add File…".into(), false)]);
    assert!(adds_with(&audio, "block.audio.add_file"));
    let subtitles = track_menu(TrackKind::Subtitle, &[], &Value::Null, true).unwrap();
    assert_eq!(
        listed(&subtitles),
        [("Off".into(), true), ("Add File…".into(), false)]
    );

    // No picture to add them to, or video: none to add.
    for kind in [TrackKind::Audio, TrackKind::Subtitle] {
        assert!(
            track_menu(kind, &[], &Value::Null, false).is_none(),
            "{kind:?}"
        );
        let menu = track_menu(kind, &tracks, &json!(1), false).unwrap();
        assert!(!listed(&menu).iter().any(|(name, _)| name == "Add File…"));
        assert!(
            !menu
                .items
                .iter()
                .any(|item| matches!(item, MenuItem::Separator))
        );
    }
    assert!(track_menu(TrackKind::Video, &[], &Value::Null, true).is_none());
    let video = track_menu(TrackKind::Video, &tracks, &json!(1), true).unwrap();
    assert_eq!(listed(&video), [("English".into(), true)]);
}

/// The submenu of `kind`'s tracks in the menu bar as it was last set: its
/// items, the one checked marked.
fn tracks_in_the_menu_bar(kind: TrackKind, cx: &TestAppContext) -> Option<Vec<(String, bool)>> {
    let (menu, submenu) = match kind {
        TrackKind::Video => ("Video", "Video Track"),
        TrackKind::Audio => ("Audio", "Audio Track"),
        TrackKind::Subtitle => ("Subtitles", "Subtitle Track"),
    };
    let menus = TestAppContext::update(cx, |cx| cx.get_menus()).unwrap_or_default();
    let menu = menus.iter().find(|shown| shown.name == menu)?;
    let tracks = menu.items.iter().find_map(|item| match item {
        OwnedMenuItem::Submenu(shown) if shown.name == submenu => Some(shown),
        _ => None,
    })?;
    let items = tracks.items.iter().filter_map(|item| match item {
        OwnedMenuItem::Action { name, checked, .. } => Some((name.clone(), *checked)),
        _ => None,
    });
    Some(items.collect())
}

#[gpui::test]
fn the_track_menus_follow_the_block_in_front(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let now = |cx: &VisualTestContext| TestAppContext::update(cx, MenuState::now);
    assert_eq!(
        now(&cx).tracks,
        <[Vec<String>; 3]>::default(),
        "none with nothing open"
    );
    for kind in TRACK_KINDS {
        assert_eq!(now(&cx).state(pick_command(kind)), &Value::Null, "{kind:?}");
    }
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip-languages.mkv")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        !TestAppContext::update(cx, MenuState::now).tracks[2].is_empty()
    });
    let state = now(&cx);
    assert_eq!(
        state.tracks,
        [
            vec!["Track 1".to_owned()],
            vec!["English".to_owned(), "German".to_owned()],
            vec!["English".to_owned(), "French".to_owned()],
        ]
    );
    assert_eq!(state.state("block.video.select_track"), &json!(1));
    assert_eq!(state.state("block.audio.select_track"), &json!(1));

    // Set as soon as one is picked, from the menu or not.
    let pick = |kind, number, cx: &mut VisualTestContext| {
        cx.dispatch_action(pick_track(kind, number));
        cx.run_until_parked();
    };
    let row = |name: &str, on: bool| (name.to_owned(), on);
    let add = row("Add File…", false);
    pick(TrackKind::Audio, Some(2), &mut cx);
    assert_eq!(
        tracks_in_the_menu_bar(TrackKind::Audio, &cx),
        Some(vec![
            row("English", false),
            row("German", true),
            add.clone()
        ])
    );
    pick(TrackKind::Subtitle, Some(2), &mut cx);
    assert_eq!(
        tracks_in_the_menu_bar(TrackKind::Subtitle, &cx),
        Some(vec![
            row("Off", false),
            row("English", false),
            row("French", true),
            add.clone()
        ])
    );
    pick(TrackKind::Subtitle, None, &mut cx);
    assert_eq!(
        tracks_in_the_menu_bar(TrackKind::Subtitle, &cx),
        Some(vec![
            row("Off", true),
            row("English", false),
            row("French", false),
            add.clone()
        ])
    );
    assert_eq!(
        tracks_in_the_menu_bar(TrackKind::Video, &cx),
        Some(vec![row("Track 1", true)])
    );

    // A track it hasn't picks none, the one playing still checked.
    pick(TrackKind::Audio, Some(3), &mut cx);
    assert_eq!(
        tracks_in_the_menu_bar(TrackKind::Audio, &cx),
        Some(vec![row("English", false), row("German", true), add])
    );

    // Closed, the menus have none to list.
    cx.dispatch_action(Run::command("block.close"));
    cx.run_until_parked();
    for kind in TRACK_KINDS {
        assert_eq!(tracks_in_the_menu_bar(kind, &cx), None, "{kind:?}");
    }
}

/// Wait for the submenu of `kind`'s tracks in the menu bar to be
/// `shown`, the menus looking again every second.
fn shows_tracks(kind: TrackKind, shown: &[(&str, bool)], cx: &mut VisualTestContext) {
    let shown: Vec<(String, bool)> = (shown.iter())
        .map(|&(name, on)| (name.to_owned(), on))
        .collect();
    testing::wait_until(cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        tracks_in_the_menu_bar(kind, cx).as_ref() == Some(&shown)
    });
}

/// Choose Add File… in the menu bar's submenu of `kind`'s tracks, as
/// it was last set.
fn choose_add_file(kind: TrackKind, cx: &mut VisualTestContext) {
    let (menu, submenu) = match kind {
        TrackKind::Subtitle => ("Subtitles", "Subtitle Track"),
        _ => ("Audio", "Audio Track"),
    };
    let menus = TestAppContext::update(cx, |cx| cx.get_menus()).unwrap();
    let action = (menus.iter().find(|shown| shown.name == menu))
        .and_then(|menu| {
            menu.items.iter().find_map(|item| match item {
                OwnedMenuItem::Submenu(shown) if shown.name == submenu => Some(shown),
                _ => None,
            })
        })
        .and_then(|tracks| {
            tracks.items.iter().find_map(|item| match item {
                OwnedMenuItem::Action { name, action, .. } if name == "Add File…" => {
                    Some(action.boxed_clone())
                }
                _ => None,
            })
        })
        .expect("Add File…");
    cx.update(|window, cx| window.dispatch_action(action, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn the_menu_bar_adds_another_file_s_sound_or_subtitles_to_the_video_in_front(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip-ip.mkv")], cx)
        })
        .unwrap();
    // A video with no sound or subtitles of its own: Add File… alone.
    let add = ("Add File…", false);
    shows_tracks(TrackKind::Audio, &[add], &mut cx);
    shows_tracks(TrackKind::Subtitle, &[("Off", true), add], &mut cx);

    choose_add_file(TrackKind::Audio, &mut cx);
    let tone = testing::fixture("tone.m4a");
    cx.simulate_paths_selection(|options| {
        assert!(options.files && !options.multiple);
        Some(vec![tone.clone()])
    });
    shows_tracks(TrackKind::Audio, &[("tone.m4a", true), add], &mut cx);
    choose_add_file(TrackKind::Subtitle, &mut cx);
    cx.simulate_paths_selection(|_| Some(vec![testing::fixture("clip.srt")]));
    shows_tracks(
        TrackKind::Subtitle,
        &[("Off", false), ("clip", true), add],
        &mut cx,
    );

    // Cancelled, nothing's added.
    choose_add_file(TrackKind::Audio, &mut cx);
    cx.simulate_paths_selection(|_| None);
    shows_tracks(TrackKind::Audio, &[("tone.m4a", true), add], &mut cx);

    // Sound with no picture has none to add to: its own sound alone, and
    // no subtitles.
    cx.dispatch_action(Run::command("block.close"));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("tune.flac")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        tracks_in_the_menu_bar(TrackKind::Audio, cx).is_some()
    });
    let listed = tracks_in_the_menu_bar(TrackKind::Audio, &cx).unwrap();
    assert!(
        !listed.iter().any(|(name, _)| name == "Add File…"),
        "{listed:?}"
    );
    assert_eq!(tracks_in_the_menu_bar(TrackKind::Subtitle, &cx), None);
}

#[gpui::test]
fn the_chapters_menu_follows_the_block_in_front(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip-chapters.mkv")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        let state = TestAppContext::update(cx, MenuState::now);
        !state.chapters.is_empty()
    });
    let state = TestAppContext::update(&cx, MenuState::now);
    assert_eq!(state.chapters, ["Opening", "Middle", "End"]);
    assert_eq!(state.state("block.playback.go_to_chapter"), &json!(1));

    cx.dispatch_action(playback::go_to_chapter(3));
    cx.run_until_parked();
    let shown = cx.update(|_, cx| {
        let state = cx.try_global::<MenuState>().cloned().unwrap_or_default();
        state.state("block.playback.go_to_chapter").clone()
    });
    assert_eq!(shown, json!(3), "at once");
}

#[test]
fn the_video_menu_sizes_the_window_for_its_videos() {
    let menu = video_menu(&MenuState::default());
    let matches = menu.items.iter().any(|item| match item {
        MenuItem::Action { name, action, .. } => {
            name == "Match Video Size"
                && action.partial_eq(&Run::command("window.match_video_size"))
        }
        _ => false,
    });
    assert!(matches, "no Match Video Size in the Video menu");
}

#[test]
fn the_video_menu_picks_the_deblocking_checking_the_block_in_fronts() {
    picks_a_filter("Deblocking", "deblocking");
}

#[test]
fn the_video_menu_picks_the_debanding_checking_the_block_in_fronts() {
    picks_a_filter("Debanding", "debanding");
}

/// The Video menu has a menu `title` of how strongly to filter, which sets
/// `argument` and has the block in front's checked.
fn picks_a_filter(title: &str, argument: &str) {
    let found = |menu: &Menu| {
        menu.items.iter().find_map(|item| match item {
            MenuItem::Submenu(menu) if menu.name == title => Some(menu.clone()),
            _ => None,
        })
    };
    let command: &'static str = crate::api::by_id()
        .into_iter()
        .map(|spec| spec.id)
        .find(|id| *id == format!("block.video.set_{argument}"))
        .expect("its command");
    let mut state = MenuState::default();
    for (key, name) in [("off", "Off"), ("light", "Light"), ("strong", "Strong")] {
        state.states.insert(command, json!(key));
        let menu = found(&video_menu(&state)).expect("its menu");
        assert_eq!(checked(&menu), [name], "{key}");
        let picks = menu.items.iter().any(|item| match item {
            MenuItem::Action {
                name: named,
                action,
                ..
            } => named == name && action.partial_eq(&Run::with(command, json!({ argument: key }))),
            _ => false,
        });
        assert!(picks, "{name} picks it");
        let names: Vec<String> = listed(&menu).into_iter().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            [
                "Off",
                "Light",
                "Strong",
                &format!("Next {title}"),
                &format!("Previous {title}")
            ]
        );
    }
    // No block in front, or one with a way Plays has none of: none checked.
    for state in [json!(null), json!("medium")] {
        let mut menu_state = MenuState::default();
        menu_state.states.insert(command, state);
        let menu = found(&video_menu(&menu_state)).unwrap();
        assert_eq!(checked(&menu), Vec::<String>::new());
    }
}

#[test]
fn the_video_menu_checks_deinterlace_where_the_block_in_front_deinterlaces() {
    let deinterlace = |state: Value| {
        let mut menu_state = MenuState::default();
        menu_state
            .states
            .insert("block.video.deinterlace.toggle", state);
        let listed = listed(&video_menu(&menu_state));
        let found: Vec<_> = listed
            .into_iter()
            .filter(|(name, _)| name == "Deinterlace")
            .collect();
        assert_eq!(found.len(), 1, "one Deinterlace item");
        found[0].1
    };
    assert!(deinterlace(json!(true)));
    assert!(!deinterlace(json!(false)));
    assert!(!deinterlace(Value::Null), "no block in front");
}

#[test]
fn the_audio_menu_checks_the_effects_that_are_on() {
    let checked_with = |on: &[&'static str]| {
        let mut menu_state = MenuState::default();
        for toggle in on {
            menu_state.states.insert(toggle, json!(true));
        }
        let outputs = || Menu {
            name: "Output".into(),
            items: Vec::new(),
        };
        let menu = audio_menu(outputs(), outputs(), &menu_state);
        let names = [
            "Night Mode",
            "Dialogue Boost",
            "Same Loudness",
            "Skip Silence",
            "Equalizer",
        ];
        names.map(|name| {
            let listed = listed(&menu);
            let (_, checked) = listed.iter().find(|(listed, _)| listed == name).unwrap();
            *checked
        })
    };
    assert_eq!(checked_with(&[]), [false; 5]);
    for (index, toggle) in [
        "block.audio.night_mode.toggle",
        "block.audio.dialogue_boost.toggle",
        "block.audio.same_loudness.toggle",
        "block.audio.skip_silence.toggle",
        "block.audio.equalizer.toggle",
    ]
    .into_iter()
    .enumerate()
    {
        let alone: [bool; 5] = std::array::from_fn(|at| at == index);
        assert_eq!(checked_with(&[toggle]), alone, "{toggle}");
    }
}

#[test]
fn the_video_menu_picks_the_upscaling_checking_the_block_in_fronts() {
    let upscaling = |menu: &Menu| {
        menu.items.iter().find_map(|item| match item {
            MenuItem::Submenu(menu) if menu.name == "Upscaling" => Some(menu.clone()),
            _ => None,
        })
    };
    let mut state = MenuState::default();
    for (key, name) in [
        ("smooth", "Smooth"),
        ("sharp", "Sharp"),
        ("nearest", "Nearest"),
    ] {
        state.states.insert("block.video.set_upscaling", json!(key));
        let menu = upscaling(&video_menu(&state)).expect("an Upscaling menu");
        assert_eq!(checked(&menu), [name], "{key}");
        let picks = menu.items.iter().any(|item| match item {
            MenuItem::Action {
                name: named,
                action,
                ..
            } => {
                named == name
                    && action.partial_eq(&Run::with(
                        "block.video.set_upscaling",
                        json!({ "upscaling": key }),
                    ))
            }
            _ => false,
        });
        assert!(picks, "{name} picks it");
        let names: Vec<String> = listed(&menu).into_iter().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            [
                "Smooth",
                "Sharp",
                "Nearest",
                "Next Upscaling",
                "Previous Upscaling"
            ]
        );
    }
    // No block in front, or one with a way Plays has none of: none checked.
    for state in [json!(null), json!("bicubic")] {
        let mut menu_state = MenuState::default();
        menu_state.states.insert("block.video.set_upscaling", state);
        let menu = upscaling(&video_menu(&menu_state)).unwrap();
        assert_eq!(checked(&menu), Vec::<String>::new());
    }
}

#[test]
fn the_interface_menu_shows_video_only_or_each_panel_in_the_block_its_window_and_every_window() {
    let mut state = MenuState::default();
    for (command, on) in [
        ("window.video_only.toggle", true),
        ("block.controls.toggle", true),
        ("block.top_bar.toggle", false),
        ("block.track_switcher.toggle", true),
        ("block.notes.toggle", false),
        ("window.notes.toggle", true),
        ("app.top_bar.toggle", true),
    ] {
        state.states.insert(command, json!(on));
    }
    let menu = interface_menu(&state);
    assert_eq!(menu.name, "Interface");
    let separators: Vec<usize> = menu
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(item, MenuItem::Separator))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(separators, [1, 7, 13], "one group each");
    let panel = |name: &str, on| (name.to_owned(), on);
    assert_eq!(
        listed(&menu),
        [
            panel("Video Only", true),
            panel("Show/Hide All", false),
            panel("Show/Hide Controls", true),
            panel("Show/Hide Top Bar", false),
            panel("Show/Hide Switcher", true),
            panel("Show/Hide Notes", false),
            panel("Show/Hide All in Window", false),
            panel("Show/Hide Controls in Window", false),
            panel("Show/Hide Top Bar in Window", false),
            panel("Show/Hide Switcher in Window", false),
            panel("Show/Hide Notes in Window", true),
            panel("Show/Hide All in Every Window", false),
            panel("Show/Hide Controls in Every Window", false),
            panel("Show/Hide Top Bar in Every Window", true),
            panel("Show/Hide Switcher in Every Window", false),
            panel("Show/Hide Notes in Every Window", false),
        ]
    );
    let video = listed(&video_menu(&state));
    assert!(
        video.iter().all(|(name, _)| !name.starts_with("Show ")),
        "not in the Video menu too: {video:?}"
    );
}

#[gpui::test]
fn the_interface_menu_comes_before_the_window_menu(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    let names: Vec<String> = TestAppContext::update(&cx, |cx| {
        menus(cx).into_iter().map(|menu| menu.name.into()).collect()
    });
    let at = |name: &str| names.iter().position(|menu| menu == name);
    assert_eq!(at("Interface").map(|at| at + 1), at("Window"), "{names:?}");
}

#[gpui::test]
fn the_help_menu_comes_last_sponsoring_plays_and_opening_its_repository(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    let (last, items) = TestAppContext::update(&cx, |cx| {
        let help = menus(cx).pop().unwrap();
        (help.name.to_string(), listed(&help))
    });
    assert_eq!(last, "Help");
    let names: Vec<String> = items.into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["Sponsor Plays", "Plays on GitHub"]);
}

#[test]
fn the_window_menu_goes_to_the_next_window_or_the_one_before() {
    let menu = window_menu(&MenuState::default());
    let has = |title: &str, command: &str| {
        menu.items.iter().any(|item| match item {
            MenuItem::Action { name, action, .. } => {
                name == title && action.partial_eq(&Run::command(command))
            }
            _ => false,
        })
    };
    assert!(has("Next Window", "window.next"), "no Next Window");
    assert!(
        has("Previous Window", "window.previous"),
        "no Previous Window"
    );
}

#[test]
fn open_recent_opens_the_files_played_lately_by_name_and_folder_where_shared() {
    let none = file_menu(&MenuState::default());
    fn recent(menu: &Menu) -> Option<&Menu> {
        menu.items.iter().find_map(|item| match item {
            MenuItem::Submenu(menu) if menu.name == "Open Recent" => Some(menu),
            _ => None,
        })
    }
    assert!(recent(&none).is_none(), "none without any");

    let state = MenuState {
        recent_files: ["/media/a/x.mkv", "/media/b/x.mkv", "/media/b/y.mp4"]
            .map(str::to_owned)
            .into(),
        ..MenuState::default()
    };
    let file = file_menu(&state);
    let at = file
        .items
        .iter()
        .position(|item| matches!(item, MenuItem::Submenu(_)));
    assert_eq!(at, Some(2), "after Open URL…");
    let menu = recent(&file).expect("Open Recent");
    let items: Vec<(String, Option<OpenRecent>, Option<Run>)> = menu
        .items
        .iter()
        .map(|item| match item {
            MenuItem::Action { name, action, .. } => (
                name.to_string(),
                action.as_any().downcast_ref::<OpenRecent>().cloned(),
                action.as_any().downcast_ref::<Run>().cloned(),
            ),
            _ => (String::new(), None, None),
        })
        .collect();
    let open = |name: &str, file: &str| (name.to_owned(), Some(OpenRecent(file.into())), None);
    assert_eq!(
        items,
        [
            open("x.mkv — /media/a", "/media/a/x.mkv"),
            open("x.mkv — /media/b", "/media/b/x.mkv"),
            open("y.mp4", "/media/b/y.mp4"),
            (String::new(), None, None),
            (
                "Clear Recent Files".to_owned(),
                None,
                Some(Run::command("app.clear_recent_files"))
            ),
        ]
    );
}

/// A file played lately whose name isn't UTF-8 is listed by its name, as
/// near as text comes, with its folder where another shares its name,
/// and opened by what names it whole.
#[test]
fn open_recent_lists_a_file_whose_name_isnt_utf8_by_its_name() {
    let state = MenuState {
        recent_files: ["file:///media/a/x%FF.mkv", "file:///media/b%FE/x%FF.mkv"]
            .map(str::to_owned)
            .into(),
        ..MenuState::default()
    };
    let file = file_menu(&state);
    let menu = file
        .items
        .iter()
        .find_map(|item| match item {
            MenuItem::Submenu(menu) if menu.name == "Open Recent" => Some(menu),
            _ => None,
        })
        .expect("Open Recent");
    let items: Vec<(String, Option<OpenRecent>)> = menu.items[..2]
        .iter()
        .map(|item| match item {
            MenuItem::Action { name, action, .. } => (
                name.to_string(),
                action.as_any().downcast_ref::<OpenRecent>().cloned(),
            ),
            _ => (String::new(), None),
        })
        .collect();
    let open = |name: &str, file: &str| (name.to_owned(), Some(OpenRecent(file.into())));
    assert_eq!(
        items,
        [
            open("x\u{fffd}.mkv — /media/a", "file:///media/a/x%FF.mkv"),
            open(
                "x\u{fffd}.mkv — /media/b\u{fffd}",
                "file:///media/b%FE/x%FF.mkv"
            ),
        ]
    );
}

/// A stream played lately is listed by its host and the end of its path,
/// with its URL where another shares them, but not its user, password or
/// query, which may be secret; and is opened by its URL whole.
#[test]
fn open_recent_lists_a_stream_without_its_secrets_and_opens_it_whole() {
    let urls = [
        "https://user:secret@cdn.example/one/index.m3u8?token=secret",
        "https://cdn.example/two/index.m3u8",
        "rtsp://user:secret@camera/door",
    ];
    let state = MenuState {
        recent_files: urls.map(str::to_owned).into(),
        ..MenuState::default()
    };
    let menu = recent_menu(&state).expect("Open Recent");
    let items: Vec<(String, Option<OpenRecent>)> = menu.items[..urls.len()]
        .iter()
        .map(|item| match item {
            MenuItem::Action { name, action, .. } => (
                name.to_string(),
                action.as_any().downcast_ref::<OpenRecent>().cloned(),
            ),
            _ => (String::new(), None),
        })
        .collect();
    let names = [
        "cdn.example/index.m3u8 — https://cdn.example/one/index.m3u8",
        "cdn.example/index.m3u8 — https://cdn.example/two/index.m3u8",
        "camera/door",
    ];
    let expected = names
        .iter()
        .zip(urls)
        .map(|(name, url)| ((*name).to_owned(), Some(OpenRecent(url.into()))));
    assert_eq!(items, expected.collect::<Vec<_>>());
}

/// A stream opened by its URL is listed in the menu bar, and its item
/// opens it again.
#[gpui::test]
fn a_stream_opened_is_in_open_recent_which_opens_it_again(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let clip = testing::fixture("clip.mp4");
    let at = media::testing::http::serve(clip.parent().unwrap().to_owned(), None);
    let url = format!("http://{at}/clip.mp4");
    let open = Invocation::new("app.open").with_args(json!({"urls": [url]}));
    TestAppContext::update(&cx, |cx| api::run(open, cx)).unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    cx.run_until_parked();
    assert_eq!(open_recent_in_the_menu_bar(&cx), [format!("{at}/clip.mp4")]);

    cx.dispatch_action(OpenRecent(url.clone()));
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 2, cx));
    let played = window
        .read_with(&cx, |player_window, cx| {
            let blocks = player_window.all_blocks().into_iter();
            let sources = blocks.map(|block| block.read(cx).player().source().clone());
            sources.collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(played, vec![media::Source::Url(url); 2]);
    assert_eq!(open_recent_in_the_menu_bar(&cx).len(), 1, "listed once");
}

#[gpui::test]
fn open_recent_with_command_held_adds_to_the_window_in_front_whatever_settings_say(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.several_files = SeveralFiles::Windows;
            s.open_in_new_window = true;
        });
    });
    let clip = testing::fixture("clip.mp4");
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![clip], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let windows = |cx: &TestAppContext| {
        cx.windows()
            .into_iter()
            .filter_map(PlayerWindowHandle::of)
            .count()
    };
    let recent = testing::fixture("clip-ip.mkv")
        .to_string_lossy()
        .into_owned();

    cx.simulate_modifiers_change(Modifiers::secondary_key());
    cx.dispatch_action(OpenRecent(recent.clone()));
    cx.run_until_parked();
    assert_eq!(windows(&cx), 1, "added to the window in front");
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 2, cx));

    cx.simulate_modifiers_change(Modifiers::none());
    cx.dispatch_action(OpenRecent(recent));
    testing::wait_until(&mut cx, |cx| windows(cx) == 2);
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.all_blocks().len())
        .unwrap();
    assert_eq!(blocks, 2);
}

#[gpui::test]
fn the_menus_follow_the_files_played_lately(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|_, cx| crate::recents::FILES.note("/media/a.mkv", cx));
    cx.run_until_parked();
    let shown = cx.update(|_, cx| cx.global::<MenuState>().recent_files.clone());
    assert_eq!(shown, ["/media/a.mkv"]);
}

/// What File → Open Recent lists in the menu bar as it was last set, none
/// without the submenu.
fn open_recent_in_the_menu_bar(cx: &VisualTestContext) -> Vec<String> {
    let menus = TestAppContext::update(cx, |cx| cx.get_menus()).unwrap_or_default();
    let file = menus.iter().find(|menu| menu.name == "File");
    let recent = file
        .into_iter()
        .flat_map(|file| &file.items)
        .find_map(|item| match item {
            OwnedMenuItem::Submenu(menu) if menu.name == "Open Recent" => Some(menu),
            _ => None,
        });
    recent
        .into_iter()
        .flat_map(|menu| &menu.items)
        .map_while(|item| match item {
            OwnedMenuItem::Action { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn the_menu_bar_is_set_again_as_it_closes_not_while_its_open(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.run_until_parked();
    assert!(open_recent_in_the_menu_bar(&cx).is_empty(), "none played");

    // Set again while it's open, it would close under the pointer, losing
    // the click on its way to an item.
    cx.simulate_app_menu(true);
    cx.update(|_, cx| crate::recents::FILES.note("/media/a.mkv", cx));
    cx.run_until_parked();
    let known = cx.update(|_, cx| cx.global::<MenuState>().recent_files.clone());
    assert_eq!(known, ["/media/a.mkv"], "the menus know of it");
    assert!(
        open_recent_in_the_menu_bar(&cx).is_empty(),
        "but the menu bar stays as it is while it's open"
    );

    cx.simulate_app_menu(false);
    assert_eq!(
        open_recent_in_the_menu_bar(&cx),
        ["a.mkv"],
        "and is set as it closes"
    );

    cx.update(|_, cx| crate::recents::FILES.note("/media/b.mkv", cx));
    cx.run_until_parked();
    assert_eq!(
        open_recent_in_the_menu_bar(&cx),
        ["b.mkv", "a.mkv"],
        "closed, at once"
    );
}

#[gpui::test]
fn a_key_in_the_menu_bar_runs_only_what_it_would_in_the_window_in_front(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let seek = api::Run::command("block.playback.seek_forward");
    let settings = api::Run::command("app.settings.open");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(cx.menu_key_enabled(&seek), "→ seeks the player in front");
    assert!(cx.menu_key_enabled(&settings), "⌘, opens Settings");

    // Another of Plays' windows in front has its own arrows.
    let about = testing::open_about(&mut cx);
    assert!(!about.menu_key_enabled(&seek), "→ is About's");
    assert!(about.menu_key_enabled(&settings), "⌘, works anywhere");
    let settings_window = testing::open_settings(&mut cx);
    assert!(!settings_window.menu_key_enabled(&seek), "→ is Settings'");
    assert!(settings_window.menu_key_enabled(&settings));

    // As does a window of the system's, as the Open dialog.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(cx.menu_key_enabled(&seek), "back to the player");
    cx.deactivate_window();
    assert!(!cx.menu_key_enabled(&seek), "→ is the dialog's");
    assert!(cx.menu_key_enabled(&settings), "⌘, works anywhere");

    // Nor does a key run an item the menus have off.
    cx.update(|_, cx| cx.validate_menu_actions_with(|_, _| Some(false)));
    assert!(!cx.menu_key_enabled(&settings), "off");
}

#[gpui::test]
fn clear_recent_files_forgets_them_and_the_menu_follows(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    TestAppContext::update(&cx, |cx| {
        crate::recents::FILES.note("/media/a.mkv", cx);
        assert_eq!(MenuState::now(cx).recent_files, ["/media/a.mkv"]);
        api::run(api::Invocation::new("app.clear_recent_files"), cx).unwrap();
        assert!(crate::recents::FILES.list(cx).is_empty());
        assert!(MenuState::now(cx).recent_files.is_empty());
    });
}

#[test]
fn the_window_menu_opens_names_closes_goes_back_to_and_moves_windows() {
    let state = MenuState {
        windows: 3,
        states: BTreeMap::from([("window.move", json!(2))]),
        ..MenuState::default()
    };
    let menu = window_menu(&state);
    let has = |title: &str, command: &str| {
        menu.items.iter().any(|item| match item {
            MenuItem::Action { name, action, .. } => {
                name == title && action.partial_eq(&Run::command(command))
            }
            _ => false,
        })
    };
    assert!(
        matches!(&menu.items[0], MenuItem::Action { name, action, .. }
            if name == "Command Palette…"
                && action.partial_eq(&Run::command("window.command_palette"))),
        "the palette first"
    );
    for (title, command) in [
        ("Go to…", "window.go_to"),
        ("New Window", "window.new"),
        ("Rename Window…", "window.rename"),
        ("Close Other Windows", "window.close_others"),
        ("Go Back One Window", "window.back"),
        ("Go to Recent Window", "window.recent"),
        ("Move Window Backward", "window.move.backward"),
        ("Move Window Forward", "window.move.forward"),
    ] {
        assert!(has(title, command), "no {title}");
    }

    // A number for each window, the one in front's checked.
    let numbers = menu.items.iter().find_map(|item| match item {
        MenuItem::Submenu(menu) if menu.name == "Move Window To" => Some(menu),
        _ => None,
    });
    let numbers = numbers.expect("no Move Window To");
    let items: Vec<(String, bool)> = numbers
        .items
        .iter()
        .map(|item| match item {
            MenuItem::Action {
                name,
                action,
                checked,
                ..
            } => {
                let number: usize = name.parse().expect("a number");
                assert!(action.partial_eq(&window::move_to(number)), "{name}");
                (name.to_string(), *checked)
            }
            _ => panic!("a number"),
        })
        .collect();
    let expected = [("1", false), ("2", true), ("3", false)].map(|(n, c)| (n.to_owned(), c));
    assert_eq!(items, expected);

    let alone = window_menu(&MenuState {
        windows: 1,
        ..MenuState::default()
    });
    let numbered = alone
        .items
        .iter()
        .any(|item| matches!(item, MenuItem::Submenu(menu) if menu.name == "Move Window To"));
    assert!(!numbered, "nowhere to move one alone");
}

#[test]
fn the_menus_close_copy_maximize_name_and_move_the_block_in_front() {
    let state = MenuState {
        places: 3,
        others: vec![
            ("a1".into(), "Window 1".into()),
            ("c3".into(), "Stage".into()),
        ],
        states: BTreeMap::from([("block.move", json!(3))]),
        ..MenuState::default()
    };
    let has = |menu: &Menu, title: &str, command: &str| {
        menu.items.iter().any(|item| match item {
            MenuItem::Action { name, action, .. } => {
                name == title && action.partial_eq(&Run::command(command))
            }
            _ => false,
        })
    };
    let file = file_menu(&state);
    for (title, command) in [
        ("Close Other Files", "block.close_others"),
        ("Copy File Path", "block.copy_path"),
        ("Copy Current Time", "block.copy_time"),
    ] {
        assert!(has(&file, title, command), "no {title}");
    }
    let window = window_menu(&state);
    for (title, command) in [
        ("Maximize Block", "block.zoom"),
        ("Float Block", "block.float.toggle"),
        ("Rename Block…", "block.rename"),
        ("Move Block to New Window", "block.move_to_new_window"),
        ("Go Back One Block", "block.back"),
        ("Go to Recent Block", "block.recent"),
    ] {
        assert!(has(&window, title, command), "no {title}");
    }

    let submenu = |menu: &Menu, title: &str| -> Option<Vec<(String, bool, Run)>> {
        menu.items.iter().find_map(|item| match item {
            MenuItem::Submenu(menu) if menu.name == title => Some(
                menu.items
                    .iter()
                    .map(|item| match item {
                        MenuItem::Action {
                            name,
                            action,
                            checked,
                            ..
                        } => {
                            let run = action.as_any().downcast_ref::<Run>().expect("a Run");
                            (name.to_string(), *checked, run.clone())
                        }
                        _ => panic!("an item"),
                    })
                    .collect(),
            ),
            _ => None,
        })
    };
    // A place for each block, the one in front's checked.
    let places = submenu(&window, "Move Block To").expect("no Move Block To");
    let expected: Vec<(String, bool, Run)> = [(1, false), (2, false), (3, true)]
        .into_iter()
        .map(|(place, checked)| (place.to_string(), checked, block::move_to(place)))
        .collect();
    assert_eq!(places, expected);
    // The other windows, by label or number.
    let others = submenu(&window, "Move Block to Window").expect("no Move Block to Window");
    let expected = vec![
        ("Window 1".to_owned(), false, block::move_to_window("a1")),
        ("Stage".to_owned(), false, block::move_to_window("c3")),
    ];
    assert_eq!(others, expected);

    // A block alone has nowhere else to go in its window; a window alone,
    // no other window; and none in front, nothing to move.
    let alone = window_menu(&MenuState {
        places: 1,
        ..state.clone()
    });
    assert!(submenu(&alone, "Move Block To").is_none());
    assert!(submenu(&alone, "Move Block to Window").is_some());
    let one_window = window_menu(&MenuState {
        others: Vec::new(),
        ..state.clone()
    });
    assert!(submenu(&one_window, "Move Block to Window").is_none());
    let empty = window_menu(&MenuState { places: 0, ..state });
    assert!(submenu(&empty, "Move Block to Window").is_none());
}

#[test]
fn checks_the_aspect_ratio_and_crop_of_the_block_in_front() {
    let state = MenuState::default();
    assert_eq!(checked(&aspect_menu(&Value::Null, &state)), ["Original"]);
    let ratio = ASPECT_RATIOS[1];
    assert_eq!(checked(&aspect_menu(&json!(ratio.name), &state)), ["4:3"]);
    assert_eq!(checked(&crop_menu(&Value::Null, &state)), ["None"]);
    let crop = CROPS[CROPS.len() - 1];
    assert_eq!(checked(&crop_menu(&json!(crop.name), &state)), [crop.name]);
}

/// Its Video menu picks a color format, the one of the block in front
/// checked: as the file says where it has none picked.
#[test]
fn the_video_menu_picks_the_color_format_checking_the_block_in_fronts() {
    let formats = |state: Value| {
        let mut menu_state = MenuState::default();
        (menu_state.states).insert("block.video.set_color_format", state);
        (video_menu(&menu_state).items.into_iter())
            .find_map(|item| match item {
                MenuItem::Submenu(menu) if menu.name == "Color Format" => Some(menu),
                _ => None,
            })
            .expect("a Color Format menu")
    };
    let picks = [("Auto", None)]
        .into_iter()
        .chain(ColorFormat::ALL.map(|each| (each.name(), Some(each))));
    for (name, format) in picks {
        let menu = formats(json!(format.map(ColorFormat::key)));
        assert_eq!(checked(&menu), [name]);
        let runs = menu.items.iter().any(|item| match item {
            MenuItem::Action {
                name: named,
                action,
                ..
            } => named == name && action.partial_eq(&video::set_color_format(format)),
            _ => false,
        });
        assert!(runs, "{name} picks it");
    }
    let names: Vec<_> = (listed(&formats(Value::Null)).into_iter())
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        names,
        [
            "Auto",
            "SDR",
            "HDR10",
            "HDR P3",
            "HLG",
            "Next Color Format",
            "Previous Color Format"
        ]
    );
    // One that Plays has none of: none checked.
    assert_eq!(checked(&formats(json!("hdr99"))), Vec::<String>::new());
}

#[test]
fn checks_fit_or_fill_for_the_block_in_front() {
    let items = |fit: Value| Menu {
        name: "Video".into(),
        items: fit_items(&fit).collect(),
    };
    let both = [("Fit".to_owned(), true), ("Fill".to_owned(), false)];
    assert_eq!(listed(&items(json!("fit"))), both);
    assert_eq!(checked(&items(json!("fill"))), ["Fill"]);
    assert_eq!(
        checked(&items(Value::Null)),
        Vec::<String>::new(),
        "no block"
    );
    let runs = |name: &str| {
        fit_items(&Value::Null).find_map(|item| match item {
            MenuItem::Action {
                name: named,
                action,
                ..
            } if named == name => action.as_any().downcast_ref::<Run>().cloned(),
            _ => None,
        })
    };
    assert_eq!(runs("Fill"), Some(video::set_fit(VideoFit::Fill)));
    assert_eq!(runs("Fit"), Some(video::set_fit(VideoFit::Fit)));
    let menu = video_menu(&MenuState::default());
    let names: Vec<_> = listed(&menu).into_iter().map(|(name, _)| name).collect();
    let at = |name: &str| names.iter().position(|each| each == name);
    assert_eq!(at("Fill"), at("Fit").map(|at| at + 1), "{names:?}");
    assert_eq!(
        at("Reset Picture"),
        at("Fill").map(|at| at + 1),
        "{names:?}"
    );
}

#[gpui::test]
fn the_menus_know_the_blocks_in_front_and_the_other_windows(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    let now = |cx: &VisualTestContext| TestAppContext::update(cx, MenuState::now);
    let open = |cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap()
    };
    let name = |window: PlayerWindowHandle, cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| player_window.id().to_string())
            .unwrap()
    };
    let second = open(&mut cx);
    let third = open(&mut cx);
    first
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip.mp4")], cx);
        })
        .unwrap();
    cx.run_until_parked();

    let state = now(&cx);
    assert_eq!(state.places, 1, "the window in front's");
    let others = |names: [(PlayerWindowHandle, &str); 2], cx: &VisualTestContext| {
        names.map(|(window, title)| (name(window, cx), title.to_owned()))
    };
    let expected = others([(second, "Window 2"), (third, "Window 3")], &cx);
    assert_eq!(
        state.others, expected,
        "by number, the one in front left out"
    );

    second
        .update(&mut cx, |player_window, window, cx| {
            player_window.set_label("Stage", window, cx)
        })
        .unwrap()
        .unwrap();
    let expected = others([(second, "Stage"), (third, "Window 3")], &cx);
    assert_eq!(now(&cx).others, expected, "by label");
}

#[gpui::test]
fn the_menus_number_the_windows_as_they_open_and_close(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let shown = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|_, cx| {
            let state = cx.try_global::<MenuState>().cloned().unwrap_or_default();
            (state.windows, state.state("window.move").clone())
        })
    };
    let open = |cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap()
    };

    open(&mut cx);
    let third = open(&mut cx);
    assert_eq!(shown(&mut cx), (3, json!(1)), "the first in front");
    third
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    assert_eq!(shown(&mut cx).0, 2, "one closed");
}

#[gpui::test]
fn the_menus_follow_the_picture_of_the_block_in_front_at_once(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            let files = ["clip.mp4", "clip-ip.mkv"].map(testing::fixture);
            player_window.open_paths(files.into(), cx)
        })
        .unwrap();
    testing::wait_in_window(&mut cx, |cx| testing::shows(cx, "block-1"));
    // Each block's media known, the mouse over it.
    for block in ["block-1", "block-0"] {
        testing::hover(&mut cx, block);
        testing::wait_until(&mut cx, |cx| {
            let mut known = false;
            window
                .update(cx, |player_window, _, cx| {
                    player_window.with_active(cx, |view, _| known = view.player().is_known())
                })
                .unwrap();
            known
        });
    }
    let shown = |cx: &mut VisualTestContext| {
        let state = cx.update(|_, cx| cx.try_global::<MenuState>().cloned());
        state.map(|state| {
            let read = |command| state.state(command).clone();
            (
                read("block.video.set_aspect_ratio"),
                read("block.video.set_crop"),
            )
        })
    };
    let crop = CROPS[1];
    let ratio = json!(ASPECT_RATIOS[0].name);
    let none = Value::Null;

    cx.dispatch_action(video::set_crop(Some(crop)));
    cx.run_until_parked();
    assert_eq!(shown(&mut cx), Some((none.clone(), json!(crop.name))));

    testing::hover(&mut cx, "block-1");
    assert_eq!(
        shown(&mut cx),
        Some((none.clone(), none.clone())),
        "the other block's"
    );
    cx.dispatch_action(Run::command("block.video.next_aspect_ratio"));
    cx.run_until_parked();
    assert_eq!(shown(&mut cx), Some((ratio.clone(), none.clone())));

    testing::hover(&mut cx, "block-0");
    assert_eq!(shown(&mut cx), Some((none.clone(), json!(crop.name))));

    // Gone to from the keyboard: the other block's again.
    cx.dispatch_action(Run::command("block.focus.next"));
    cx.run_until_parked();
    assert_eq!(shown(&mut cx), Some((ratio, none)));
}

#[test]
fn checks_the_output_picked() {
    let devices = [device("a", "Speakers"), device("b", "Headphones")];
    assert_eq!(
        listed(&output_menu(&devices, None, &MenuState::default())),
        [
            ("System Default".into(), true),
            ("Speakers".into(), false),
            ("Headphones".into(), false),
        ]
    );
    let picked = AudioDevice {
        id: "b".into(),
        name: "Headphones".into(),
    };
    assert_eq!(
        listed(&output_menu(&devices, Some(&picked), &MenuState::default())),
        [
            ("System Default".into(), false),
            ("Speakers".into(), false),
            ("Headphones".into(), true),
        ]
    );
}

fn screen(id: u32, name: &str) -> Screen {
    Screen {
        id,
        name: name.into(),
        bounds: Bounds::default(),
        built_in: false,
    }
}

fn tv(id: &str, name: &str) -> Device {
    Device {
        kind: Protocol::Fake,
        id: id.into(),
        name: name.into(),
        shows: Shows::Video,
        address: (std::net::Ipv4Addr::LOCALHOST, 0).into(),
    }
}

fn speaker(id: &str, name: &str) -> Device {
    Device {
        shows: Shows::Sound,
        ..tv(id, name)
    }
}

#[test]
fn lists_the_speakers_after_the_outputs_and_checks_the_one_cast_to_instead() {
    let devices = [device("a", "Headphones")];
    let mut outputs = MenuState {
        speakers: vec![speaker("k", "Kitchen"), speaker("p", "Phantom")],
        ..MenuState::default()
    };
    assert_eq!(
        listed(&output_menu(&devices, None, &outputs)),
        [
            ("System Default".into(), true),
            ("Headphones".into(), false),
            ("Kitchen".into(), false),
            ("Phantom".into(), false),
        ]
    );
    outputs.casting = Some(speaker("p", "Phantom"));
    assert_eq!(
        listed(&output_menu(&devices, None, &outputs)),
        [
            ("System Default".into(), false),
            ("Headphones".into(), false),
            ("Kitchen".into(), false),
            ("Phantom".into(), true),
        ]
    );
    // A TV it casts to plays its sound too.
    outputs.casting = Some(tv("t", "Living Room"));
    assert_eq!(
        listed(&output_menu(&devices, None, &outputs))
            .last()
            .cloned(),
        Some(("Living Room".into(), true))
    );
}

#[test]
fn a_speaker_cast_to_leaves_the_picture_on_its_screen() {
    let outputs = MenuState {
        screens: vec![screen(1, "Built-in Display")],
        front: Some(1),
        devices: vec![tv("t", "Living Room")],
        speakers: vec![speaker("k", "Kitchen")],
        casting: Some(speaker("k", "Kitchen")),
        ..MenuState::default()
    };
    assert_eq!(
        listed(&screen_menu(&outputs)),
        [
            ("Built-in Display".into(), true),
            ("Living Room".into(), false),
        ]
    );
}

#[test]
fn checks_the_screen_the_window_in_front_is_on() {
    let outputs = MenuState {
        screens: vec![screen(1, "Built-in Display"), screen(7, "Beamer")],
        front: Some(7),
        ..MenuState::default()
    };
    assert_eq!(
        listed(&screen_menu(&outputs)),
        [("Built-in Display".into(), false), ("Beamer".into(), true),]
    );
}

#[test]
fn checks_the_device_the_block_in_front_casts_to_instead() {
    let mut outputs = MenuState {
        screens: vec![screen(1, "Built-in Display")],
        front: Some(1),
        devices: vec![tv("a", "Bedroom"), tv("b", "Living Room")],
        ..MenuState::default()
    };
    assert_eq!(
        listed(&screen_menu(&outputs)),
        [
            ("Built-in Display".into(), true),
            ("Bedroom".into(), false),
            ("Living Room".into(), false),
        ]
    );
    outputs.casting = Some(tv("b", "Living Room"));
    assert_eq!(
        listed(&screen_menu(&outputs)),
        [
            ("Built-in Display".into(), false),
            ("Bedroom".into(), false),
            ("Living Room".into(), true),
        ]
    );
    // Still cast to while it isn't found.
    outputs.devices.pop();
    assert_eq!(
        listed(&screen_menu(&outputs)).last().cloned(),
        Some(("Living Room".into(), true))
    );
}

#[test]
fn a_device_found_by_two_protocols_shows_as_two() {
    let dlna = |id: &str, name: &str| Device {
        kind: Protocol::Dlna,
        ..speaker(id, name)
    };
    // The Phantom as an AirPlay speaker, an output, and with DLNA, a
    // speaker cast to.
    let devices = [device("desk", "Desk"), device("airplay:ph", "Phantom")];
    let outputs = MenuState {
        speakers: vec![dlna("uuid-1", "Phantom"), speaker("k", "Kitchen")],
        ..MenuState::default()
    };
    assert_eq!(
        listed(&output_menu(&devices, None, &outputs)),
        [
            ("System Default".into(), true),
            ("Desk".into(), false),
            ("Phantom (AirPlay)".into(), false),
            ("Phantom (DLNA)".into(), false),
            ("Kitchen".into(), false),
        ]
    );
    assert_eq!(
        listed(&block_output_menu(
            &[device("hdmi", "Beamer"), device("airplay:tv", "Beamer")],
            None,
            None
        )),
        [
            ("Same as the App".into(), true),
            ("Beamer".into(), false),
            ("Beamer (AirPlay)".into(), false),
        ],
        "this computer's own output keeps its name"
    );
    // A TV with two, beside a screen of that name.
    let outputs = MenuState {
        screens: vec![screen(1, "Living Room")],
        devices: vec![tv("a", "Living Room"), dlna("b", "Living Room")],
        ..MenuState::default()
    };
    assert_eq!(
        listed(&screen_menu(&outputs)),
        [
            ("Living Room".into(), false),
            ("Living Room (Fake)".into(), false),
            ("Living Room (DLNA)".into(), false),
        ]
    );
    let outputs = MenuState {
        devices: vec![tv("a", "Living Room")],
        ..outputs
    };
    assert_eq!(
        listed(&screen_menu(&outputs)),
        [
            ("Living Room".into(), false),
            ("Living Room (Fake)".into(), false),
        ],
        "told apart from the screen too"
    );
}

#[test]
fn lists_the_output_picked_while_it_is_away() {
    let picked = AudioDevice {
        id: "c".into(),
        name: "TV".into(),
    };
    assert_eq!(
        listed(&output_menu(
            &[device("a", "Speakers")],
            Some(&picked),
            &MenuState::default()
        )),
        [
            ("System Default".into(), false),
            ("Speakers".into(), false),
            ("TV (Not Connected)".into(), true),
        ]
    );
}

#[test]
fn checks_the_output_the_block_in_front_plays_through() {
    let devices = [device("a", "Speakers"), device("b", "TV")];
    assert_eq!(
        listed(&block_output_menu(&devices, None, None)),
        [
            ("Same as the App".into(), true),
            ("Speakers".into(), false),
            ("TV".into(), false),
        ]
    );
    let own = AudioDevice {
        id: "b".into(),
        name: "TV".into(),
    };
    assert_eq!(
        listed(&block_output_menu(&devices, Some(&own), None)),
        [
            ("Same as the App".into(), false),
            ("Speakers".into(), false),
            ("TV".into(), true),
        ]
    );
    assert_eq!(
        listed(&block_output_menu(&devices[..1], Some(&own), None)),
        [
            ("Same as the App".into(), false),
            ("Speakers".into(), false),
            ("TV (Not Connected)".into(), true),
        ],
        "listed while it is away"
    );

    // The speakers its window follows, a screen's, saying so.
    assert_eq!(
        listed(&block_output_menu(&devices, None, Some(&own))),
        [
            ("Same as the App".into(), false),
            ("Speakers".into(), false),
            ("TV (Follows the Screen)".into(), true),
        ]
    );
    let speakers = AudioDevice {
        id: "a".into(),
        name: "Speakers".into(),
    };
    assert_eq!(
        listed(&block_output_menu(&devices, Some(&own), Some(&speakers))),
        [
            ("Same as the App".into(), false),
            ("Speakers".into(), false),
            ("TV".into(), true),
        ],
        "its own instead"
    );
}

#[gpui::test]
fn lists_the_devices_with_video_and_checks_the_one_cast_to(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    fake.add("Kitchen", Shows::Sound);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_in_window(&mut cx, |cx| testing::shows(cx, "block-0"));
    // The devices, after the screens.
    let menu = |cx: &mut VisualTestContext| {
        let outputs = TestAppContext::update(cx, MenuState::now);
        listed(&screen_menu(&outputs))
            .into_iter()
            .skip(outputs.screens.len())
            .collect::<Vec<_>>()
    };
    assert_eq!(menu(&mut cx), [("Living Room".into(), false)]);

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.with_active(cx, |view, cx| view.cast_to(Some(tv.clone()), cx))
        })
        .unwrap();
    assert_eq!(menu(&mut cx), [("Living Room".into(), true)]);
}

/// The window with `file` open in it, its media known, and casting
/// that has found a TV and a speaker.
fn open_with_devices(cx: &mut TestAppContext, file: &str) -> VisualTestContext {
    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    fake.add("Living Room", Shows::Video);
    fake.add("Kitchen", Shows::Sound);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture(file)], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        let mut known = false;
        window
            .update(cx, |player_window, _, cx| {
                player_window.with_active(cx, |view, _| known = view.player().is_known())
            })
            .unwrap();
        known
    });
    cx
}

/// What Audio → Block Output Device checks, as the menu bar is now.
fn block_outputs(cx: &mut VisualTestContext) -> Vec<String> {
    TestAppContext::update(cx, |cx| {
        let state = MenuState::now(cx);
        cx.set_global(state);
        let audio = menus(cx).into_iter().find(|menu| menu.name == "Audio");
        let items = audio.expect("an Audio menu").items;
        let outputs = items.into_iter().find_map(|item| match item {
            MenuItem::Submenu(menu) if menu.name == "Block Output Device" => Some(menu),
            _ => None,
        });
        checked(&outputs.expect("Block Output Device"))
    })
}

#[gpui::test]
fn audio_checks_the_output_the_block_in_front_plays_through(cx: &mut TestAppContext) {
    let mut cx = open_with_devices(cx, "clip.mp4");
    let devices = vec![device("desk", "Desk"), device("tv", "TV")];
    cx.update(|_, cx| AudioEngine::set_devices(devices, cx));
    assert_eq!(block_outputs(&mut cx), ["Same as the App"]);
    let pick = Invocation::new("output.set_block_device").with_args(json!({"id": "tv"}));
    TestAppContext::update(&cx, |cx| api::run(pick, cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(block_outputs(&mut cx), ["TV"]);
}

#[gpui::test]
fn audio_checks_the_speakers_the_window_in_front_follows(cx: &mut TestAppContext) {
    let mut cx = open_with_devices(cx, "clip.mp4");
    // A TV whose HDMI output is named after it.
    let tv = u32::from(cx.add_display(gpui::size(gpui::px(1920.), gpui::px(1080.))));
    let name = cx.update(|_, cx| {
        let screen = screens::list(cx).into_iter().find(|d| d.id == tv);
        screen.expect("a screen").name
    });
    let devices = vec![device("desk", "Desk"), device("hdmi", &name)];
    cx.update(|_, cx| AudioEngine::set_devices(devices, cx));
    cx.dispatch_action(crate::api::commands::window::show_on_screen(tv));
    cx.run_until_parked();
    assert_eq!(
        block_outputs(&mut cx),
        [format!("{name} (Follows the Screen)")]
    );

    // Its sound cast to a speaker: as the block's menu says, not those.
    let kitchen = TestAppContext::update(&cx, MenuState::now).speakers[0].clone();
    let window = PlayerWindowHandle::of(cx.windows()[0]).unwrap();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.with_active(cx, |view, cx| view.cast_to(Some(kitchen), cx))
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(block_outputs(&mut cx), ["Same as the App"]);
}

#[gpui::test]
fn lists_the_speakers_for_a_block_with_sound(cx: &mut TestAppContext) {
    let cx = open_with_devices(cx, "clip.mp4");
    let outputs = TestAppContext::update(&cx, MenuState::now);
    let names = |devices: &[Device]| {
        devices
            .iter()
            .map(|device| device.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&outputs.speakers), ["Kitchen"]);
    assert_eq!(names(&outputs.devices), ["Living Room"]);
}

#[gpui::test]
fn lists_no_speakers_for_a_block_without_sound(cx: &mut TestAppContext) {
    let cx = open_with_devices(cx, "clip-ip.mkv");
    let outputs = TestAppContext::update(&cx, MenuState::now);
    assert!(outputs.speakers.is_empty(), "{:?}", outputs.speakers);
    assert_eq!(outputs.devices.len(), 1, "the TV still");
}

/// Every item in `menus`, submenus' too, with its title.
fn every_item(menus: &[Menu]) -> Vec<(String, Box<dyn gpui::Action>, bool)> {
    fn walk(items: &[MenuItem], found: &mut Vec<(String, Box<dyn gpui::Action>, bool)>) {
        for item in items {
            match item {
                MenuItem::Action {
                    name,
                    action,
                    checked,
                    ..
                } => found.push((name.to_string(), action.boxed_clone(), *checked)),
                MenuItem::Submenu(menu) => walk(&menu.items, found),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    for menu in menus {
        walk(&menu.items, &mut found);
    }
    found
}

/// The command an item runs: a recent file's, `app.open` with it, as it
/// opens without ⌘.
fn invocation(action: &dyn gpui::Action) -> api::Invocation {
    if let Some(OpenRecent(file)) = action.as_any().downcast_ref() {
        return api::Invocation::new("app.open").with_args(json!({"urls": [file]}));
    }
    let run = action.as_any().downcast_ref::<Run>();
    run.expect("items run commands").0.clone()
}

#[test]
fn a_menu_leaves_out_a_command_this_system_cant_run() {
    let state = MenuState::default();
    let shown = |id| items(&["", id], &state).len() - 1;
    assert_eq!(shown("app.quit"), 1);
    assert_eq!(shown("cli.install"), usize::from(cfg!(target_os = "macos")));
    assert_eq!(
        shown("block.picture_in_picture.toggle"),
        usize::from(crate::pip::supported())
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a menu names block.playback.play_pausee, which no command is")]
fn a_menu_naming_no_command_fails_in_a_debug_build() {
    items(
        &["block.playback.play_pause", "block.playback.play_pausee"],
        &MenuState::default(),
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a menu names app.qiut, which no command is")]
fn an_item_naming_no_command_fails_in_a_debug_build() {
    item("app.qiut", &MenuState::default());
}

#[test]
fn a_commands_state_is_read_as_it_is_and_none_where_it_has_none() {
    let speakers = AudioDevice {
        id: "speakers".to_owned(),
        name: "Speakers".to_owned(),
    };
    let state = MenuState {
        states: BTreeMap::from([("output.set_device", json!(&speakers))]),
        ..MenuState::default()
    };
    let read: Option<AudioDevice> = state.read("output.set_device");
    assert_eq!(read, Some(speakers));
    let none: Option<AudioDevice> = state.read("output.set_block_device");
    assert_eq!(none, None);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "output.set_device's state isn't as its menu reads it")]
fn a_state_of_another_shape_fails_in_a_debug_build() {
    let state = MenuState {
        states: BTreeMap::from([("output.set_device", json!(3))]),
        ..MenuState::default()
    };
    let _: Option<AudioDevice> = state.read("output.set_device");
}

#[gpui::test]
fn every_item_runs_a_command_titled_as_it_is(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip-chapters.mkv")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        let state = TestAppContext::update(cx, MenuState::now);
        !state.chapters.is_empty()
    });
    let items = TestAppContext::update(&cx, |cx| {
        let state = MenuState::now(cx);
        cx.set_global(state);
        every_item(&menus(cx))
    });

    let mut commands = std::collections::HashSet::new();
    for (name, action, _) in &items {
        let invocation = invocation(&**action);
        let spec = api::find(&invocation.command)
            .unwrap_or_else(|| panic!("{name}: no command {}", invocation.command));
        api::hooks::check_args(spec, &invocation.args)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        if spec.args.is_empty() {
            assert_eq!(name, spec.title, "{}", spec.id);
        }
        commands.insert(spec.id);
    }
    // Each command once, but those with arguments, given each.
    let takes_args = |action: &dyn gpui::Action| {
        let command = invocation(action).command;
        !api::find(&command).unwrap().args.is_empty()
    };
    let plain = items
        .iter()
        .filter(|(_, action, _)| !takes_args(&**action))
        .count();
    let with_args: std::collections::HashSet<_> = items
        .iter()
        .filter(|(_, action, _)| takes_args(&**action))
        .map(|(_, action, _)| invocation(&**action).command)
        .collect();
    assert_eq!(plain + with_args.len(), commands.len(), "one item each");
    for command in [
        "block.playback.go_to_chapter",
        "block.video.set_aspect_ratio",
        "block.video.set_crop",
        "output.set_device",
        "output.set_block_device",
        "window.show_on_screen",
    ] {
        assert!(commands.contains(command), "no item runs {command}");
    }
}

#[gpui::test]
fn checks_what_is_on_and_enables_what_can_run(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let enabled = |command: &str, cx: &mut TestAppContext| {
        TestAppContext::update(cx, |cx| cx.is_menu_action_enabled(&Run::command(command)))
    };
    // As the menu bar was last set.
    let checked = |title: &str, cx: &mut TestAppContext| {
        let items = TestAppContext::update(cx, |cx| {
            assert!(cx.try_global::<MenuState>().is_some(), "the menus are set");
            every_item(&menus(cx))
        });
        items
            .into_iter()
            .find(|(name, _, _)| name == title)
            .is_some_and(|(_, _, checked)| checked)
    };
    // An empty window: nothing to play.
    assert!(!enabled("block.playback.play_pause", &mut cx));
    assert!(!enabled("block.close", &mut cx));
    assert!(enabled("window.open_files", &mut cx));
    assert!(enabled("app.quit", &mut cx));

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| enabled("block.playback.play_pause", cx));
    assert!(enabled("block.close", &mut cx));
    // Where the system has Picture in Picture, macOS 26 and later.
    assert_eq!(
        enabled("block.picture_in_picture.toggle", &mut cx),
        crate::pip::supported()
    );
    let listed = TestAppContext::update(&cx, |cx| {
        let items = every_item(&menus(cx));
        items
            .iter()
            .any(|(name, _, _)| name == "Picture in Picture")
    });
    assert_eq!(listed, crate::pip::supported());

    assert!(!checked("Loop", &mut cx));
    cx.dispatch_action(Run::command("block.playback.loop.toggle"));
    cx.run_until_parked();
    assert!(checked("Loop", &mut cx), "at once");
    assert!(checked("Fit", &mut cx) && !checked("Fill", &mut cx));
    // Its video known, to fill the block with.
    testing::wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                player_window
                    .all_blocks()
                    .iter()
                    .all(|block| block.read(cx).player().has_video())
            })
            .unwrap()
    });
    cx.dispatch_action(video::set_fit(VideoFit::Fill));
    cx.run_until_parked();
    assert!(
        checked("Fill", &mut cx) && !checked("Fit", &mut cx),
        "at once"
    );
    assert!(!checked("Float on Top", &mut cx));
    cx.dispatch_action(Run::command("window.float_on_top.toggle"));
    cx.run_until_parked();
    assert!(checked("Float on Top", &mut cx));
    assert!(!checked("Float on Top While Playing", &mut cx));
    assert!(checked("Show/Hide Notes", &mut cx), "notes show at first");
    cx.dispatch_action(Run::command("block.notes.toggle"));
    cx.run_until_parked();
    assert!(
        !checked("Show/Hide Notes", &mut cx),
        "in the block in front"
    );
    assert!(
        checked("Show/Hide Notes in Window", &mut cx),
        "but not its window"
    );
    cx.dispatch_action(Run::command("app.notes.toggle"));
    cx.run_until_parked();
    assert!(!checked("Show/Hide Notes in Every Window", &mut cx));
    assert!(
        !checked("Show/Hide Notes in Window", &mut cx),
        "nor the window"
    );
}

#[gpui::test]
fn the_menu_bar_is_set_again_only_as_what_it_shows_changes(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    cx.run_until_parked();
    // As the app sets them, outside the windows, which they read.
    let set_again = |cx: &VisualTestContext| TestAppContext::update(cx, set_menus);
    set_again(&cx);
    let set = cx.menus_set();
    set_again(&cx);
    assert_eq!(cx.menus_set(), set, "not again as it is");

    // What they're made of changed, but not what they show.
    TestAppContext::update(&cx, |cx| {
        let mut state = MenuState::now(cx);
        state.states.insert("not.in.the.menus", json!(true));
        show(state, cx);
    });
    assert_eq!(cx.menus_set(), set);

    TestAppContext::update(&cx, |cx| crate::recents::FILES.note("/media/a.mkv", cx));
    cx.run_until_parked();
    assert_eq!(cx.menus_set(), set + 1, "again for a file played");

    // The keys they show bound again.
    TestAppContext::update(&cx, crate::app::keymap::bind_keys);
    assert_eq!(cx.menus_set(), set + 2, "again for the keys");
    set_again(&cx);
    assert_eq!(cx.menus_set(), set + 2);
}

/// Opening a file, running a command, changing Settings and letting the
/// app's clock move on.
fn use_the_app(cx: &mut TestAppContext) -> VisualTestContext {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture("clip-chapters.mkv")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        let state = TestAppContext::update(cx, MenuState::now);
        !state.chapters.is_empty()
    });
    cx.dispatch_action(playback::go_to_chapter(2));
    // A command run by a script, pausing it in that chapter, which it
    // would play out of as the app's clock moves on; the block brought to
    // the front by none, an output connecting and a window closing.
    TestAppContext::update(&cx, |cx| {
        api::run(Invocation::new("block.playback.pause"), cx)
    })
    .unwrap();
    let block = TestAppContext::update(&cx, |cx| all::blocks(cx))[0].entity_id();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.bring_block(block, cx)
        })
        .unwrap();
    TestAppContext::update(&cx, |cx| {
        AudioEngine::set_devices(vec![device("usb", "USB DAC")], cx)
    });
    let other =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    other
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.update(|_, cx| Settings::update(cx, Save::Later, |settings| settings.autoplay ^= true));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    cx
}

#[gpui::test]
fn without_a_menu_bar_the_menus_arent_made(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(MenuBar(false)));
    let mut cx = use_the_app(cx);
    assert_eq!(cx.menus_set(), 0);
    assert!(!cx.update(|_, cx| cx.has_global::<MenuState>()));
}

#[gpui::test]
fn with_a_menu_bar_the_menus_follow_the_app(cx: &mut TestAppContext) {
    let mut cx = use_the_app(cx);
    assert!(cx.menus_set() > 0);
    let shown = cx.update(|_, cx| {
        cx.global::<MenuState>()
            .state("block.playback.go_to_chapter")
            .clone()
    });
    assert_eq!(shown, json!(2));
}

/// A window with two blocks playing clip.mp4, the first in front, each
/// knowing all its file holds, clip.srt beside it too, and with what's
/// due decoded: so all they say of their file has been told.
fn two_blocks(
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, VisualTestContext, [Entity<Block>; 2]) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            let files = ["clip.mp4", "clip.mp4"].map(testing::fixture);
            player_window.open_paths(files.into(), cx)
        })
        .unwrap();
    testing::wait_in_window(&mut cx, |cx| testing::shows(cx, "block-1"));
    let blocks = TestAppContext::update(&cx, |cx| all::blocks(cx));
    let Ok(blocks) = <[_; 2]>::try_from(blocks) else {
        panic!("two blocks");
    };
    testing::wait_until(&mut cx, |cx| {
        (blocks.iter()).all(|block| block.read_with(cx, |block, _| all_known(block.player())))
    });
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.bring_block(blocks[0].entity_id(), cx)
        })
        .unwrap();
    testing::wait_until_caught_up(&mut cx, testing::STEP);
    (window, cx, blocks)
}

/// The speed the menus show the block in front at.
fn speed_shown(cx: &mut VisualTestContext) -> Value {
    cx.run_until_parked();
    cx.update(|_, cx| {
        cx.global::<MenuState>()
            .state("block.playback.set_speed")
            .clone()
    })
}

/// A command run from a script or the palette, as from a key or the
/// menus, shows in the menus at once, not a second later: they hear of
/// each command done, however it ran. A query, which changes nothing,
/// has them look at nothing again.
#[gpui::test]
fn the_menus_follow_a_command_however_it_ran_at_once(cx: &mut TestAppContext) {
    let (_, mut cx, _) = two_blocks(cx);
    assert_eq!(speed_shown(&mut cx), json!(1.0));

    TestAppContext::update(&cx, |cx| {
        api::run(Invocation::new("block.playback.faster"), cx)
    })
    .unwrap();
    assert_eq!(speed_shown(&mut cx), json!(1.25), "run by a script");

    let looked = cx.update(|_, cx| cx.default_global::<Looked>().0);
    TestAppContext::update(&cx, |cx| api::run(Invocation::new("app.inspect"), cx)).unwrap();
    cx.run_until_parked();
    let after = cx.update(|_, cx| cx.default_global::<Looked>().0);
    assert_eq!(after, looked, "not again for a query");
}

/// A block brought to the front by no command, as one dropped or picked
/// by the mouse is, has the menus show it at once; and however many
/// things tell them of a change in one go, a command done, its window and
/// an output connecting, they look again once.
#[gpui::test]
fn the_menus_follow_a_window_changed_by_no_command_at_once_looking_once(cx: &mut TestAppContext) {
    let (window, mut cx, [_, second]) = two_blocks(cx);
    TestAppContext::update(&cx, |cx| {
        api::run(Invocation::new("block.playback.faster"), cx)
    })
    .unwrap();
    assert_eq!(speed_shown(&mut cx), json!(1.25));

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.bring_block(second.entity_id(), cx)
        })
        .unwrap();
    assert_eq!(speed_shown(&mut cx), json!(1.0), "the other block's");

    let looked = cx.update(|_, cx| cx.default_global::<Looked>().0);
    TestAppContext::update(&cx, |cx| {
        api::run(Invocation::new("block.focus.next"), cx).unwrap();
        AudioEngine::set_devices(vec![device("usb", "USB DAC")], cx);
    });
    assert_eq!(speed_shown(&mut cx), json!(1.25), "the first's again");
    let after = cx.update(|_, cx| cx.default_global::<Looked>().0);
    assert_eq!(after - looked, 1, "once for it all");
}

/// An output connecting is listed in the Audio menu at once, the menu bar
/// set again; listed again as it was, it isn't.
#[gpui::test]
fn the_audio_menu_lists_an_output_as_soon_as_it_connects(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.run_until_parked();
    let outputs = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|_, cx| cx.global::<MenuState>().outputs.clone())
    };
    let set = cx.menus_set();

    let dac = vec![device("usb", "USB DAC")];
    TestAppContext::update(&cx, |cx| AudioEngine::set_devices(dac.clone(), cx));
    assert_eq!(outputs(&mut cx), dac);
    assert_eq!(cx.menus_set(), set + 1);

    TestAppContext::update(&cx, |cx| AudioEngine::set_devices(dac.clone(), cx));
    assert_eq!(outputs(&mut cx), dac);
    assert_eq!(cx.menus_set(), set + 1, "not again as it was");
}

/// What the menus show, as they were last set.
fn menus_shown(cx: &mut VisualTestContext) -> MenuState {
    cx.run_until_parked();
    cx.update(|_, cx| cx.try_global::<MenuState>().cloned().unwrap_or_default())
}

/// How often the menus have looked at what they show.
fn looks(cx: &mut VisualTestContext) -> usize {
    cx.run_until_parked();
    cx.update(|_, cx| cx.default_global::<Looked>().0)
}

/// Whether `player` knows all its file holds: its streams, and the
/// subtitle files beside it, looked for apart from what it decodes, and
/// so maybe found after its first frames.
fn all_known(player: &Player) -> bool {
    player.is_known() && player.subtitles_settled()
}

/// Whether the player of the block in front in `window` `is` so.
fn front_is(
    window: PlayerWindowHandle,
    is: impl Fn(&Player) -> bool,
    cx: &mut TestAppContext,
) -> bool {
    let mut so = false;
    window
        .update(cx, |player_window, _, cx| {
            player_window.with_active(cx, |block, _| so = is(block.player()))
        })
        .unwrap();
    so
}

/// Whether the block in front in `window` knows all its file holds.
fn known(window: PlayerWindowHandle, cx: &mut TestAppContext) -> bool {
    front_is(window, all_known, cx)
}

/// `file` open in `window`, all it holds known.
fn open_known(window: PlayerWindowHandle, file: &str, cx: &mut VisualTestContext) {
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(vec![testing::fixture(file)], cx)
        })
        .unwrap();
    testing::wait_until(cx, |cx| known(window, cx));
}

/// Left alone, the app has the menus look at nothing, however long it
/// waits: they look only when told of a change.
#[gpui::test]
fn the_menus_of_an_app_left_alone_look_at_nothing(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let looked = looks(&mut cx);
    cx.executor().advance_clock(Duration::from_secs(10));
    assert_eq!(looks(&mut cx), looked);
}

/// A file's chapters and tracks show in the menus as soon as its block
/// ticks once it has opened, with no command and no wait.
#[gpui::test]
fn the_menus_show_a_file_s_chapters_and_tracks_as_it_opens(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open_known(window, "clip-chapters.mkv", &mut cx);
    testing::tick(window, &mut cx);
    let shown = menus_shown(&mut cx);
    assert_eq!(shown.chapters.len(), 3, "{:?}", shown.chapters);
    assert_eq!(shown.tracks[0].len(), 1, "its video");
    assert!(shown.pictured);
}

/// A subtitle file beside a file, found after the block shows it, as on a
/// share slow to answer, is listed in the menus as soon as the block
/// ticks, with no command. Till it's found, they look at nothing, however
/// often the block ticks.
#[gpui::test]
fn the_menus_list_a_subtitle_file_found_beside_a_file_after_it_shows(cx: &mut TestAppContext) {
    let srt = std::fs::read(testing::fixture("clip.srt")).unwrap();
    let clip = in_own_folder(
        &testing::fixture("clip.mp4"),
        "menus-found-late",
        &[("clip.srt", srt)],
    );
    let held = held_open(clip.with_file_name("clip.srt"));
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![clip], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| front_is(window, Player::is_known, cx));
    // Started, and ticked as it started, so its record has nothing left to
    // tell but the subtitle file.
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    held.wait_reached(1);
    let subtitles = |cx: &mut VisualTestContext| menus_shown(cx).tracks[2].clone();
    assert_eq!(subtitles(&mut cx), Vec::<String>::new(), "none found yet");
    let looked = looks(&mut cx);
    for _ in 0..3 {
        testing::tick(window, &mut cx);
    }
    assert_eq!(looks(&mut cx), looked, "not while it's looked for");

    held.open();
    testing::wait_until(&mut cx, |cx| known(window, cx));
    testing::tick(window, &mut cx);
    assert_eq!(subtitles(&mut cx).len(), 1, "clip.srt");
}

/// A block playing into another chapter has Playback → Chapters check it
/// at once, with no command; playing on in a chapter, the menus look at
/// nothing.
#[gpui::test]
fn the_menus_follow_a_block_playing_into_another_chapter(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open_known(window, "clip-chapters.mkv", &mut cx);
    // Its first chapter ends at 0.8 s.
    let chapter = |cx: &mut VisualTestContext| {
        (menus_shown(cx).state("block.playback.go_to_chapter")).clone()
    };
    // Started too, and ticked as it started, so its record tells nothing
    // more as it plays on in the chapter.
    assert!(testing::play_until(&mut cx, |cx| {
        chapter(cx) == json!(1) && testing::tick_and_check_started(window, 1, cx)
    }));

    let looked = looks(&mut cx);
    testing::play_on(&mut cx, 2);
    assert_eq!(looks(&mut cx), looked, "not as it plays on in it");
    assert!(
        testing::play_until(&mut cx, |cx| chapter(cx) == json!(2)),
        "into the next"
    );
}

/// The app's clock moved on a cast poll at a time, as casting has it,
/// until `done`.
fn cast_until(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    loop {
        let seen = testing::changes();
        testing::step_clock(cx, crate::block::CAST_POLL);
        if done(cx) {
            return;
        }
        testing::wait_for_change(seen);
    }
}

/// A cast that ends with no command, its device gone, has the menus check
/// no device at once; and so does one that can't start, its device gone
/// before it could.
#[gpui::test]
fn the_menus_follow_a_cast_that_ends_by_itself(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    open_known(window, "clip.mp4", &mut cx);
    let cast = |cx: &mut VisualTestContext| {
        let to = Invocation::new("cast.to").with_args(json!({"device": tv.id}));
        TestAppContext::update(cx, |cx| api::run(to, cx)).unwrap();
    };
    let casts = |cx: &mut VisualTestContext| {
        let mut casting = None;
        window
            .update(cx, |player_window, _, cx| {
                player_window.with_active(cx, |block, _| casting = block.casting().cloned())
            })
            .unwrap();
        casting
    };

    cast(&mut cx);
    assert_eq!(menus_shown(&mut cx).casting.as_ref(), Some(&tv));
    let screen = fake.screen(&tv);
    cast_until(&mut cx, |_| !screen.lock().calls.is_empty());
    fake.remove(&tv);
    cast_until(&mut cx, |cx| casts(cx).is_none());
    assert_eq!(menus_shown(&mut cx).casting, None, "its device gone");

    // Still listed, as nothing looked again for devices.
    cast(&mut cx);
    cast_until(&mut cx, |cx| casts(cx).is_none());
    assert_eq!(menus_shown(&mut cx).casting, None, "it couldn't start");
}

/// Another window brought to the front with no command, as a click on it
/// does, has the menus show it and its block at once; the one in front
/// brought to the front again, they aren't set again.
#[gpui::test]
fn the_menus_follow_a_window_brought_to_the_front(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    open_known(first, "clip-chapters.mkv", &mut cx);
    testing::tick(first, &mut cx);
    let second =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    let to_front = |window: PlayerWindowHandle, cx: &mut VisualTestContext| {
        window
            .update(cx, |_, window, _| window.activate_window())
            .unwrap();
        let shown = menus_shown(cx);
        (shown.state("window.move").clone(), shown.chapters.len())
    };

    assert_eq!(to_front(second, &mut cx), (json!(2), 0), "the empty one");
    assert_eq!(to_front(first, &mut cx), (json!(1), 3));
    let set = cx.menus_set();
    assert_eq!(to_front(first, &mut cx), (json!(1), 3));
    assert_eq!(cx.menus_set(), set, "not again");
}

/// The window in front put full screen on another screen with no command,
/// as the system can, has Video → Output Device check that screen and
/// View → Full Screen checked at once, and out of full screen, not.
/// Resized on its screen, the menus look at nothing.
#[gpui::test]
fn the_menus_follow_the_window_in_front_to_another_screen_and_full_screen(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let tv = u32::from(cx.add_display(gpui::size(gpui::px(1920.), gpui::px(1080.))));
    let shown = |cx: &mut VisualTestContext| {
        let shown = menus_shown(cx);
        (
            shown.front,
            shown.state("window.full_screen.toggle").clone(),
        )
    };
    let (here, _) = shown(&mut cx);
    assert_ne!(here, Some(tv));

    let looked = looks(&mut cx);
    cx.simulate_resize(gpui::size(gpui::px(700.), gpui::px(500.)));
    assert_eq!(looks(&mut cx), looked, "not as it's resized");

    cx.update(|window, cx| screens::full_screen_on(window, tv, cx));
    assert_eq!(shown(&mut cx), (Some(tv), json!(true)));
    // Out of full screen, its size given back, as macOS has it.
    cx.update(|window, _| window.toggle_fullscreen());
    cx.simulate_resize(WINDOW_SIZE);
    assert_eq!(shown(&mut cx), (Some(tv), json!(false)));
}
