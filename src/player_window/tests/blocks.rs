//! The block commands, run as the API runs them: closing the one in front
//! or the others, going
//! back to a block clicked or gone to before, naming one, copying its
//! file's path or where it is, and the keys for them.

use gpui::{Entity, EntityId, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::{open, players};
use crate::api::{self, Error, Invocation, Target};
use crate::block::Block;
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{FileNames, Save, Settings};
use crate::testing::{self, click, fixture, hover, press, shows};
use crate::ui::theme::layout::WINDOW_SIZE;

/// Run `invocation` as a deferred command does, outside any window's
/// update, and what it hands back.
fn run(cx: &mut VisualTestContext, invocation: Invocation) -> Result<Value, Error> {
    let done = TestAppContext::update(cx, |cx| api::run(invocation, cx));
    cx.run_until_parked();
    done
}

/// The API's name for `block`.
fn name(block: &Entity<Block>, cx: &VisualTestContext) -> String {
    block.read_with(cx, |view, _| view.id().to_string())
}

/// Run `command`, given `args`, on `block`, and what it hands back.
fn run_on(
    cx: &mut VisualTestContext,
    command: &str,
    args: Value,
    block: &Entity<Block>,
) -> Result<Value, Error> {
    let invocation = Invocation::new(command)
        .with_args(args)
        .on_block(name(block, cx));
    run(cx, invocation)
}

/// `command` aimed at `window`.
fn in_window(command: &str, window: PlayerWindowHandle, cx: &VisualTestContext) -> Invocation {
    let name = window
        .read_with(cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    Invocation::new(command).in_window(name)
}

/// The blocks' players, in order.
fn blocks(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<Entity<Block>> {
    window
        .read_with(cx, |player_window, _| player_window.players())
        .unwrap()
}

fn ids(blocks: &[Entity<Block>]) -> Vec<EntityId> {
    blocks.iter().map(Entity::entity_id).collect()
}

/// The block keys go to.
fn in_front(window: PlayerWindowHandle, cx: &VisualTestContext) -> Option<EntityId> {
    window
        .read_with(cx, |player_window, _| {
            player_window.active_player().map(|block| block.entity_id())
        })
        .unwrap()
}

fn label(block: &Entity<Block>, cx: &VisualTestContext) -> Option<String> {
    block.read_with(cx, |view, _| view.label().map(str::to_owned))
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

fn clipboard(cx: &VisualTestContext) -> Option<String> {
    TestAppContext::read(cx, |cx| cx.read_from_clipboard()?.text())
}

#[gpui::test]
fn close_others_closes_every_block_in_the_window_but_the_one_named(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip-ip.mkv", "tone.m4a"],
        false,
    );
    let other = open_player(&mut cx, &["clip.mp4"]);
    let [_, b, _] = &blocks(window, &cx)[..] else {
        panic!("three blocks");
    };

    run_on(&mut cx, "block.close_others", Value::Null, b).unwrap();
    assert_eq!(ids(&blocks(window, &cx)), [b.entity_id()]);
    assert_eq!(blocks(other, &cx).len(), 1, "another window's stay");
}

#[gpui::test]
fn back_and_recent_go_to_the_blocks_clicked_or_gone_to_before(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    // Two rows of two:
    // a b
    // c d
    let files = ["clip.mp4", "clip-ip.mkv", "clip.mp4", "tone.m4a"];
    open(window, &mut cx, &files, false);
    let [a, b, c, d] = &ids(&blocks(window, &cx))[..] else {
        panic!("four blocks");
    };
    let (a, b, c, d) = (*a, *b, *c, *d);
    let command = |command: &str, cx: &mut VisualTestContext| {
        let invocation = in_window(command, window, cx);
        run(cx, invocation).unwrap();
        in_front(window, cx)
    };

    // The mouse passing over a block goes to it, but only those clicked
    // are gone back to.
    click(&mut cx, "block-0");
    click(&mut cx, "block-1");
    hover(&mut cx, "block-2");
    hover(&mut cx, "block-0");
    assert_eq!(in_front(window, &cx), Some(a));
    assert_eq!(command("block.recent", &mut cx), Some(b), "not c");
    assert_eq!(command("block.recent", &mut cx), Some(a), "and back");

    // Gone to from the keys, a block is gone back to too.
    press(&mut cx, "secondary-alt-down");
    assert_eq!(in_front(window, &cx), Some(c));
    click(&mut cx, "block-3");
    assert_eq!(command("block.back", &mut cx), Some(c), "back one");
    assert_eq!(command("block.back", &mut cx), Some(a), "and on, past it");
    assert_eq!(command("block.back", &mut cx), Some(b));
    assert_eq!(command("block.back", &mut cx), Some(b), "none before it");

    // Another clicked, the walk starts again, even back where it went.
    click(&mut cx, "block-0");
    click(&mut cx, "block-1");
    assert_eq!(
        command("block.back", &mut cx),
        Some(a),
        "clicked just before"
    );
    // Another command, it starts again too.
    run(&mut cx, Invocation::new("window.float_on_top.toggle")).unwrap();
    assert_eq!(command("block.back", &mut cx), Some(b), "not on to c");

    // Those closed are passed over, nothing put in front since.
    let players = blocks(window, &cx);
    run_on(&mut cx, "block.close", Value::Null, &players[0]).unwrap();
    assert_eq!(command("block.back", &mut cx), Some(c), "a closed");
    run_on(&mut cx, "block.close", Value::Null, &players[1]).unwrap();
    assert_eq!(command("block.recent", &mut cx), Some(d), "b closed");
}

/// Open `files` in `window` one after another, each once the one before
/// it is in; their blocks, in the order they opened.
fn open_one_by_one(
    window: PlayerWindowHandle,
    cx: &mut VisualTestContext,
    files: &[&str],
) -> Vec<EntityId> {
    let mut opened = Vec::new();
    for file in files {
        window
            .update(cx, |player_window, _, cx| {
                player_window.open_paths(vec![fixture(file)], cx)
            })
            .unwrap();
        let count = opened.len() + 1;
        let open = testing::wait_until(cx, |cx| {
            window
                .read_with(cx, |player_window, _| player_window.blocks().len() == count)
                .unwrap()
        });
        assert!(open, "{file} didn't open");
        let new = (ids(&blocks(window, cx)).into_iter())
            .find(|id| !opened.contains(id))
            .unwrap();
        opened.push(new);
    }
    opened
}

#[gpui::test]
fn command_w_closes_the_blocks_newest_first(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let files = ["clip.mp4", "clip-ip.mkv", "tone.m4a"];
    let [a, b, c] = open_one_by_one(window, &mut cx, &files)[..] else {
        panic!("three blocks");
    };
    assert_eq!(in_front(window, &cx), Some(c), "the last opened");

    press(&mut cx, "secondary-w");
    assert_eq!(in_front(window, &cx), Some(b), "not the first");
    press(&mut cx, "secondary-w");
    assert_eq!(in_front(window, &cx), Some(a));
    press(&mut cx, "secondary-w");
    assert!(blocks(window, &cx).is_empty());
    assert_eq!(in_front(window, &cx), None, "none left to put in front");
}

#[gpui::test]
fn a_block_closed_behind_the_one_in_front_is_passed_over(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let files = ["clip.mp4", "clip-ip.mkv", "tone.m4a", "clip.mp4"];
    let [a, b, c, d] = open_one_by_one(window, &mut cx, &files)[..] else {
        panic!("four blocks");
    };
    let behind = blocks(window, &cx)
        .into_iter()
        .find(|block| block.entity_id() == b)
        .unwrap();

    run_on(&mut cx, "block.close", Value::Null, &behind).unwrap();
    assert_eq!(in_front(window, &cx), Some(d), "the one in front stays");
    press(&mut cx, "secondary-w");
    assert_eq!(in_front(window, &cx), Some(c));
    press(&mut cx, "secondary-w");
    assert_eq!(in_front(window, &cx), Some(a), "past the one closed");
}

#[gpui::test]
fn command_w_goes_back_to_the_block_clicked_before(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let files = ["clip.mp4", "clip-ip.mkv", "tone.m4a", "clip.mp4"];
    let [a, b, c, _] = open_one_by_one(window, &mut cx, &files)[..] else {
        panic!("four blocks");
    };
    click(&mut cx, "block-1");
    click(&mut cx, "block-3");

    press(&mut cx, "secondary-w");
    assert_eq!(
        in_front(window, &cx),
        Some(b),
        "in front before, not opened before"
    );
    press(&mut cx, "secondary-w");
    assert_eq!(in_front(window, &cx), Some(c), "then opened before that");
    press(&mut cx, "secondary-w");
    assert_eq!(in_front(window, &cx), Some(a));
}

#[gpui::test]
fn a_block_moved_in_from_another_window_is_gone_back_to(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    let other = open_player(&mut cx, &["clip-ip.mkv"]);
    let moved = blocks(other, &cx)[0].clone();
    let here = window
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();

    click(&mut cx, "block-0");
    run_on(
        &mut cx,
        "block.move_to_window",
        json!({"window": here}),
        &moved,
    )
    .unwrap();
    assert_eq!(in_front(window, &cx), Some(moved.entity_id()));
    click(&mut cx, "block-1");
    let invocation = in_window("block.recent", window, &cx);
    run(&mut cx, invocation).unwrap();
    assert_eq!(
        in_front(window, &cx),
        Some(moved.entity_id()),
        "in front, once it came"
    );
}

#[gpui::test]
fn rename_labels_a_block_its_header_shows_and_names_it_by(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    let other = open_player(&mut cx, &["clip-ip.mkv"]);
    let [a, b] = &blocks(window, &cx)[..] else {
        panic!("two blocks");
    };
    let elsewhere = &blocks(other, &cx)[0];
    let title = |block: &Entity<Block>, cx: &VisualTestContext| {
        block.read_with(cx, |view, _| view.header_title().to_string())
    };
    assert_eq!(title(a, &cx), "clip.mp4", "the file's name");

    run_on(&mut cx, "block.rename", json!({"label": " Intro  "}), a).unwrap();
    assert_eq!(label(a, &cx).as_deref(), Some("Intro"), "trimmed");
    assert_eq!(title(a, &cx), "Intro", "its header shows it");
    run(
        &mut cx,
        Invocation::new("block.audio.mute.toggle").on_block("Intro"),
    )
    .unwrap();
    let muted: Vec<bool> = players(window, &cx).iter().map(|p| p.2).collect();
    assert_eq!(muted, [true, false], "named by it");

    run_on(&mut cx, "block.rename", json!({"label": "Intro"}), a).expect("its own again");
    let taken = Err(Error::bad_args(
        "block.rename",
        "another block is called Intro",
    ));
    for block in [b, elsewhere] {
        let renamed = run_on(&mut cx, "block.rename", json!({"label": "Intro"}), block);
        assert_eq!(renamed, taken, "in whichever window");
        assert_eq!(label(block, &cx), None);
    }

    run_on(&mut cx, "block.rename", json!({"label": " "}), a).unwrap();
    assert_eq!(label(a, &cx), None, "blank is none");
    assert_eq!(title(a, &cx), "clip.mp4", "as it was");
}

#[gpui::test]
fn a_label_shows_in_the_header_though_titles_dont(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let block = &blocks(window, &cx)[0];
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.file_names = FileNames::Off));
    hover(&mut cx, "block-0");
    assert!(!shows(&mut cx, "block-title"), "names are off");

    run_on(&mut cx, "block.rename", json!({"label": "Intro"}), block).unwrap();
    hover(&mut cx, "block-0");
    assert!(shows(&mut cx, "block-title"), "but it was given");
}

#[gpui::test]
fn rename_with_no_label_asks_for_one(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    let [a, b] = &blocks(window, &cx)[..] else {
        panic!("two blocks");
    };
    run_on(&mut cx, "block.rename", json!({"label": "Song"}), b).unwrap();

    run_on(&mut cx, "block.rename", Value::Null, a).unwrap();
    assert!(shows(&mut cx, "rename-block"), "it asks");
    cx.simulate_input("Song ");
    press(&mut cx, "enter");
    assert!(
        shows(&mut cx, "rename-block-error"),
        "another block is called so, trimmed"
    );
    assert!(shows(&mut cx, "rename-block"), "and it asks again");
    assert_eq!(label(a, &cx), None);
    press(&mut cx, "left right home end shift-left");
    assert!(
        shows(&mut cx, "rename-block-error"),
        "moving the cursor keeps it"
    );

    press(&mut cx, "backspace backspace backspace backspace backspace");
    assert!(
        !shows(&mut cx, "rename-block-error"),
        "typing takes it away"
    );
    cx.simulate_input("Clip");
    press(&mut cx, "enter");
    cx.run_until_parked();
    assert!(!shows(&mut cx, "rename-block"), "named, it goes");
    assert_eq!(label(a, &cx).as_deref(), Some("Clip"));
    assert_eq!(
        label(b, &cx).as_deref(),
        Some("Song"),
        "the other's as it was"
    );

    // Asked again, it holds the label, Return keeping it.
    run_on(&mut cx, "block.rename", Value::Null, a).unwrap();
    press(&mut cx, "enter");
    cx.run_until_parked();
    assert!(!shows(&mut cx, "rename-block"));
    assert_eq!(label(a, &cx).as_deref(), Some("Clip"), "held");
    // And Escape leaves it, whatever was typed.
    run_on(&mut cx, "block.rename", Value::Null, a).unwrap();
    cx.simulate_input("Other");
    press(&mut cx, "escape");
    assert!(!shows(&mut cx, "rename-block"), "Escape puts it away");
    assert_eq!(label(a, &cx).as_deref(), Some("Clip"));
}

#[gpui::test]
fn copies_the_files_path_and_where_it_is(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    let [clip, tone] = &blocks(window, &cx)[..] else {
        panic!("two blocks");
    };
    let path = |file: &str| fixture(file).display().to_string();

    let copied = run_on(&mut cx, "block.copy_path", Value::Null, tone).unwrap();
    assert_eq!(copied, json!(path("tone.m4a")), "what was copied");
    assert_eq!(clipboard(&cx), Some(path("tone.m4a")));

    run_on(&mut cx, "block.playback.seek", json!({"time": 1.5}), clip).unwrap();
    let copied = run_on(&mut cx, "block.copy_time", Value::Null, clip).unwrap();
    assert_eq!(copied, json!("0:01"));
    assert_eq!(clipboard(&cx).as_deref(), Some("0:01"));

    // ⌥⌘C copies the path of the block in front.
    hover(&mut cx, "block-0");
    press(&mut cx, "secondary-alt-c");
    assert_eq!(clipboard(&cx), Some(path("clip.mp4")));
}

#[gpui::test]
fn shift_command_return_maximizes_the_block_in_front_and_move_says_where_it_is(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "tone.m4a"], false);
    let tone = blocks(window, &cx)[1].entity_id();
    let maximized = |cx: &VisualTestContext| {
        window
            .read_with(cx, |player_window, _| player_window.maximized())
            .unwrap()
    };

    hover(&mut cx, "block-1");
    press(&mut cx, "secondary-shift-enter");
    assert_eq!(maximized(&cx), Some(tone));
    press(&mut cx, "secondary-shift-enter");
    assert_eq!(maximized(&cx), None, "and back");

    let place = TestAppContext::update(&cx, |cx| api::state("block.move", &Target::default(), cx));
    assert_eq!(place, Ok(json!(2)), "its place, from 1");
}

