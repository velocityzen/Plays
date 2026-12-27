//! Go to… (⌘P): what it lists, finding a place, and where Return goes.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use gpui::{Modifiers, Pixels, TestAppContext, VisualTestContext, px};
use serde_json::json;

use super::Kind;
use crate::api::{self, Invocation, Source, Target};
use crate::files;
use crate::palette::lookup::tests::{Told, listed, listed_window, window};
use crate::palette::palette::Palette;
use crate::palette::palette_view::tests::{
    aimed_at, clear, open, open_palette, painted, painted_in, palette, press_and_wait, ran, read,
    type_in,
};
use crate::palette::{GO_TO, search};
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::recents;
use crate::settings::{Save, Settings, SeveralFiles};
use crate::testing::{self, fixture, press, shows, wait_until};
use ui::theme::controls;
use ui::theme::layout::WINDOW_SIZE;

/// Open Go to… over the window in front with its keys.
fn open_go_to(cx: &mut VisualTestContext) {
    press(cx, "secondary-p");
    cx.run_until_parked();
}

/// What it lists, by kind and name.
fn places(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<(Kind, String)> {
    read(window, cx, Palette::places_listed)
}

/// The names of the places of `kind` in `listed`.
fn of(listed: &[(Kind, String)], kind: Kind) -> Vec<&str> {
    listed
        .iter()
        .filter(|(listed, _)| *listed == kind)
        .map(|(_, name)| name.as_str())
        .collect()
}

/// The file `window`'s front block plays.
fn front_file(window: PlayerWindowHandle, cx: &VisualTestContext) -> Option<String> {
    window
        .read_with(cx, |player_window, cx| {
            let player = player_window.active_player()?;
            Some(files::name(player.read(cx).file()?))
        })
        .unwrap()
}

/// Run what's ready, as `window`'s front block looks through its folder.
fn wait_for_folder(window: PlayerWindowHandle, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let looked = window
        .read_with(cx, |player_window, cx| {
            player_window
                .active_player()
                .is_some_and(|player| player.read(cx).knows_neighbors())
        })
        .unwrap();
    assert!(looked, "its folder is looked through");
}

/// A second window, labeled `label`, behind the first, and its target.
fn second_window(label: &str, cx: &mut VisualTestContext) -> (PlayerWindowHandle, Target) {
    let second =
        TestAppContext::update(cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    let id = second
        .read_with(cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    let target = Target {
        window: Some(id),
        block: None,
    };
    let mut rename = Invocation::new("window.rename").with_args(json!({"label": label}));
    rename.target = target.clone();
    TestAppContext::update(cx, |cx| api::run(rename, cx)).unwrap();
    cx.run_until_parked();
    (second, target)
}

#[gpui::test]
fn its_keys_list_the_windows_their_blocks_the_files_in_the_folder_and_those_played(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"]);
    let (stage, _) = second_window("Stage", &mut cx);
    // In front in its window, but not in this one.
    stage
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("tone.m4a")], cx)
        })
        .unwrap();
    wait_until(&mut cx, |cx| {
        stage
            .read_with(cx, |player_window, _| player_window.all_blocks().len() == 1)
            .unwrap()
    });
    wait_for_folder(window, &mut cx);
    let front = front_file(window, &cx).unwrap();

    open_go_to(&mut cx);
    assert!(shows(&mut cx, "palette"));
    assert!(!read(window, &cx, Palette::lists_commands));
    let listed = places(window, &cx);
    assert_eq!(of(&listed, Kind::Window), ["Window 1", "Stage"]);
    assert_eq!(
        of(&listed, Kind::Block),
        ["clip.mp4", "clip-subs.mkv", "tone.m4a"]
    );
    let folder = of(&listed, Kind::InFolder);
    for file in ["clip.mp4", "clip-opus.mkv", "tone.m4a"] {
        assert!(folder.contains(&file), "{file} in {folder:?}");
    }
    assert!(!folder.contains(&"clip.srt"), "media files only");
    assert!(folder.is_sorted(), "by name");
    assert_eq!(
        of(&listed, Kind::Recent),
        ["tone.m4a", "clip-subs.mkv", "clip.mp4"],
        "the latest first"
    );
    let order = [Kind::Window, Kind::Block, Kind::InFolder, Kind::Recent];
    let kinds: Vec<usize> = listed
        .iter()
        .map(|(kind, _)| order.iter().position(|other| other == kind).unwrap())
        .collect();
    assert!(
        kinds.is_sorted(),
        "windows, blocks, the folder, then lately"
    );
    let headings: Vec<String> = read(window, &cx, Palette::sections)
        .into_iter()
        .map(|(heading, _)| heading)
        .collect();
    assert_eq!(headings, ["Windows", "Blocks", "In Folder", "Recent"]);
    assert!(painted(&mut cx, "Go"), "Return goes there");
    assert_eq!(
        read(window, &cx, Palette::current),
        ["Window 1".to_owned(), front.clone(), front.clone()],
        "this window, its block in front, and the file it plays"
    );

    // What a window has; where a block is, there being two windows; and a
    // file's folder.
    let picked = |typed: &str, cx: &mut VisualTestContext| {
        type_in(cx, typed);
        let (_, name, detail) = read(window, cx, Palette::picked_place).unwrap();
        clear(cx);
        (name, detail)
    };
    let detail = |text: &str| Some(text.to_owned());
    assert_eq!(picked("window 1", &mut cx).1, detail("2 files"));
    assert_eq!(picked("window stage", &mut cx).1, detail("1 file"));
    assert_eq!(picked("block clip.mp4", &mut cx).1, detail("Window 1"));
    assert_eq!(
        picked("block tone", &mut cx),
        ("tone.m4a".to_owned(), detail("Stage"))
    );
    type_in(&mut cx, "recent clip.mp4");
    let (kind, _, folder) = read(window, &cx, Palette::picked_place).unwrap();
    assert_eq!(kind, Kind::Recent);
    let fixtures = files::shown(fixture("clip.mp4").parent().unwrap());
    assert_eq!(folder, Some(fixtures));

    press_and_wait(&mut cx, "escape");
    assert!(palette(window, &cx).is_none(), "Escape closes it");
}

