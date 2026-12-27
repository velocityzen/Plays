use std::cell::Cell;
use std::fs;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Bounds, Decorations, ExternalPaths, FileDropEvent, Modifiers, MouseButton, ScrollDelta,
    ScrollWheelEvent, TestAppContext, Tiling, VisualTestContext, point, px, size,
};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Invocation};
use crate::files::test_folder;
use crate::settings::{PlaylistRows, RowFormat, Save, Settings, SeveralFiles};
use crate::testing::{self, click, fixture};
use ui::theme::playlist::TOP;

/// Each row as tests find it.
const ROWS: [&str; 10] = [
    "playlist-row-0",
    "playlist-row-1",
    "playlist-row-2",
    "playlist-row-3",
    "playlist-row-4",
    "playlist-row-5",
    "playlist-row-6",
    "playlist-row-7",
    "playlist-row-8",
    "playlist-row-9",
];

/// Each row's play mark, number, name and cross, as tests find them.
const MARKERS: [&str; 3] = [
    "playlist-marker-0",
    "playlist-marker-1",
    "playlist-marker-2",
];
const NUMBERS: [&str; 3] = [
    "playlist-number-0",
    "playlist-number-1",
    "playlist-number-2",
];
const NAMES: [&str; 3] = ["playlist-name-0", "playlist-name-1", "playlist-name-2"];
const CROSSES: [&str; 3] = [
    "playlist-remove-0",
    "playlist-remove-1",
    "playlist-remove-2",
];

/// The app with a block playing `files` one after another, waiting, and
/// its playlist window open, in front: the player window's context, the
/// block, and the playlist window's.
fn playlist_of(
    cx: &mut TestAppContext,
    files: &[&str],
) -> (VisualTestContext, Entity<Block>, VisualTestContext) {
    playlist_of_paths(cx, files.iter().map(|file| fixture(file)).collect())
}

/// As `playlist_of`, for the files at `paths`.
fn playlist_of_paths(
    cx: &mut TestAppContext,
    paths: Vec<std::path::PathBuf>,
) -> (VisualTestContext, Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.autoplay = false;
            settings.several_files = SeveralFiles::Playlist;
        });
    });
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
                player_window.all_blocks().first().cloned()
            })
            .unwrap()
    };
    testing::wait_until(cx, |cx| {
        block(cx).is_some_and(|block| block.read_with(cx, |block, _| block.player().is_known()))
    });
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
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |block, _| block.player().is_known())
    });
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
        json!({"from": [3], "to": 1}),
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
        json!({"from": [3], "to": 2}),
    );
    assert!(told.get() > 0, "drawn again");
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 tone.m4a", "3 clip-subs.mkv"]
    );
}

/// Where the rows picked in `playlist`'s window are among its rows.
fn picked(playlist: &mut VisualTestContext) -> Vec<usize> {
    let window = playlist.update(|window, _| window.window_handle());
    let handle = window.downcast::<PlaylistWindowView>().unwrap();
    handle.read_with(playlist, |view, _| view.picked()).unwrap()
}

#[gpui::test]
fn a_click_picks_a_row_a_double_click_plays_it_and_its_cross_takes_it_out(cx: &mut TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a"];
    let (_cx, block, mut playlist) = playlist_of(cx, &files);
    click(&mut playlist, "playlist-row-1");
    assert_eq!(picked(&mut playlist), [1]);
    assert_eq!(plays(&block, &mut playlist), "clip.mp4", "not played");
    testing::double_click(&mut playlist, "playlist-row-1");
    assert_eq!(plays(&block, &mut playlist), "clip-subs.mkv");

    // Its cross shows only while it's hovered.
    assert!(!testing::shows(&mut playlist, "playlist-remove-2"));
    testing::hover(&mut playlist, "playlist-row-2");
    assert!(testing::shows(&mut playlist, "playlist-remove-2"));
    assert!(!testing::shows(&mut playlist, "playlist-remove-1"));
    testing::hover(&mut playlist, "playlist-row-1");
    click(&mut playlist, "playlist-remove-1");
    assert_eq!(plays(&block, &mut playlist), "clip-subs.mkv", "it plays on");
    assert_eq!(rows(&mut playlist), ["1 clip.mp4", "2 tone.m4a"]);
    assert_eq!(text_in(&mut playlist, "playlist-count"), "2 files");
    assert_eq!(marked(&mut playlist), None, "none of them plays");
    testing::double_click(&mut playlist, "playlist-row-1");
    assert_eq!(plays(&block, &mut playlist), "tone.m4a");
    assert_eq!(marked(&mut playlist), Some(1));
}

/// The row with the play mark.
fn marked(playlist: &mut VisualTestContext) -> Option<usize> {
    let icons = ui::testing::icons(playlist);
    let rows: Vec<_> = (ROWS.into_iter())
        .take_while(|row| testing::shows(playlist, row))
        .collect();
    let plays = |row: &&'static str, playlist: &mut VisualTestContext| {
        let row = testing::find(playlist, row);
        (icons.iter()).any(|(icon, at, _)| icon == "icons/play.svg" && row.contains(&at.center()))
    };
    rows.iter().position(|row| plays(row, playlist))
}

#[gpui::test]
fn one_taken_out_as_it_plays_isnt_marked_where_its_file_is_listed_again(cx: &mut TestAppContext) {
    let files = ["tone.m4a", "clip.mp4", "tone.m4a"];
    let (_cx, block, mut playlist) = playlist_of(cx, &files);
    assert_eq!(marked(&mut playlist), Some(0));
    testing::hover(&mut playlist, ROWS[0]);
    click(&mut playlist, CROSSES[0]);
    assert_eq!(plays(&block, &mut playlist), "tone.m4a", "it plays on");
    assert_eq!(rows(&mut playlist), ["1 clip.mp4", "2 tone.m4a"]);
    assert_eq!(marked(&mut playlist), None);

    // The next is the first, not the one after the other.
    block.update(&mut playlist, |block, cx| block.open_neighbor(1, cx));
    assert_eq!(plays(&block, &mut playlist), "clip.mp4");
    assert_eq!(marked(&mut playlist), Some(0));
}

