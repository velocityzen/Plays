use std::cell::Cell;
use std::fs;
use std::rc::Rc;

use gpui::{ExternalPaths, FileDropEvent, TestAppContext, VisualTestContext, point, px};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Invocation};
use crate::files::test_folder;
use crate::settings::{Save, Settings, SeveralFiles};
use crate::testing::{self, click, fixture};

/// Each row as tests find it.
const ROWS: [&str; 5] = [
    "playlist-row-0",
    "playlist-row-1",
    "playlist-row-2",
    "playlist-row-3",
    "playlist-row-4",
];

/// The app with a block playing `files` one after another, waiting, and
/// its playlist window open, in front: the player window's context, the
/// block, and the playlist window's.
fn playlist_of(
    cx: &mut TestAppContext,
    files: &[&str],
) -> (VisualTestContext, Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.autoplay = false;
            settings.several_files = SeveralFiles::Playlist;
        });
    });
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let block = opened(&mut cx, window);
    run(&mut cx, &block, "block.playlist.window.on", Value::Null);
    let handle = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<PlaylistWindowView>())
        .expect("a playlist window");
    let mut playlist = VisualTestContext::from_window(handle.into(), &cx);
    playlist.update(|window, _| window.activate_window());
    playlist.run_until_parked();
    (cx, block, playlist)
}

/// The block `window` has, once its file has opened.
fn opened(
    cx: &mut VisualTestContext,
    window: crate::player_window::PlayerWindowHandle,
) -> Entity<Block> {
    let block = |cx: &TestAppContext| {
        window
            .read_with(cx, |player_window, _| {
                player_window.players().first().cloned()
            })
            .unwrap()
    };
    let known = testing::wait_until(cx, |cx| {
        block(cx).is_some_and(|block| block.read_with(cx, |block, _| block.player().is_known()))
    });
    assert!(known, "it opens");
    block(cx).unwrap()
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
fn text_in(cx: &mut VisualTestContext, selector: &'static str) -> String {
    let bounds = testing::find(cx, selector);
    let texts: Vec<String> = testing::painted(cx)
        .into_iter()
        .filter(|(_, at)| bounds.contains(&at.center()))
        .map(|(text, _)| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .collect();
    texts.join(" ")
}

/// What each row shows: its place and its file's name.
fn rows(cx: &mut VisualTestContext) -> Vec<String> {
    let shown = ROWS.into_iter().take_while(|row| testing::shows(cx, row));
    let shown: Vec<&'static str> = shown.collect();
    shown.into_iter().map(|row| text_in(cx, row)).collect()
}

/// The file `block` plays, by its name, once it's opened.
fn plays(block: &Entity<Block>, cx: &mut VisualTestContext) -> String {
    let known = testing::wait_until(cx, |cx| {
        block.read_with(cx, |block, _| block.player().is_known())
    });
    assert!(known, "it opens");
    block.read_with(cx, |block, _| block.player().source().name())
}

/// Drop `paths` from elsewhere at `position` in the playlist window.
fn dropped(cx: &mut VisualTestContext, paths: Vec<std::path::PathBuf>, position: Point) {
    let paths = ExternalPaths::for_test(paths);
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
}

type Point = gpui::Point<gpui::Pixels>;

#[gpui::test]
fn lists_each_file_by_place_and_name_as_its_block_has_them(cx: &mut TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a"];
    let (mut cx, block, mut playlist) = playlist_of(cx, &files);
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 clip-subs.mkv", "3 tone.m4a"]
    );
    assert_eq!(text_in(&mut playlist, "playlist-count"), "3 files");
    let handle = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<PlaylistWindowView>())
        .unwrap();
    let title = handle.read_with(&cx, |view, _| view.title.clone()).unwrap();
    assert_eq!(title, "Playlist — clip.mp4");

    // Changed elsewhere, as it was.
    run(
        &mut cx,
        &block,
        "block.playlist.move",
        json!({"from": 3, "to": 1}),
    );
    assert_eq!(
        rows(&mut playlist),
        ["1 tone.m4a", "2 clip.mp4", "3 clip-subs.mkv"]
    );
}

#[gpui::test]
fn draws_again_as_what_it_lists_changes_and_only_then(cx: &mut TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a"];
    let (mut cx, block, mut playlist) = playlist_of(cx, &files);
    let view = (cx.windows().into_iter())
        .find_map(|window| window.downcast::<PlaylistWindowView>())
        .unwrap()
        .entity(&cx)
        .unwrap();
    let told = Rc::new(Cell::new(0));
    let _counted = cx.update(|_, cx| {
        let told = told.clone();
        cx.observe(&view, move |_, _| told.set(told.get() + 1))
    });

    // Its block changing otherwise, as it does as it plays.
    block.update(&mut cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(told.get(), 0, "not drawn again");

    // Others moved, the one playing where it was.
    run(
        &mut cx,
        &block,
        "block.playlist.move",
        json!({"from": 3, "to": 2}),
    );
    assert!(told.get() > 0, "drawn again");
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 tone.m4a", "3 clip-subs.mkv"]
    );
}