#[gpui::test]
fn typing_finds_places_by_name_kind_or_where_they_are(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"]);
    second_window("Stage", &mut cx);
    wait_for_folder(window, &mut cx);
    open_go_to(&mut cx);

    type_in(&mut cx, "subs");
    let subs = "clip-subs.mkv".to_owned();
    // The other file played lately is found by its folder too, where that
    // has the letters apart, as wherever this is checked out may.
    let fixtures = files::shown(fixture("clip.mp4").parent().unwrap());
    let by_folder = search::find("subs", &fixtures).map(|_| (Kind::Recent, "clip.mp4".to_owned()));
    let mut found = places(window, &cx);
    found.sort_by_key(|(kind, name)| (*kind as u8, name.clone()));
    let named: Vec<_> = [
        (Kind::Block, subs.clone()),
        (Kind::InFolder, subs.clone()),
        (Kind::Recent, subs.clone()),
    ]
    .into_iter()
    .chain(by_folder.clone())
    .collect();
    assert_eq!(found, named, "by name");
    clear(&mut cx);
    type_in(&mut cx, "recent subs");
    let recent: Vec<_> = std::iter::once((Kind::Recent, subs))
        .chain(by_folder)
        .collect();
    assert_eq!(places(window, &cx), recent, "and kind");
    clear(&mut cx);
    type_in(&mut cx, "stg");
    assert_eq!(
        places(window, &cx).first(),
        Some(&(Kind::Window, "Stage".to_owned())),
        "letters apart"
    );
    clear(&mut cx);
    type_in(&mut cx, "fixtures");
    let by_folder = places(window, &cx);
    assert!(!by_folder.is_empty());
    assert!(
        by_folder.iter().all(|(kind, _)| *kind == Kind::Recent),
        "by their folder: {by_folder:?}"
    );
    clear(&mut cx);
    type_in(&mut cx, "clip.mp4");
    let found = places(window, &cx);
    let in_folder = of(&found, Kind::InFolder);
    // By name, clip-one-key.mp4 and the folder's other clip-….mp4 files
    // would come before it.
    assert_eq!(
        in_folder.first(),
        Some(&"clip.mp4"),
        "best first, not by name: {in_folder:?}"
    );
    assert!(
        in_folder.contains(&"clip-one-key.mp4"),
        "then the rest: {in_folder:?}"
    );
    clear(&mut cx);
    type_in(&mut cx, "nowhere at all");
    assert!(places(window, &cx).is_empty());
    assert!(shows(&mut cx, "palette-empty"));
}