#[gpui::test]
fn a_file_alone_is_listed_with_no_cross(cx: &mut TestAppContext) {
    let (_cx, block, mut playlist) = playlist_of(cx, &["clip.mp4"]);
    assert_eq!(rows(&mut playlist), ["1 clip.mp4"]);
    assert_eq!(text_in(&mut playlist, "playlist-count"), "1 file");
    testing::hover(&mut playlist, "playlist-row-0");
    assert!(!testing::shows(&mut playlist, "playlist-remove-0"));
    testing::double_click(&mut playlist, "playlist-row-0");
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

    // Past the rows, to the end.
    let list = testing::find(&mut playlist, "playlist-window");
    let from = testing::find(&mut playlist, ROWS[0]).center();
    let below = point(list.center().x, list.bottom() - px(4.));
    testing::drag_from(&mut playlist, from, below - from);
    assert_eq!(
        rows(&mut playlist),
        ["1 tone.m4a", "2 clip.mp4", "3 clip-subs.mkv"]
    );
}

#[gpui::test]
fn files_dropped_on_it_are_added_where_dropped(cx: &mut TestAppContext) {
    let (_cx, block, mut playlist) = playlist_of(cx, &["clip.mp4", "tone.m4a"]);
    let on_second = testing::find(&mut playlist, "playlist-row-1").center();
    dropped(&mut playlist, vec![fixture("tune.flac")], on_second);
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 Tone  Plays", "3 tone.m4a"]
    );

    // Past the rows, after them.
    let list = testing::find(&mut playlist, "playlist-window");
    let below = point(list.center().x, list.bottom() - px(4.));
    dropped(&mut playlist, vec![fixture("clip-subs.mkv")], below);
    assert_eq!(
        rows(&mut playlist),
        [
            "1 clip.mp4",
            "2 Tone  Plays",
            "3 tone.m4a",
            "4 clip-subs.mkv"
        ]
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

/// A file dropped is the one added, whatever it's called.
#[cfg(unix)]
#[gpui::test]
fn a_file_dropped_with_a_name_that_isnt_utf_8_is_added(cx: &mut TestAppContext) {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let (cx, block, mut playlist) = playlist_of(cx, &["clip.mp4", "tone.m4a"]);
    let odd: std::path::PathBuf = OsStr::from_bytes(b"/gone/clip\xff.mp4").into();
    let on_second = testing::find(&mut playlist, "playlist-row-1").center();
    dropped(&mut playlist, vec![odd.clone()], on_second);
    let added = block.read_with(&cx, |block, _| block.playlist_rows()[1].source.clone());
    assert_eq!(added, media::Source::File(odd));
    let listed = block.read_with(&cx, |block, _| block.playlist_listed());
    assert_eq!(listed["items"][1]["file"], "file:///gone/clip%FF.mp4");
}

/// Each line of text drawn in `cx`'s window.
fn lines(cx: &mut VisualTestContext) -> Vec<String> {
    (testing::painted(cx).into_iter())
        .map(|(text, _)| text.trim().to_string())
        .collect()
}

#[gpui::test]
fn no_title_shows_above_its_rows_and_its_top_still_moves_it(cx: &mut TestAppContext) {
    let (_cx, _block, mut playlist) = playlist_of(cx, &["clip.mp4", "tone.m4a"]);
    let titled = |lines: Vec<String>| lines.iter().any(|line| line.starts_with("Playlist"));
    assert!(!titled(lines(&mut playlist)));
    if cfg!(target_os = "macos") {
        let first = testing::find(&mut playlist, ROWS[0]);
        assert!(first.top() >= TOP, "under the traffic lights: {first:?}");
    }

    // Where the app draws the window's decorations, its buttons are at the
    // top, and the room beside them moves the window.
    playlist.simulate_decorations(Decorations::Client {
        tiling: Tiling::default(),
    });
    playlist.run_until_parked();
    assert!(!titled(lines(&mut playlist)));
    let top = testing::find(&mut playlist, "title-bar");
    let first = testing::find(&mut playlist, ROWS[0]);
    assert!(first.top() >= top.bottom(), "under it: {first:?}");
    assert!(testing::shows(&mut playlist, "close-window"));
    click(&mut playlist, "title-bar");
    assert_eq!(playlist.moves(), 1);
}

/// Turn the wheel over `at` in `cx`'s window, scrolling the rows down by
/// `by`.
fn wheel(cx: &mut VisualTestContext, at: Point, by: Pixels) {
    cx.simulate_event(ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), -by)),
        modifiers: Modifiers::none(),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
}