/// What `window`'s blocks keep awake.
fn awake(window: PlayerWindowHandle, cx: &VisualTestContext) -> crate::app::Awake {
    window
        .read_with(cx, |player_window, cx| player_window.keeps_awake(cx))
        .unwrap()
}

/// A block that can't play its file, once it's open or from the start,
/// keeps nothing awake, though it was set to play.
#[gpui::test]
fn a_block_that_cant_play_keeps_nothing_awake(cx: &mut TestAppContext) {
    use crate::app::Awake;
    use crate::media::decoder::PANICS_IN_DEMUX;
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    assert_eq!(awake(window, &cx), Awake::Screen);

    let folder = crate::files::test_folder("cant-play");
    std::fs::create_dir_all(&folder).unwrap();
    let fails = folder.join(format!("{PANICS_IN_DEMUX}.mp4"));
    std::fs::copy(fixture("clip.mp4"), &fails).unwrap();
    let broken = folder.join("broken.mp4");
    std::fs::write(&broken, b"not a video, nor anything else").unwrap();
    for path in [fails, broken] {
        window
            .update(&mut cx, |player_window, _, cx| {
                player_window.close_all(cx);
                player_window.open_paths(vec![path.clone()], cx);
            })
            .unwrap();
        let failed = testing::wait_until(&mut cx, |cx| {
            window
                .read_with(cx, |player_window, cx| {
                    player_window
                        .blocks()
                        .first()
                        .is_some_and(|block| block.read(cx).player().error().is_some())
                })
                .unwrap()
        });
        assert!(failed, "{path:?} played");
        let [block] = blocks(window, &cx).try_into().unwrap();
        assert!(block.read_with(&cx, |view, _| !view.is_playing()));
        assert_eq!(awake(window, &cx), Awake::Nothing, "{path:?}");
    }
}