#[gpui::test]
fn return_goes_to_a_block_or_window_plays_a_file_in_the_folder_or_opens_one_played(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"]);
    let (_, stage) = second_window("Stage", &mut cx);
    wait_for_folder(window, &mut cx);
    let here = aimed_at(window, &cx);
    cx.update(|_, cx| api::hooks::record(cx));
    let palette_ran = |command: &str, args: serde_json::Value, target: Target| {
        let mut invocation = Invocation::new(command)
            .with_args(args)
            .from(Source::Palette);
        invocation.target = target;
        invocation
    };

    // The block not in front.
    let front = front_file(window, &cx).unwrap();
    let other = if front == "clip.mp4" {
        "clip-subs.mkv"
    } else {
        "clip.mp4"
    };
    let other_id = window
        .read_with(&cx, |player_window, cx| {
            player_window
                .all_blocks()
                .into_iter()
                .find(|player| player.read(cx).file().map(files::name).as_deref() == Some(other))
                .map(|player| player.read(cx).id().to_string())
        })
        .unwrap()
        .unwrap();
    open_go_to(&mut cx);
    type_in(&mut cx, &format!("block {other}"));
    press_and_wait(&mut cx, "enter");
    assert!(palette(window, &cx).is_none(), "it closes");
    let block = Target {
        block: Some(other_id),
        ..here.clone()
    };
    assert_eq!(
        ran(&mut cx),
        [palette_ran("block.focus", json!(null), block)]
    );
    assert_eq!(front_file(window, &cx).as_deref(), Some(other), "in front");

    // A file in its folder, in its place.
    wait_for_folder(window, &mut cx);
    open_go_to(&mut cx);
    type_in(&mut cx, "folder opus");
    press_and_wait(&mut cx, "enter");
    let opus = fixture("clip-opus.mkv");
    assert_eq!(
        ran(&mut cx),
        [palette_ran(
            "block.playback.play_file",
            json!({"path": opus}),
            here.clone()
        )]
    );
    assert_eq!(front_file(window, &cx).as_deref(), Some("clip-opus.mkv"));
    let blocks = |cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks().len())
            .unwrap()
    };
    assert_eq!(blocks(&cx), 2, "none added");

    // One played lately, in a block of its own.
    open_go_to(&mut cx);
    type_in(&mut cx, "recent clip.mp4");
    press_and_wait(&mut cx, "enter");
    let mp4 = fixture("clip.mp4");
    assert_eq!(
        ran(&mut cx),
        [palette_ran(
            "app.open",
            json!({"urls": [mp4]}),
            here.clone()
        )]
    );
    wait_until(&mut cx, |cx| {
        let cx = VisualTestContext::from_window(window.into(), cx);
        blocks(&cx) == 3
    });

    // Another window.
    open_go_to(&mut cx);
    type_in(&mut cx, "window stage");
    press_and_wait(&mut cx, "enter");
    assert_eq!(
        ran(&mut cx),
        [palette_ran("window.focus", json!(null), stage)]
    );
}