/// That the rows of `block`'s playlist window scroll under what runs along
/// its top, `height` high, whose background fades out over them, and which
/// takes no clicks from them, though the wheel over it scrolls them; and
/// that the first row starts below it and the last ends above the list's
/// foot.
fn scrolls_under_its_top(playlist: &mut VisualTestContext, block: &Entity<Block>, height: Pixels) {
    let list = testing::find(playlist, "playlist-window");
    wheel(playlist, list.center(), px(-1000.));
    let top = testing::find(playlist, "playlist-top");
    assert_eq!(top, Bounds::new(list.origin, size(list.size.width, height)));
    let background = playlist.update(|window, cx| Theme::get(window, cx).background);
    let quads = playlist.update(|window, _| window.painted_quads());
    // Solid behind the upper half, then fading out to clear at its foot.
    let fades = linear_gradient(
        180.,
        linear_color_stop(background, 0.5),
        linear_color_stop(background.opacity(0.), 1.),
    );
    assert!(quads.contains(&(top, fades)), "it fades out");
    let first = testing::find(playlist, ROWS[0]);
    assert_eq!(
        first.top(),
        top.bottom() + LIST_PADDING,
        "the first row below it"
    );

    // Scrolled to the end, the last row ends above the list's foot, drawn.
    wheel(playlist, list.center(), px(1000.));
    let last = testing::find(playlist, ROWS[9]);
    assert_eq!(
        last.bottom(),
        list.bottom() - LIST_PADDING,
        "the last row at the end"
    );
    assert!(lines(playlist).contains(&"Résumé".to_string()));
    wheel(playlist, list.center(), px(-1000.));

    // The wheel over it scrolls the rows, the second under it now, drawn
    // there, not cut at its foot.
    let by = height + LIST_PADDING + ROW_HEIGHT / 2.;
    wheel(playlist, top.center(), by);
    let second = testing::find(playlist, ROWS[1]);
    assert!(
        second.top() < top.bottom() && second.bottom() > top.top(),
        "the second row under it: {second:?}"
    );
    let clips = playlist.update(|window, _| window.painted_text_clips());
    let (_, clip) = (clips.iter())
        .find(|(text, _)| text.as_ref() == "clip-subs.mkv")
        .expect("the second row's name drawn");
    assert!(clip.top() < top.bottom(), "not cut at its foot: {clip:?}");

    // A click on it, over the second row, doesn't pick that.
    let over = point(list.center().x, (second.top() + top.bottom()) / 2.);
    playlist.simulate_click(over, Modifiers::none());
    playlist.run_until_parked();
    assert!(picked(playlist).is_empty());
    assert_eq!(plays(block, playlist), "clip.mp4");
}

#[gpui::test]
fn its_rows_scroll_under_its_top_which_fades_out_over_them(cx: &mut TestAppContext) {
    let files = [
        "clip.mp4",
        "clip-subs.mkv",
        "tone.m4a",
        "tune.flac",
        "clip-opus.mkv",
        "clip-ip.mkv",
        "clip-chapters.mkv",
        "clip-languages.mkv",
        "clip-hdr10.mkv",
        "western-tags.mkv",
    ];
    let (_cx, block, mut playlist) = playlist_of(cx, &files);
    playlist.simulate_resize(WINDOW_MIN_SIZE);
    playlist.run_until_parked();
    if cfg!(target_os = "macos") {
        scrolls_under_its_top(&mut playlist, &block, TOP);
    } else {
        assert!(
            !testing::shows(&mut playlist, "playlist-top"),
            "the system's title bar above it"
        );
    }

    // Where the app draws the window's decorations, the strip that moves it.
    playlist.simulate_decorations(Decorations::Client {
        tiling: Tiling::default(),
    });
    playlist.run_until_parked();
    scrolls_under_its_top(&mut playlist, &block, TOOLBAR_HEIGHT);
}

#[gpui::test]
fn each_row_runs_from_edge_to_edge_with_its_cross_at_its_end(cx: &mut TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a"];
    let (_cx, _block, mut playlist) = playlist_of(cx, &files);
    let list = testing::find(&mut playlist, "playlist-window");
    let padding = px(12.);
    for at in 0..files.len() {
        testing::hover(&mut playlist, ROWS[at]);
        let row = testing::find(&mut playlist, ROWS[at]);
        assert_eq!((row.left(), row.right()), (list.left(), list.right()));
        let number = testing::find(&mut playlist, NUMBERS[at]);
        let name = testing::find(&mut playlist, NAMES[at]);
        let cross = testing::find(&mut playlist, CROSSES[at]);
        assert!(number.left() - row.left() >= padding, "room before it");
        assert!(name.left() >= number.right(), "the name after its number");
        assert!(name.right() <= cross.left(), "the cross after its name");
        assert_eq!(row.right() - cross.right(), padding, "the cross at the end");
    }
}

#[gpui::test]
fn its_numbers_are_as_wide_as_the_longest_and_the_play_mark_has_no_room_around_it(
    cx: &mut TestAppContext,
) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a"];
    let (mut cx, block, mut playlist) = playlist_of(cx, &files);
    let numbers = |playlist: &mut VisualTestContext| {
        (NUMBERS.into_iter())
            .map(|number| testing::find(playlist, number))
            .collect::<Vec<_>>()
    };
    let shown = numbers(&mut playlist);
    let one = shown[0].size.width;
    assert!(one > px(0.));
    for number in &shown {
        assert_eq!((number.right(), number.size.width), (shown[0].right(), one));
    }
    let marker = testing::find(&mut playlist, MARKERS[0]);
    assert_eq!(
        marker.size.width,
        px(12.),
        "as wide as the play mark, no more"
    );
    assert_eq!(shown[0].left() - marker.right(), px(8.), "the row's gap");

    // Ten files, two figures, the mark as near.
    let more = [
        "tune.flac",
        "clip-chapters.mkv",
        "clip-opus.mkv",
        "clip-ip.mkv",
        "clip-languages.mkv",
        "clip-hdr10.mkv",
        "western-tags.mkv",
    ];
    let paths: Vec<String> = (more.iter())
        .map(|file| fixture(file).display().to_string())
        .collect();
    run(
        &mut cx,
        &block,
        "block.playlist.add",
        json!({"paths": paths}),
    );
    assert_eq!(text_in(&mut playlist, "playlist-count"), "10 files");
    let shown = numbers(&mut playlist);
    // Laid out to the screen's half pixels.
    let two = shown[0].size.width;
    assert!(
        (two - one * 2.).abs() <= px(0.5),
        "{two:?} for two, {one:?} for one"
    );
    let marker = testing::find(&mut playlist, MARKERS[0]);
    assert_eq!(shown[0].left() - marker.right(), px(8.), "the row's gap");
}