#[gpui::test]
fn a_click_plays_a_row_and_its_cross_takes_it_out(cx: &mut TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a"];
    let (_cx, block, mut playlist) = playlist_of(cx, &files);
    click(&mut playlist, "playlist-row-1");
    assert_eq!(plays(&block, &mut playlist), "clip-subs.mkv");

    click(&mut playlist, "playlist-remove-1");
    assert_eq!(plays(&block, &mut playlist), "clip-subs.mkv", "it plays on");
    assert_eq!(
        rows(&mut playlist),
        [
            "1 clip.mp4",
            "clip-subs.mkv — playing, not in the playlist",
            "2 tone.m4a"
        ]
    );
    assert_eq!(text_in(&mut playlist, "playlist-count"), "2 files");
    // Out of it, it's neither picked nor taken out again.
    assert!(!testing::shows(&mut playlist, "playlist-remove-1"));
    click(&mut playlist, "playlist-row-1");
    assert_eq!(plays(&block, &mut playlist), "clip-subs.mkv");
    assert_eq!(rows(&mut playlist).len(), 3);
}

#[gpui::test]
fn a_file_alone_is_listed_with_no_cross(cx: &mut TestAppContext) {
    let (_cx, block, mut playlist) = playlist_of(cx, &["clip.mp4"]);
    assert_eq!(rows(&mut playlist), ["1 clip.mp4"]);
    assert_eq!(text_in(&mut playlist, "playlist-count"), "1 file");
    assert!(!testing::shows(&mut playlist, "playlist-remove-0"));
    click(&mut playlist, "playlist-row-0");
    assert_eq!(
        plays(&block, &mut playlist),
        "clip.mp4",
        "plays on as it was"
    );
}

#[gpui::test]
fn a_row_dragged_onto_another_moves_there(cx: &mut TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a"];
    let (_cx, block, mut playlist) = playlist_of(cx, &files);
    testing::drag(&mut playlist, "playlist-row-0", "playlist-row-2");
    assert_eq!(
        rows(&mut playlist),
        ["1 clip-subs.mkv", "2 tone.m4a", "3 clip.mp4"]
    );
    assert_eq!(plays(&block, &mut playlist), "clip.mp4", "not played");

    // Onto itself, nowhere.
    testing::drag_by(&mut playlist, "playlist-row-1", point(px(0.), px(4.)));
    assert_eq!(
        rows(&mut playlist),
        ["1 clip-subs.mkv", "2 tone.m4a", "3 clip.mp4"]
    );
}

#[gpui::test]
fn files_dropped_on_it_are_added_where_dropped(cx: &mut TestAppContext) {
    let (_cx, block, mut playlist) = playlist_of(cx, &["clip.mp4", "tone.m4a"]);
    let on_second = testing::find(&mut playlist, "playlist-row-1").center();
    dropped(&mut playlist, vec![fixture("tune.flac")], on_second);
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 tune.flac", "3 tone.m4a"]
    );

    // Past the rows, after them.
    let list = testing::find(&mut playlist, "playlist-window");
    let below = point(list.center().x, list.bottom() - px(4.));
    dropped(&mut playlist, vec![fixture("clip-subs.mkv")], below);
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 tune.flac", "3 tone.m4a", "4 clip-subs.mkv"]
    );

    // A folder with nothing to play in it, nothing.
    let empty = test_folder("playlist-dropped-nothing");
    fs::create_dir_all(&empty).unwrap();
    dropped(&mut playlist, vec![empty], below);
    assert_eq!(rows(&mut playlist).len(), 4);
    assert_eq!(
        block.read_with(&playlist, |block, _| block.noted()),
        Some("Nothing to add to its playlist".into())
    );
}

#[test]
fn a_row_dropped_on_the_one_playing_out_of_it_goes_next() {
    // Onto a row, in its place.
    assert_eq!(moved_to(1, Some(3), 4), 3);
    assert_eq!(moved_to(3, Some(1), 2), 1);
    // Onto the one playing taken out before the second: from before it,
    // the first; from after it, the second.
    assert_eq!(moved_to(1, None, 2), 1);
    assert_eq!(moved_to(3, None, 2), 2);
}

#[test]
fn counts_its_files() {
    assert_eq!(files(0), "0 files");
    assert_eq!(files(1), "1 file");
    assert_eq!(files(12), "12 files");
}