#[gpui::test]
fn command_return_or_click_adds_a_recent_file_to_this_window_whatever_settings_say(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| s.several_files = SeveralFiles::Windows);
    });
    open(window, &mut cx, &["clip.mp4"]);
    let ip = fixture("clip-ip.mkv");
    cx.update(|_, cx| recents::FILES.note(&ip.to_string_lossy(), cx));
    let here = aimed_at(window, &cx);
    cx.update(|_, cx| api::hooks::record(cx));
    let palette_ran = |command: &str, args: serde_json::Value| {
        let mut invocation = Invocation::new(command)
            .with_args(args)
            .from(Source::Palette);
        invocation.target = here.clone();
        invocation
    };
    let blocks = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks().len())
            .unwrap()
    };
    let windows = |cx: &TestAppContext| {
        cx.windows()
            .into_iter()
            .filter_map(PlayerWindowHandle::of)
            .count()
    };
    let added = json!({"urls": [ip], "several_files": "together", "new_window": false});

    // Clicked with ⌘.
    open_go_to(&mut cx);
    type_in(&mut cx, "recent clip-ip");
    let row = testing::find(&mut cx, "palette-place-clip-ip.mkv");
    cx.simulate_click(row.center(), Modifiers::secondary_key());
    cx.run_until_parked();
    assert!(palette(window, &cx).is_none(), "it closes");
    assert_eq!(ran(&mut cx), [palette_ran("app.open", added.clone())]);
    wait_until(&mut cx, |cx| blocks(cx) == 2);
    assert_eq!(windows(&cx), 1);

    // ⌘Return, which the footer says.
    open_go_to(&mut cx);
    type_in(&mut cx, "recent clip-ip");
    assert!(shows(&mut cx, "palette-add"));
    press_and_wait(&mut cx, "secondary-enter");
    assert_eq!(ran(&mut cx), [palette_ran("app.open", added.clone())]);
    wait_until(&mut cx, |cx| blocks(cx) == 3);
    assert_eq!(windows(&cx), 1);

    // Or that clicked.
    open_go_to(&mut cx);
    type_in(&mut cx, "recent clip-ip");
    testing::click(&mut cx, "palette-add");
    cx.run_until_parked();
    assert_eq!(ran(&mut cx), [palette_ran("app.open", added)]);
    wait_until(&mut cx, |cx| blocks(cx) == 4);
    assert_eq!(windows(&cx), 1);

    // A click alone opens it as Settings say: in a window of its own.
    open_go_to(&mut cx);
    type_in(&mut cx, "recent clip-ip");
    testing::click(&mut cx, "palette-place-clip-ip.mkv");
    cx.run_until_parked();
    assert_eq!(
        ran(&mut cx),
        [palette_ran("app.open", json!({"urls": [ip]}))]
    );
    wait_until(&mut cx, |cx| windows(cx) == 2);
    assert_eq!(blocks(&cx), 4);

    // Anywhere else, ⌘ goes where a click does, and the footer says no more.
    open_go_to(&mut cx);
    let name = of(&places(window, &cx), Kind::Window)[0].to_owned();
    type_in(&mut cx, &format!("window {name}"));
    assert!(!shows(&mut cx, "palette-add"));
    press_and_wait(&mut cx, "secondary-enter");
    assert!(palette(window, &cx).is_some(), "⌘Return does nothing there");
    let row = testing::find(
        &mut cx,
        Box::leak(format!("palette-place-{name}").into_boxed_str()),
    );
    cx.simulate_click(row.center(), Modifiers::secondary_key());
    cx.run_until_parked();
    assert_eq!(ran(&mut cx), [palette_ran("window.focus", json!(null))]);
}

#[gpui::test]
fn command_click_or_return_adds_a_file_in_the_folder_to_this_window_a_click_plays_it_instead(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"]);
    wait_for_folder(window, &mut cx);
    let here = aimed_at(window, &cx);
    cx.update(|_, cx| api::hooks::record(cx));
    let palette_ran = |command: &str, args: serde_json::Value| {
        let mut invocation = Invocation::new(command)
            .with_args(args)
            .from(Source::Palette);
        invocation.target = here.clone();
        invocation
    };
    let playing = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, cx| {
                let mut playing: Vec<String> = player_window
                    .all_blocks()
                    .iter()
                    .filter_map(|player| player.read(cx).file().map(files::name))
                    .collect();
                playing.sort();
                playing
            })
            .unwrap()
    };
    let added =
        |file: &Path| json!({"urls": [file], "several_files": "together", "new_window": false});

    // Pointed at, ⌘ held, then clicked, as by hand.
    open_go_to(&mut cx);
    type_in(&mut cx, "folder opus");
    assert!(shows(&mut cx, "palette-add"), "the footer says ⌘ adds it");
    let row = testing::find(&mut cx, "palette-place-clip-opus.mkv");
    cx.simulate_mouse_move(row.center(), None, Modifiers::none());
    cx.simulate_modifiers_change(Modifiers::secondary_key());
    cx.simulate_click(row.center(), Modifiers::secondary_key());
    cx.simulate_modifiers_change(Modifiers::none());
    cx.run_until_parked();
    assert!(palette(window, &cx).is_none(), "it closes");
    let opus = fixture("clip-opus.mkv");
    assert_eq!(ran(&mut cx), [palette_ran("app.open", added(&opus))]);
    wait_until(&mut cx, |cx| playing(cx) == ["clip-opus.mkv", "clip.mp4"]);

    // ⌘Return.
    wait_for_folder(window, &mut cx);
    open_go_to(&mut cx);
    type_in(&mut cx, "folder subs");
    press_and_wait(&mut cx, "secondary-enter");
    let subs = fixture("clip-subs.mkv");
    assert_eq!(ran(&mut cx), [palette_ran("app.open", added(&subs))]);
    wait_until(&mut cx, |cx| playing(cx).len() == 3);

    // A click alone plays it in the block in front instead, adding none.
    let front = front_file(window, &cx).unwrap();
    wait_for_folder(window, &mut cx);
    open_go_to(&mut cx);
    type_in(&mut cx, "folder ip");
    testing::click(&mut cx, "palette-place-clip-ip.mkv");
    cx.run_until_parked();
    let ip = fixture("clip-ip.mkv");
    assert_eq!(
        ran(&mut cx),
        [palette_ran("block.playback.play_file", json!({"path": ip}))]
    );
    wait_until(&mut cx, |cx| {
        let front = window.read_with(cx, |player_window, cx| {
            let player = player_window.active_player()?;
            Some(files::name(player.read(cx).file()?))
        });
        front.unwrap().as_deref() == Some("clip-ip.mkv")
    });
    assert_eq!(playing(&cx).len(), 3, "no block added");
    assert!(!playing(&cx).contains(&front), "{front} no longer plays");
}