#[gpui::test]
fn a_name_too_long_for_its_row_is_cut_short_before_its_cross(cx: &mut TestAppContext) {
    let folder = test_folder("playlist-long-name");
    fs::create_dir_all(&folder).unwrap();
    let long = folder.join(format!(
        "{}.mp4",
        "A name far too long for its row ".repeat(4)
    ));
    fs::copy(fixture("clip.mp4"), &long).unwrap();
    let (_cx, _block, mut playlist) = playlist_of_paths(cx, vec![long, fixture("tone.m4a")]);
    playlist.simulate_resize(WINDOW_MIN_SIZE);
    playlist.run_until_parked();
    let list = testing::find(&mut playlist, "playlist-window");
    testing::hover(&mut playlist, ROWS[0]);
    let row = testing::find(&mut playlist, ROWS[0]);
    let name = testing::find(&mut playlist, NAMES[0]);
    let cross = testing::find(&mut playlist, CROSSES[0]);
    assert_eq!((row.left(), row.right()), (list.left(), list.right()));
    assert!(name.right() <= cross.left(), "cut short before the cross");
    assert_eq!(row.right() - cross.right(), px(12.), "the cross at the end");
    assert!(text_in(&mut playlist, ROWS[0]).ends_with('…'), "cut short");
}

#[test]
fn its_names_are_as_big_as_the_count_below_them_and_its_numbers_three_quarters_of_that() {
    let (_cx, _block, mut playlist) = playlist_of(
        &mut TestAppContext::with_native_text(),
        &["clip.mp4", "tone.m4a"],
    );
    let painted = testing::painted(&mut playlist);
    let height = |text: &str| {
        (painted.iter())
            .find(|(line, _)| line.trim() == text)
            .map(|(_, bounds)| bounds.size.height)
            .unwrap_or_else(|| panic!("{text} drawn"))
    };
    let (name, count, number) = (height("clip.mp4"), height("2 files"), height("1"));
    assert_eq!(name, count);
    assert!(
        (number / name - 0.75).abs() < 0.01,
        "{number:?} of {name:?}"
    );
}

#[test]
fn rows_dropped_go_before_a_row_above_them_and_after_one_below() {
    // One, in its place.
    assert_eq!(moved_to(&[1], 3), 3);
    assert_eq!(moved_to(&[3], 1), 1);
    // Several, in five: above them all, before it; else after it, as it
    // is without them.
    assert_eq!(moved_to(&[3, 5], 2), 2);
    assert_eq!(moved_to(&[1, 2], 4), 3);
    assert_eq!(moved_to(&[1, 4], 2), 2, "between them");
}

/// Rows show by `format`, and by `pattern` as Custom.
fn shown_by(cx: &mut VisualTestContext, format: RowFormat, pattern: &str) {
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.playlist_rows = PlaylistRows {
                format,
                pattern: pattern.to_owned(),
            };
        });
    });
    cx.run_until_parked();
}

/// Wait till it's known what the fixture `name` says in its tags, titled
/// `title`.
fn wait_for_title(playlist: &mut VisualTestContext, name: &str, title: &str) {
    let source = Source::File(fixture(name));
    let view = playlist.update(|window, _| window.root::<PlaylistWindowView>().flatten().unwrap());
    testing::wait_until(playlist, |cx| {
        let tags = view.read_with(cx, |view, _| view.tags.of(&source));
        tags.title.as_deref() == Some(title)
    });
    playlist.run_until_parked();
}

#[gpui::test]
fn a_row_says_what_its_files_tags_do_as_settings_have_it(cx: &mut TestAppContext) {
    let (_, block, mut playlist) = playlist_of(cx, &["clip.mp4", "tune.flac", "western-tags.wav"]);
    // Those that don't play are read too; one with no tags has its name.
    wait_for_title(&mut playlist, "tune.flac", "Tone");
    wait_for_title(&mut playlist, "western-tags.wav", "Café");
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 Tone  Plays", "3 Café"]
    );

    shown_by(&mut playlist, RowFormat::TitleArtistAlbum, "");
    assert_eq!(rows(&mut playlist)[1], "2 Tone  Plays · Fixtures");
    shown_by(&mut playlist, RowFormat::Title, "");
    assert_eq!(rows(&mut playlist)[1], "2 Tone");
    shown_by(&mut playlist, RowFormat::FileName, "");
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 tune.flac", "3 western-tags.wav"]
    );
    shown_by(
        &mut playlist,
        RowFormat::Custom,
        "{track} [{album}] {title} {year}",
    );
    assert_eq!(rows(&mut playlist)[1], "2 [Fixtures] Tone");

    // The API lists files as before.
    let listed = playlist.update(|_, cx| {
        let name = block.read(cx).id().to_string();
        api::run(Invocation::new("block.playlist.ls").on_block(name), cx).unwrap()
    });
    assert!(listed.to_string().contains("tune.flac"), "{listed}");
    assert!(!listed.to_string().contains("Tone"), "{listed}");
}

#[gpui::test]
fn rows_are_drawn_again_once_their_tags_are_read(cx: &mut TestAppContext) {
    let (mut cx, block, mut playlist) = playlist_of(cx, &["clip.mp4", "tone.m4a"]);
    let view = playlist.update(|window, _| window.root::<PlaylistWindowView>().flatten().unwrap());
    let song = Source::File(fixture("tune.flac"));
    let told = Rc::new(Cell::new(false));
    let _heard = cx.update(|_, cx| {
        let told = told.clone();
        cx.observe(&view, move |view, cx| {
            if view.read(cx).tags.of(&song).title.is_some() {
                told.set(true);
            }
        })
    });
    let added = json!({"paths": [fixture("tune.flac")]});
    run(&mut cx, &block, "block.playlist.add", added);
    assert!(told.get());
}