#[gpui::test]
fn it_and_the_command_palette_take_each_others_place(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"]);
    open_palette(&mut cx);
    assert!(read(window, &cx, Palette::lists_commands));
    type_in(&mut cx, "go to…");
    assert_eq!(read(window, &cx, Palette::picked).as_deref(), Some(GO_TO));
    press_and_wait(&mut cx, "enter");
    assert!(
        !read(window, &cx, Palette::lists_commands),
        "the palette runs it"
    );

    type_in(&mut cx, "block");
    assert_eq!(
        read(window, &cx, Palette::picked_place),
        Some((Kind::Block, "clip.mp4".to_owned(), None)),
        "a window alone isn't said"
    );
    open_go_to(&mut cx);
    assert_eq!(
        places(window, &cx),
        [(Kind::Block, "clip.mp4".to_owned())],
        "⌘P again keeps it, with what's typed"
    );
    open_palette(&mut cx);
    assert!(
        read(window, &cx, Palette::lists_commands),
        "⇧⌘P puts the command palette in its place"
    );
    open_go_to(&mut cx);
    assert!(!read(window, &cx, Palette::lists_commands), "and back");
}

#[gpui::test]
fn clear_by_recent_forgets_the_files_played_and_keeps_it_open(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"]);
    open_go_to(&mut cx);
    assert_eq!(
        of(&places(window, &cx), Kind::Recent),
        ["clip-subs.mkv", "clip.mp4"]
    );
    // Up from the first row goes round to the last, and up to its heading.
    for _ in 0..3 {
        if shows(&mut cx, "palette-heading-Recent") {
            break;
        }
        press_and_wait(&mut cx, "up");
    }
    let heading = testing::find(&mut cx, "palette-heading-Recent");
    let button = testing::find(&mut cx, "palette-clear-recent");
    assert!(
        button.left() > heading.center().x,
        "on the right of its heading"
    );
    assert_eq!(
        button.right(),
        heading.right(),
        "its pill ends where a row does"
    );
    assert_eq!(button.size.height, controls::HEIGHT[0], "a small button");
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
    let title = painted_in(&mut cx, "Recent", "palette-heading-Recent".into());
    let label = painted_in(&mut cx, "Clear", "palette-clear-recent".into());
    assert!(
        near(label.center().y, title.center().y),
        "its label in line with the heading's: {label:?}, {title:?}"
    );
    assert!(
        near(heading.bottom() - title.bottom(), px(4.)),
        "the heading where the others are, its pill taking no room: {title:?} in {heading:?}"
    );

    testing::click(&mut cx, "palette-clear-recent");
    cx.run_until_parked();
    assert!(cx.update(|_, cx| recents::FILES.list(cx)).is_empty());
    assert!(palette(window, &cx).is_some(), "it stays open");
    let listed = places(window, &cx);
    assert!(of(&listed, Kind::Recent).is_empty());
    assert_eq!(of(&listed, Kind::Block), ["clip.mp4", "clip-subs.mkv"]);
    assert!(!shows(&mut cx, "palette-heading-Recent"));
    assert!(!shows(&mut cx, "palette-clear-recent"));

    // The commands run lately are the command palette's to keep.
    cx.update(|_, cx| recents::COMMANDS.note("app.about", cx));
    open_palette(&mut cx);
    assert!(shows(&mut cx, "palette-heading-Recent"));
    assert!(!shows(&mut cx, "palette-clear-recent"));
}

#[gpui::test]
fn files_opened_or_played_in_place_are_noted_once_the_latest_first(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let noted = |cx: &mut VisualTestContext| cx.update(|_, cx| recents::FILES.list(cx));
    let path = |file: &str| fixture(file).to_string_lossy().into_owned();
    // Another block with `file`, and wait until there are `blocks`.
    let add = |cx: &mut VisualTestContext, file: &str, blocks: usize| {
        window
            .update(cx, |player_window, _, cx| {
                player_window.open_paths(vec![fixture(file)], cx)
            })
            .unwrap();
        wait_until(cx, |cx| {
            window
                .read_with(cx, |player_window, _| {
                    player_window.all_blocks().len() == blocks
                })
                .unwrap()
        });
    };
    add(&mut cx, "clip-subs.mkv", 1);
    assert_eq!(noted(&mut cx), [path("clip-subs.mkv")]);
    add(&mut cx, "clip.mp4", 2);
    add(&mut cx, "clip-subs.mkv", 3);
    assert_eq!(
        noted(&mut cx),
        [path("clip-subs.mkv"), path("clip.mp4")],
        "once each, the latest first"
    );

    // The next file in clip.mp4's folder, in its place.
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[1].clone()
        })
        .unwrap();
    wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.knows_neighbors())
    });
    let name = block.read_with(&cx, |view, _| view.id().to_string());
    let next = Invocation::new("block.playback.next_file").on_block(name);
    TestAppContext::update(&cx, |cx| api::run(next, cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(
        noted(&mut cx),
        [path("tone.m4a"), path("clip-subs.mkv"), path("clip.mp4")]
    );
}

#[test]
fn places_are_the_windows_their_blocks_the_files_in_the_folder_and_those_played() {
    let windows = json!([
        listed_window("w1", None, "Clip", 1, true, 2),
        listed_window("w2", Some("Movies"), "Movies", 2, false, 0),
    ]);
    let blocks = json!([
        listed("b1", None, "Clip", 1, 1, true),
        listed("b2", Some("Mine"), "Other", 2, 2, false),
    ]);
    let mut told =
        Told::default()
            .query("window.ls", None, windows)
            .query("block.ls", Some("w1"), blocks);
    told.folder = (
        vec![PathBuf::from("/m/a.mkv"), PathBuf::from("/m/b.mkv")],
        Some(PathBuf::from("/m/b.mkv")),
    );
    told.recent = vec!["/r/c.mkv".to_owned()];
    let here = window("w1");
    let places = super::places(&here, &mut told);
    let listed: Vec<(Kind, &str, Option<&str>, bool)> = places
        .iter()
        .map(|place| {
            let detail = place.detail.as_deref();
            (place.kind, place.label.as_str(), detail, place.current)
        })
        .collect();
    let folder = files::shown(Path::new("/r"));
    assert_eq!(
        listed,
        [
            (Kind::Window, "Window 1", Some("2 files"), true),
            (Kind::Window, "Movies", Some("Empty"), false),
            (Kind::Block, "Clip", Some("Window 1"), true),
            (Kind::Block, "Mine", Some("Window 1"), false),
            (Kind::InFolder, "a.mkv", None, false),
            (Kind::InFolder, "b.mkv", None, true),
            (Kind::Recent, "c.mkv", Some(folder.as_str()), false),
        ]
    );
    let from_palette = |invocation: Invocation| invocation.from(Source::Palette);
    assert_eq!(
        places[1].run,
        from_palette(Invocation::new("window.focus").in_window("w2"))
    );
    assert_eq!(
        places[3].run,
        from_palette(
            Invocation::new("block.focus")
                .in_window("w1")
                .on_block("b2")
        )
    );
    assert_eq!(
        places[5].run,
        from_palette(
            Invocation::new("block.playback.play_file")
                .with_args(json!({"path": "/m/b.mkv"}))
                .in_window("w1")
        )
    );
    assert_eq!(
        places[6].run,
        from_palette(
            Invocation::new("app.open")
                .with_args(json!({"urls": ["/r/c.mkv"]}))
                .in_window("w1")
        )
    );
    let added = |file: &str| {
        let args = json!({"urls": [file], "several_files": "together", "new_window": false});
        Some(from_palette(
            Invocation::new("app.open").with_args(args).in_window("w1"),
        ))
    };
    assert_eq!(places[6].added, added("/r/c.mkv"), "with ⌘, added here");
    assert_eq!(
        places[4].added,
        added("/m/a.mkv"),
        "a file in the folder too"
    );
    assert_eq!(places[5].added, added("/m/b.mkv"), "the one playing too");
    assert!(
        places[..4].iter().all(|place| place.added.is_none()),
        "windows and blocks are gone to with ⌘ too"
    );
}

/// A file played lately whose name isn't UTF-8 is listed by its name and
/// folder, as near as text comes, and opened by what names it whole.
#[test]
fn a_recent_file_whose_name_isnt_utf8_is_listed_by_name_and_opened_whole() {
    let mut told = Told::default();
    told.recent = vec!["file:///r%FF/c%FE.mkv".to_owned()];
    let places = super::places(&window("w1"), &mut told);
    let recent: Vec<_> = places
        .iter()
        .filter(|place| place.kind == Kind::Recent)
        .collect();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].label, "c\u{fffd}.mkv");
    assert_eq!(recent[0].detail.as_deref(), Some("/r\u{fffd}"));
    let opened = Invocation::new("app.open")
        .with_args(json!({"urls": ["file:///r%FF/c%FE.mkv"]}))
        .in_window("w1")
        .from(Source::Palette);
    assert_eq!(recent[0].run, opened);
}