#[gpui::test]
fn a_streams_row_says_what_its_tags_do_once_it_plays(cx: &mut TestAppContext) {
    let (mut cx, block, mut playlist) = playlist_of(cx, &["clip.mp4", "tone.m4a"]);
    let folder = fixture("tune.flac").parent().unwrap().to_owned();
    // Answers once `answer` goes.
    let (answer, answers) = std::sync::mpsc::channel::<()>();
    let answers = std::sync::Mutex::new(answers);
    let at = media::testing::http::serve_made(folder, move |_| {
        answers.lock().unwrap().recv().ok();
        None
    });
    let url = format!("http://{at}/tune.flac");
    run(
        &mut cx,
        &block,
        "block.playlist.add",
        json!({"paths": [url]}),
    );
    let named = format!("3 {at}/tune.flac");
    assert_eq!(rows(&mut playlist)[2], named, "not fetched for its tags");

    run(&mut cx, &block, "block.playlist.play", json!({"number": 3}));
    assert_eq!(rows(&mut playlist)[2], named, "not opened yet");
    let view = playlist.update(|window, _| window.root::<PlaylistWindowView>().flatten().unwrap());
    let told = Rc::new(Cell::new(false));
    let _heard = cx.update(|_, cx| {
        let told = told.clone();
        cx.observe(&view, move |_, _| told.set(true))
    });
    drop(answer);
    plays(&block, &mut cx);
    testing::step_clock(&mut cx, testing::STEP);
    assert!(told.get(), "drawn again once it's opened");
    assert_eq!(rows(&mut playlist)[2], "3 Tone  Plays");
    // Known still, once another plays.
    run(&mut cx, &block, "block.playlist.play", json!({"number": 1}));
    plays(&block, &mut cx);
    assert_eq!(rows(&mut playlist)[2], "3 Tone  Plays");
}

#[gpui::test]
fn no_file_is_read_where_rows_show_only_names(cx: &mut TestAppContext) {
    let (mut cx, block, mut playlist) = playlist_of(cx, &["clip.mp4", "clip.mp4"]);
    shown_by(&mut playlist, RowFormat::FileName, "");
    let song = fixture("tune.flac");
    run(
        &mut cx,
        &block,
        "block.playlist.add",
        json!({"paths": [song]}),
    );
    let song = Source::File(song);
    assert_eq!(rows(&mut playlist)[2], "3 tune.flac");
    let known = playlist.update(|window, cx| {
        let view = window.root::<PlaylistWindowView>().flatten().unwrap();
        view.read(cx).tags.of(&song)
    });
    assert_eq!(known, media::Tags::default());
}

#[test]
fn whats_beside_a_files_name_is_its_color_faded() {
    let run = |text: &str, names| LineRun {
        text: text.to_owned(),
        names,
    };
    let line = [run("Café", true), run("  ", false), run("Plays", false)];
    let (text, ranges) = highlights(&line);
    assert_eq!(text, "Café  Plays");
    let row = gpui::TextStyle {
        color: gpui::blue(),
        ..gpui::TextStyle::default()
    };
    let mut faded = Vec::new();
    for (range, style) in ranges {
        let color = row.clone().highlight(style).color;
        assert_eq!(color, gpui::blue().opacity(1. - MORE_FADED));
        faded.push(&text[range]);
    }
    assert_eq!(faded, ["  ", "Plays"]);
}

#[test]
fn counts_its_files() {
    assert_eq!(files(0), "0 files");
    assert_eq!(files(1), "1 file");
    assert_eq!(files(12), "12 files");
}

#[gpui::test]
fn add_url_asks_for_streams_and_adds_them_after_the_rest(cx: &mut TestAppContext) {
    let (_cx, _block, mut playlist) = playlist_of(cx, &["clip.mp4", "tone.m4a"]);
    click(&mut playlist, "playlist-add-urls");
    assert!(testing::shows(&mut playlist, "addresses-sheet"));
    playlist.simulate_input("https://a.example/one.mp4");
    testing::press(&mut playlist, "shift-enter");
    playlist.simulate_input("rtsp://b.example/two");
    testing::press(&mut playlist, "secondary-enter");
    assert!(!testing::shows(&mut playlist, "addresses-sheet"));
    assert_eq!(
        rows(&mut playlist),
        [
            "1 clip.mp4",
            "2 tone.m4a",
            "3 a.example/one.mp4",
            "4 b.example/two"
        ]
    );

    // Dismissed, it adds nothing.
    click(&mut playlist, "playlist-add-urls");
    playlist.simulate_input("https://a.example/three");
    testing::press(&mut playlist, "escape");
    assert!(!testing::shows(&mut playlist, "addresses-sheet"));
    assert_eq!(rows(&mut playlist).len(), 4);
}

/// Clicks around the sheet reach the window as it fades out: its button
/// brings another, which goes too once it's out.
#[gpui::test]
fn add_urls_can_be_clicked_again_as_its_sheet_fades_out(cx: &mut TestAppContext) {
    let (_cx, _block, mut playlist) = playlist_of(cx, &["clip.mp4"]);
    let asks = |playlist: &mut VisualTestContext| {
        let view = playlist.window_handle().downcast::<PlaylistWindowView>();
        (view.expect("the playlist window"))
            .read_with(playlist, |view, cx| view.asks_for_urls(cx))
            .unwrap()
    };
    click(&mut playlist, "playlist-add-urls");
    assert!(asks(&mut playlist));
    testing::fade_over(&mut playlist, testing::SLOWLY);
    testing::press(&mut playlist, "escape");
    playlist.executor().advance_clock(testing::A_MOMENT);
    assert!(testing::shows(&mut playlist, "addresses-sheet"));
    assert!(!asks(&mut playlist), "on its way out");

    click(&mut playlist, "playlist-add-urls");
    assert!(asks(&mut playlist), "another");
    playlist.simulate_input("https://a.example/one.mp4");
    testing::press(&mut playlist, "enter");
    playlist.executor().advance_clock(testing::SLOWLY);
    assert!(!testing::shows(&mut playlist, "addresses-sheet"), "gone");
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 a.example/one.mp4"],
        "added once"
    );
}

#[gpui::test]
fn the_urls_pasted_on_it_are_added_and_shown_to_put_right_where_one_wont_do(
    cx: &mut TestAppContext,
) {
    let (_cx, _block, mut playlist) = playlist_of(cx, &["clip.mp4"]);
    let paste = |playlist: &mut VisualTestContext, text: &str| {
        playlist.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned()));
        testing::press(playlist, "secondary-v");
    };
    paste(
        &mut playlist,
        "https://a.example/one\nhttps://a.example/two\n",
    );
    assert!(!testing::shows(&mut playlist, "addresses-sheet"));
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 a.example/one", "3 a.example/two"]
    );

    paste(&mut playlist, "/Movies/My Film, Part 2.mkv, /Movies/b.mkv");
    assert_eq!(
        rows(&mut playlist)[3..],
        ["4 My Film, Part 2.mkv", "5 b.mkv"],
        "files by their paths"
    );

    paste(&mut playlist, " \n ");
    assert!(
        !testing::shows(&mut playlist, "addresses-sheet"),
        "nothing to add"
    );

    paste(&mut playlist, "https://a.example/three oops");
    assert!(testing::shows(&mut playlist, "addresses-sheet"));
    assert_eq!(rows(&mut playlist).len(), 5, "nothing added");
    assert!(text_in(&mut playlist, "addresses-error").starts_with("oops: "));
    // All of it selected, typed over.
    playlist.simulate_input("https://a.example/four");
    testing::press(&mut playlist, "secondary-enter");
    assert!(!testing::shows(&mut playlist, "addresses-sheet"));
    assert_eq!(rows(&mut playlist)[5], "6 a.example/four");
}

#[gpui::test]
fn its_count_and_buttons_fit_side_by_side_at_its_narrowest(cx: &mut TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a"];
    let (_cx, _block, mut playlist) = playlist_of(cx, &files);
    playlist.simulate_resize(ui::theme::playlist::WINDOW_MIN_SIZE);
    let window = testing::find(&mut playlist, "playlist-window");
    let parts = [
        "playlist-count",
        "playlist-add",
        "playlist-add-urls",
        "playlist-save",
    ];
    let bounds: Vec<_> = parts
        .into_iter()
        .map(|part| testing::find(&mut playlist, part))
        .collect();
    for (part, pair) in parts.iter().zip(bounds.windows(2)) {
        assert!(pair[0].right() <= pair[1].left(), "{part} before the next");
    }
    let save = bounds[3];
    assert!(save.right() <= window.right(), "{save:?} in {window:?}");
}

/// Click the row at `at` holding `modifiers`, the mouse moving there first.
fn click_with(cx: &mut VisualTestContext, at: usize, modifiers: Modifiers) {
    testing::hover(cx, ROWS[at]);
    let center = testing::find(cx, ROWS[at]).center();
    cx.simulate_click(center, modifiers);
}

#[gpui::test]
fn clicks_with_shift_and_command_pick_several_which_move_and_go_together(cx: &mut TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a", "tune.flac"];
    let (_cx, block, mut playlist) = playlist_of(cx, &files);
    click_with(&mut playlist, 1, Modifiers::none());
    click_with(&mut playlist, 3, Modifiers::shift());
    assert_eq!(picked(&mut playlist), [1, 2, 3], "the run");
    click_with(&mut playlist, 2, Modifiers::secondary_key());
    assert_eq!(picked(&mut playlist), [1, 3], "one dropped");

    // Dragged, they go together, in their order, and stay picked.
    let from = testing::find(&mut playlist, ROWS[1]).center();
    let onto = testing::find(&mut playlist, ROWS[0]).center();
    let at = testing::hold_from(&mut playlist, from, onto - from);
    assert!(lines(&mut playlist).contains(&"2 files".to_string()));
    playlist.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    playlist.run_until_parked();
    assert_eq!(
        rows(&mut playlist),
        [
            "1 clip-subs.mkv",
            "2 Tone  Plays",
            "3 clip.mp4",
            "4 tone.m4a"
        ]
    );
    assert_eq!(picked(&mut playlist), [0, 1]);

    // Taken out, the row after them is picked.
    testing::press(&mut playlist, "backspace");
    assert_eq!(rows(&mut playlist), ["1 clip.mp4", "2 tone.m4a"]);
    assert_eq!(picked(&mut playlist), [0]);
    assert_eq!(plays(&block, &mut playlist), "clip.mp4");

    // With none picked, nothing.
    click_with(&mut playlist, 0, Modifiers::secondary_key());
    assert!(picked(&mut playlist).is_empty());
    testing::press(&mut playlist, "backspace");
    assert_eq!(rows(&mut playlist).len(), 2);
}