/// A file in the folder whose name isn't UTF-8 is listed by its name, as
/// near as text comes, and played or added by what names it whole; one
/// whose name is, by itself.
#[test]
fn a_file_in_the_folder_whose_name_isnt_utf8_is_listed_by_name_and_played_whole() {
    let odd = PathBuf::from(OsStr::from_bytes(b"/m\xff/a\xfe.mkv"));
    let like = PathBuf::from("/m\u{fffd}/a\u{fffd}.mkv");
    let mut told = Told::default();
    told.folder = (vec![odd.clone(), like.clone()], Some(odd));
    let places = super::places(&window("w1"), &mut told);
    let folder: Vec<_> = places
        .iter()
        .filter(|place| place.kind == Kind::InFolder)
        .collect();
    let labels: Vec<_> = folder.iter().map(|place| place.label.as_str()).collect();
    assert_eq!(labels, ["a\u{fffd}.mkv", "a\u{fffd}.mkv"]);
    assert!(folder[0].current && !folder[1].current);
    let in_w1 = |command: &str, args: serde_json::Value| {
        Invocation::new(command)
            .with_args(args)
            .in_window("w1")
            .from(Source::Palette)
    };
    let whole = "file:///m%FF/a%FE.mkv";
    assert_eq!(
        folder[0].run,
        in_w1("block.playback.play_file", json!({"path": whole}))
    );
    assert_eq!(
        folder[0].added,
        Some(in_w1(
            "app.open",
            json!({"urls": [whole], "several_files": "together", "new_window": false})
        ))
    );
    let itself = "/m\u{fffd}/a\u{fffd}.mkv";
    assert_eq!(
        folder[1].run,
        in_w1("block.playback.play_file", json!({"path": itself}))
    );
}

/// A stream played lately is listed by its host and the end of its path,
/// with its URL, but not its user, password or query, which may be
/// secret and aren't searched either; and is opened by its URL whole.
#[test]
fn a_recent_stream_is_listed_without_its_secrets_and_opened_whole() {
    let url = "https://user:secret@cdn.example/live/index.m3u8?token=secret";
    let mut told = Told::default();
    told.recent = vec![url.to_owned()];
    let places = super::places(&window("w1"), &mut told);
    let [stream] = places.as_slice() else {
        panic!("{places:?}");
    };
    assert_eq!(stream.kind, Kind::Recent);
    assert_eq!(stream.label, "cdn.example/index.m3u8");
    assert_eq!(
        stream.detail.as_deref(),
        Some("https://cdn.example/live/index.m3u8")
    );
    assert_eq!(super::order("live", &places).len(), 1);
    assert!(super::order("secret", &places).is_empty());
    let opened = Invocation::new("app.open").in_window("w1");
    let opened = opened.from(Source::Palette);
    assert_eq!(stream.run, opened.clone().with_args(json!({"urls": [url]})));
    let args = json!({"urls": [url], "several_files": "together", "new_window": false});
    assert_eq!(stream.added, Some(opened.with_args(args)));
}