#[gpui::test]
fn the_keys_move_through_its_rows_pick_play_and_take_out_not_the_blocks_volume(
    cx: &mut TestAppContext,
) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a"];
    let (_cx, block, mut playlist) = playlist_of(cx, &files);
    let volume = |playlist: &mut VisualTestContext| {
        block.read_with(playlist, |block, _| block.player().volume())
    };
    let loud = volume(&mut playlist);
    testing::press(&mut playlist, "down");
    assert_eq!(picked(&mut playlist), [0], "the first, from none");
    testing::press(&mut playlist, "down shift-down shift-down");
    assert_eq!(picked(&mut playlist), [1, 2], "no further than the last");
    testing::press(&mut playlist, "up");
    assert_eq!(picked(&mut playlist), [1], "alone again");
    assert_eq!(volume(&mut playlist), loud, "not the block's");
    testing::press(&mut playlist, "secondary-a");
    assert_eq!(picked(&mut playlist), [0, 1, 2]);
    testing::press(&mut playlist, "escape");
    assert!(picked(&mut playlist).is_empty());

    testing::press(&mut playlist, "up enter");
    assert_eq!(picked(&mut playlist), [2], "the last, from none");
    assert_eq!(plays(&block, &mut playlist), "tone.m4a");
    // The one playing taken out goes; the one before is picked.
    testing::press(&mut playlist, "delete");
    assert_eq!(rows(&mut playlist), ["1 clip.mp4", "2 clip-subs.mkv"]);
    assert_eq!(plays(&block, &mut playlist), "tone.m4a", "it plays on");
    assert_eq!(picked(&mut playlist), [1]);
}

#[gpui::test]
fn a_row_moved_to_with_the_keys_is_scrolled_to(cx: &mut TestAppContext) {
    let files = [
        "clip.mp4",
        "clip-subs.mkv",
        "tone.m4a",
        "tune.flac",
        "clip-opus.mkv",
        "clip-ip.mkv",
        "clip-chapters.mkv",
        "clip-languages.mkv",
        "clip-hdr10.mkv",
        "western-tags.mkv",
    ];
    let (_cx, _block, mut playlist) = playlist_of(cx, &files);
    playlist.simulate_resize(WINDOW_MIN_SIZE);
    playlist.run_until_parked();
    assert!(!testing::shows(&mut playlist, ROWS[9]), "out of sight");
    testing::press(&mut playlist, "up");
    assert_eq!(picked(&mut playlist), [9]);
    let list = testing::find(&mut playlist, "playlist-window");
    let last = testing::find(&mut playlist, ROWS[9]);
    assert!(last.bottom() <= list.bottom(), "{last:?} in {list:?}");
    testing::press(&mut playlist, "secondary-a down");
    assert_eq!(picked(&mut playlist), [9], "on from where the keys were");
}

/// The player window's two blocks once each has opened its file, `files`,
/// one apiece, and the window's context.
fn two_blocks(
    cx: &mut TestAppContext,
    files: [&str; 2],
) -> (VisualTestContext, Entity<Block>, Entity<Block>) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |settings| {
            settings.autoplay = false;
            settings.several_files = SeveralFiles::Together;
        });
    });
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    let blocks = |cx: &TestAppContext| {
        (window.read_with(cx, |player_window, _| player_window.all_blocks())).unwrap()
    };
    testing::wait_until(&mut cx, |cx| {
        let blocks = blocks(cx);
        blocks.len() == 2
            && (blocks.iter())
                .all(|block| block.read_with(cx, |block, _| block.player().is_known()))
    });
    let active = window
        .read_with(&cx, |player_window, _| player_window.active_player())
        .unwrap()
        .expect("one in front");
    let other = blocks(&cx)
        .into_iter()
        .find(|block| *block != active)
        .unwrap();
    (cx, active, other)
}

#[gpui::test]
fn its_blocks_keys_work_in_it_on_its_block_and_command_w_closes_it(cx: &mut TestAppContext) {
    let (mut cx, front, block) = two_blocks(cx, ["clip.mp4", "tone.m4a"]);
    run(&mut cx, &block, "block.playlist.window.on", Value::Null);
    let handle = (cx.windows().into_iter())
        .find_map(|window| window.downcast::<PlaylistWindowView>())
        .expect("a playlist window");
    let mut playlist = VisualTestContext::from_window(handle.into(), &cx);
    playlist.update(|window, _| window.activate_window());
    playlist.run_until_parked();

    testing::press(&mut playlist, "m");
    let muted = |block: &Entity<Block>, cx: &mut VisualTestContext| {
        block.read_with(cx, |block, _| block.is_muted())
    };
    assert!(muted(&block, &mut playlist), "its block's");
    assert!(!muted(&front, &mut playlist), "not the one in front");

    testing::press(&mut playlist, "secondary-w");
    assert!(!block.read_with(&cx, |block, _| block.shows_playlist_window()));
    let open = cx.windows().into_iter();
    assert!(
        !open
            .into_iter()
            .any(|window| window.downcast::<PlaylistWindowView>().is_some())
    );
    assert_eq!(
        (cx.windows().into_iter())
            .filter_map(crate::player_window::PlayerWindowHandle::of)
            .count(),
        1,
        "its player window stays"
    );
}

#[gpui::test]
fn a_right_click_opens_a_menu_for_the_rows_picked(cx: &mut TestAppContext) {
    let files = ["clip.mp4", "clip-subs.mkv", "tone.m4a"];
    let (_cx, block, mut playlist) = playlist_of(cx, &files);
    testing::fade_over(&mut playlist, Duration::ZERO);
    let offered = |playlist: &mut VisualTestContext| {
        [
            "playlist-menu-play",
            "playlist-menu-reveal",
            "playlist-menu-copy",
            "playlist-menu-top",
            "playlist-menu-bottom",
            "playlist-menu-take-out",
        ]
        .into_iter()
        .filter(|item| testing::shows(playlist, item))
        .collect::<Vec<_>>()
    };

    // A row not picked is picked alone, and the menu opens where clicked.
    click(&mut playlist, ROWS[0]);
    testing::right_click(&mut playlist, ROWS[2]);
    assert_eq!(picked(&mut playlist), [2]);
    assert_eq!(offered(&mut playlist).len(), 6);
    let row = testing::find(&mut playlist, ROWS[2]);
    let item = testing::find(&mut playlist, "playlist-menu-play");
    let list = testing::find(&mut playlist, "playlist-window");
    assert!(
        item.top() >= row.center().y && item.top() < row.bottom() + px(12.),
        "just below the click: {item:?}"
    );
    assert!(item.right() <= list.right(), "kept in the window: {item:?}");
    assert_eq!(text_in(&mut playlist, "playlist-menu-copy"), "Copy Path");
    click(&mut playlist, "playlist-menu-top");
    testing::finish_quick_fades(&mut playlist);
    assert!(offered(&mut playlist).is_empty(), "closed");
    assert_eq!(
        rows(&mut playlist),
        ["1 tone.m4a", "2 clip.mp4", "3 clip-subs.mkv"]
    );
    assert_eq!(picked(&mut playlist), [0], "picked still");

    // Picked, it keeps the others picked: what they are is copied.
    click_with(&mut playlist, 1, Modifiers::secondary_key());
    testing::right_click(&mut playlist, ROWS[1]);
    assert_eq!(picked(&mut playlist), [0, 1]);
    assert_eq!(text_in(&mut playlist, "playlist-menu-copy"), "Copy Paths");
    click(&mut playlist, "playlist-menu-copy");
    playlist.run_until_parked();
    let copied = playlist.read_from_clipboard().and_then(|item| item.text());
    let addresses = [fixture("tone.m4a"), fixture("clip.mp4")]
        .map(|path| Source::File(path).address())
        .join("\n");
    assert_eq!(copied, Some(addresses));

    testing::right_click(&mut playlist, ROWS[0]);
    click(&mut playlist, "playlist-menu-bottom");
    assert_eq!(
        rows(&mut playlist),
        ["1 clip-subs.mkv", "2 tone.m4a", "3 clip.mp4"]
    );

    // Escape closes it, then picks none.
    testing::right_click(&mut playlist, ROWS[0]);
    testing::press(&mut playlist, "escape");
    testing::finish_quick_fades(&mut playlist);
    assert!(offered(&mut playlist).is_empty());
    assert_eq!(picked(&mut playlist), [0]);
    testing::press(&mut playlist, "escape");
    assert!(picked(&mut playlist).is_empty());

    // Play plays the row right-clicked; Take Out takes out those picked.
    testing::right_click(&mut playlist, ROWS[1]);
    click(&mut playlist, "playlist-menu-play");
    assert_eq!(plays(&block, &mut playlist), "tone.m4a");
    testing::right_click(&mut playlist, ROWS[0]);
    click(&mut playlist, "playlist-menu-take-out");
    assert_eq!(rows(&mut playlist), ["1 tone.m4a", "2 clip.mp4"]);
}

#[gpui::test]
fn a_file_alone_or_a_stream_offers_only_what_it_can(cx: &mut TestAppContext) {
    let (mut cx, block, mut playlist) = playlist_of(cx, &["clip.mp4"]);
    testing::fade_over(&mut playlist, Duration::ZERO);
    testing::right_click(&mut playlist, ROWS[0]);
    for item in [
        "playlist-menu-play",
        "playlist-menu-reveal",
        "playlist-menu-copy",
    ] {
        assert!(testing::shows(&mut playlist, item), "{item}");
    }
    for item in [
        "playlist-menu-top",
        "playlist-menu-bottom",
        "playlist-menu-take-out",
    ] {
        assert!(!testing::shows(&mut playlist, item), "{item}: no playlist");
    }
    testing::press(&mut playlist, "escape escape");

    let stream = "https://radio.example/live";
    run(
        &mut cx,
        &block,
        "block.playlist.add",
        json!({"paths": [stream]}),
    );
    testing::right_click(&mut playlist, ROWS[1]);
    assert!(
        !testing::shows(&mut playlist, "playlist-menu-reveal"),
        "no file"
    );
    assert_eq!(text_in(&mut playlist, "playlist-menu-copy"), "Copy URL");
}

#[gpui::test]
fn what_is_added_goes_after_the_rows_picked(cx: &mut TestAppContext) {
    let files = ["clip.mp4", "tone.m4a"];
    let (_cx, _block, mut playlist) = playlist_of(cx, &files);
    click(&mut playlist, ROWS[0]);
    playlist.write_to_clipboard(gpui::ClipboardItem::new_string(
        "https://a.example/one".to_owned(),
    ));
    testing::press(&mut playlist, "secondary-v");
    assert_eq!(
        rows(&mut playlist),
        ["1 clip.mp4", "2 a.example/one", "3 tone.m4a"]
    );

    click(&mut playlist, "playlist-add-urls");
    playlist.simulate_input("https://a.example/two");
    testing::press(&mut playlist, "secondary-enter");
    assert_eq!(
        rows(&mut playlist),
        [
            "1 clip.mp4",
            "2 a.example/two",
            "3 a.example/one",
            "4 tone.m4a"
        ]
    );
}

#[test]
fn its_menu_offers_what_suits_the_rows_picked() {
    use Item::{Copy, Play, Reveal, TakeOut, ToBottom, ToTop};
    assert_eq!(
        items(true, 1, 0, 3, true),
        [Play, Reveal, Copy, ToTop, ToBottom, TakeOut]
    );
    assert_eq!(
        items(false, 0, 2, 3, true),
        [Copy, ToTop, ToBottom, TakeOut]
    );
    assert_eq!(
        items(true, 2, 1, 3, true),
        [Play, Reveal, Copy, TakeOut],
        "all"
    );
    assert_eq!(
        items(true, 1, 0, 1, false),
        [Play, Reveal, Copy],
        "no playlist"
    );
    assert!(items(false, 0, 0, 3, true).is_empty(), "none left");
    assert_eq!(Copy.label(1, 0), "Copy Path");
    assert_eq!(Copy.label(0, 1), "Copy URL");
    assert_eq!(Copy.label(3, 0), "Copy Paths");
    assert_eq!(Copy.label(0, 2), "Copy URLs");
    assert_eq!(Copy.label(1, 1), "Copy Paths and URLs");
}
