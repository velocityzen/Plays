use std::fs;
use std::path::PathBuf;

use gpui::{AnyWindowHandle, App, Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::app::{keep_progress, open_at_launch, set_up_for_tests};
use crate::block::Block;
use crate::player_window::PlayerWindow;
use crate::settings::Save;
use crate::testing::{fixture, wait_until};
use media::Source;
use ui::theme::layout::WINDOW_SIZE;

/// Plays as it starts with `folder`, before it opens a window.
fn launch(folder: &Folder, cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(folder.clone());
        set_up_for_tests(cx);
        keep_progress(cx);
    });
}

fn path(folder: &Folder) -> PathBuf {
    folder.file(FILE).unwrap()
}

fn read(folder: &Folder) -> Value {
    serde_json::from_str(&fs::read_to_string(path(folder)).unwrap()).unwrap()
}

/// The names of the files of each window, frontmost window last.
fn files_open(cx: &mut TestAppContext) -> Vec<Vec<String>> {
    cx.run_until_parked();
    let mut windows = cx.update(|cx| windows::front_to_back(cx));
    windows.reverse();
    files_of(windows, cx)
}

/// The names of the files of each of `windows`.
fn files_of(windows: Vec<AnyWindowHandle>, cx: &mut TestAppContext) -> Vec<Vec<String>> {
    let title = |block: &Entity<Block>, cx: &App| {
        let summary = block.read(cx).summary();
        summary["title"].as_str().unwrap().to_owned()
    };
    let files = |window: AnyWindowHandle| {
        let window = PlayerWindowHandle::of(window).expect("a player window");
        window
            .read_with(cx, |player_window, cx| {
                let blocks = player_window.all_blocks();
                blocks.iter().map(|block| title(block, cx)).collect()
            })
            .unwrap()
    };
    windows.into_iter().map(files).collect()
}

/// Opens a window in front with `names`.
fn open(names: &[&str], cx: &mut TestAppContext) -> PlayerWindowHandle {
    let window = cx
        .update(|cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let paths = names.iter().map(|name| fixture(name)).collect();
    window
        .update(cx, |player_window, window, cx| {
            window.activate_window();
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    cx.run_until_parked();
    window
}

/// Two windows, saved as Plays quits.
fn two_windows(name: &str, cx: &mut TestAppContext) -> Folder {
    let folder = Folder::for_test(name);
    let mut before = cx.new_app();
    launch(&folder, &mut before);
    open(&["clip.mp4", "tone.m4a"], &mut before);
    open(&["clip-ip.mkv"], &mut before);
    before.quit();
    folder
}

#[gpui::test]
fn the_windows_of_the_last_time_come_back(cx: &mut TestAppContext) {
    let folder = two_windows("session-back", cx);
    launch(&folder, cx);
    cx.update(|cx| open_at_launch(Vec::new(), cx));
    assert_eq!(
        files_open(cx),
        [vec!["clip.mp4", "tone.m4a"], vec!["clip-ip.mkv"]]
    );
    // And as they are saved again.
    let first = read(&folder);
    cx.update(|cx| note(Saving::Quitting, cx));
    cx.run_until_parked();
    let mut again = read(&folder);
    let mut before = first;
    for session in [&mut before, &mut again] {
        for window in session["windows"].as_array_mut().unwrap() {
            for block in window["window"]["blocks"].as_array_mut().unwrap() {
                block["suspect"] = json!(false);
            }
        }
    }
    assert_eq!(again, before);
}

/// The window that opened first is in front, and is the second by number.
#[gpui::test]
fn windows_keep_their_numbers_and_their_order(cx: &mut TestAppContext) {
    let folder = Folder::for_test("session-numbers");
    let files = ["clip.mp4", "tone.m4a", "clip-ip.mkv"];
    let mut before = cx.new_app();
    launch(&folder, &mut before);
    let first = open(&files[..1], &mut before);
    open(&files[1..2], &mut before);
    let last = open(&files[2..], &mut before);
    before.update(|cx| {
        windows::move_to(first.into(), 1, cx);
        windows::activate(first.into(), cx);
    });
    before.run_until_parked();
    // Stacked above it all the same, as one in a Space of its own is.
    before.update(|cx| windows::note_front(last.into(), cx));
    before.quit();

    launch(&folder, cx);
    cx.update(|cx| open_at_launch(Vec::new(), cx));
    assert_eq!(
        files_open(cx),
        [["tone.m4a"], ["clip-ip.mkv"], ["clip.mp4"]]
    );
    let numbered = cx.update(|cx| windows::players(cx));
    let numbered = files_of(numbered, cx);
    assert_eq!(numbered, [["tone.m4a"], ["clip.mp4"], ["clip-ip.mkv"]]);
}

/// Three windows, the two at the back in full screen, saved as Plays quits.
fn two_in_full_screen(name: &str, cx: &mut TestAppContext) -> Folder {
    let folder = Folder::for_test(name);
    let mut before = cx.new_app();
    launch(&folder, &mut before);
    for file in ["clip.mp4", "clip-ip.mkv"] {
        open(&[file], &mut before)
            .update(&mut before, |_, window, _| window.toggle_fullscreen())
            .unwrap();
    }
    open(&["tone.m4a"], &mut before);
    before.quit();
    folder
}

/// The windows with `names`, with a context each.
fn windows_of<const N: usize>(names: [&str; N], cx: &mut TestAppContext) -> [VisualTestContext; N] {
    let windows = cx.update(|cx| cx.windows());
    names.map(|name| {
        let window = (windows.iter())
            .find(|&&window| files_of(vec![window], cx) == [[name]])
            .expect("a window with the file");
        VisualTestContext::from_window(*window, cx)
    })
}

/// Whether the window is full screen, or on its way there.
fn full_screen(cx: &mut VisualTestContext) -> (bool, bool) {
    cx.run_until_parked();
    cx.update(|window, _| (window.is_fullscreen(), window.is_entering_fullscreen()))
}

/// macOS takes a window to a Space of its own only once no other is on its
/// way, and puts it in front.
#[gpui::test]
fn windows_go_full_screen_one_after_the_other(cx: &mut TestAppContext) {
    let folder = two_in_full_screen("session-full-screen", cx);
    launch(&folder, cx);
    cx.set_slow_fullscreen();
    cx.update(|cx| open_at_launch(Vec::new(), cx));
    let [mut first, mut second, mut front] =
        windows_of(["clip.mp4", "clip-ip.mkv", "tone.m4a"], cx);
    assert_eq!(full_screen(&mut first), (false, true));
    assert_eq!(full_screen(&mut second), (false, false), "it waits");
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| note(Saving::Quitting, cx));
        cx.run_until_parked();
        read(&folder)["windows"][0]["window"]["shown"].clone()
    };
    assert_eq!(shown(cx), json!("full_screen"), "also on its way there");
    first.update(|window, _| window.activate_window());
    first.finish_fullscreen(false);
    assert_eq!(full_screen(&mut first), (true, false));
    assert_eq!(full_screen(&mut second), (false, true));
    second.update(|window, _| window.activate_window());
    second.finish_fullscreen(false);
    assert_eq!(full_screen(&mut second), (true, false));
    assert_eq!(full_screen(&mut front), (false, false));
    assert!(front.update(|window, _| window.is_window_active()), "again");
}

/// One that macOS refuses, or that is closed on its way, keeps no other from
/// going.
#[gpui::test]
fn a_window_that_does_not_get_to_full_screen_holds_up_no_other(cx: &mut TestAppContext) {
    let folder = two_in_full_screen("session-refused", cx);
    for closed in [false, true] {
        let mut app = cx.new_app();
        launch(&folder, &mut app);
        app.set_slow_fullscreen();
        app.update(|cx| open_at_launch(Vec::new(), cx));
        let [mut first, mut second] = windows_of(["clip.mp4", "clip-ip.mkv"], &mut app);
        assert_eq!(full_screen(&mut first), (false, true));
        match closed {
            true => first.update(|window, _| window.remove_window()),
            false => first.finish_fullscreen(true),
        }
        assert_eq!(full_screen(&mut second), (false, true));
    }
}

/// Where it takes no time, all go at once.
#[gpui::test]
fn windows_go_full_screen_at_once_where_it_takes_no_time(cx: &mut TestAppContext) {
    let folder = two_in_full_screen("session-at-once", cx);
    launch(&folder, cx);
    let windows = cx.update(|cx| {
        open_at_launch(Vec::new(), cx);
        cx.windows()
    });
    let full: Vec<bool> = (windows.into_iter())
        .map(|window| full_screen(&mut VisualTestContext::from_window(window, cx)).0)
        .collect();
    assert_eq!(full, [true, true, false]);
}

/// Also one that the system put in front as it went full screen.
#[gpui::test]
fn the_window_in_front_is_there_again_after_the_others_went_full_screen(cx: &mut TestAppContext) {
    let folder = two_in_full_screen("session-front", cx);
    launch(&folder, cx);
    let front = cx.update(|cx| {
        let back = bring_back(cx).expect("the windows");
        let front = back.front;
        let (first, _) = back.full_screen[0];
        first
            .update(cx, |_, window, _| window.activate_window())
            .unwrap();
        back.go_full_screen(front, cx);
        front
    });
    cx.run_until_parked();
    let mut front = VisualTestContext::from_window(front.into(), cx);
    assert!(front.update(|window, _| window.is_window_active()));
}

#[gpui::test]
fn files_given_at_launch_open_in_a_window_of_their_own_in_front(cx: &mut TestAppContext) {
    let folder = two_windows("session-files", cx);
    launch(&folder, cx);
    let source = Source::File(fixture("clip.mp4"));
    cx.update(|cx| open_at_launch(vec![source], cx));
    let open = files_open(cx);
    assert_eq!(open.len(), 3);
    assert!(open.contains(&vec!["clip.mp4".to_owned()]), "{open:?}");
    assert!(open.contains(&vec!["clip-ip.mkv".to_owned()]), "{open:?}");
}

#[gpui::test]
fn an_empty_window_opens_only_with_nothing_to_bring_back(cx: &mut TestAppContext) {
    let folder = Folder::for_test("session-empty");
    launch(&folder, cx);
    cx.update(|cx| open_at_launch(Vec::new(), cx));
    assert_eq!(files_open(cx), [Vec::<String>::new()]);
}

/// Windows come back whether an empty one opens at launch or not.
#[gpui::test]
fn windows_come_back_without_an_empty_window_at_launch(cx: &mut TestAppContext) {
    let folder = two_windows("session-no-empty", cx);
    launch(&folder, cx);
    cx.update(|cx| {
        Settings::update(cx, Save::Later, |s| s.empty_window_at_launch = false);
        open_at_launch(Vec::new(), cx);
    });
    assert_eq!(files_open(cx).len(), 2);
}

#[gpui::test]
fn a_damaged_file_opens_an_empty_window(cx: &mut TestAppContext) {
    let damaged = [
        "",
        "{",
        "[1, 2]",
        r#"{"windows": 3}"#,
        r#"{"windows": [{"number": 0, "window": {"blocks": "clip.mp4"}}]}"#,
        r#"{"windows": [{"number": 0, "window": {"blocks": [{"source": 7, "volume": 1}]}}]}"#,
    ];
    for (at, text) in damaged.into_iter().enumerate() {
        let folder = Folder::for_test(&format!("session-damaged-{at}"));
        let file = path(&folder);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        let mut app = cx.new_app();
        launch(&folder, &mut app);
        app.update(|cx| open_at_launch(Vec::new(), cx));
        assert_eq!(files_open(&mut app), [Vec::<String>::new()], "{text:?}");
        app.quit();
    }
}

#[gpui::test]
fn a_window_that_was_closed_does_not_come_back(cx: &mut TestAppContext) {
    let folder = Folder::for_test("session-closed");
    let mut before = cx.new_app();
    launch(&folder, &mut before);
    let closed = open(&["clip.mp4"], &mut before);
    before.update(|cx| note(Saving::Running, cx));
    before.run_until_parked();
    assert_eq!(read(&folder)["windows"].as_array().unwrap().len(), 1);
    closed
        .update(&mut before, |_, window, _| window.remove_window())
        .unwrap();
    before.run_until_parked();
    before.quit();

    launch(&folder, cx);
    cx.update(|cx| open_at_launch(Vec::new(), cx));
    assert_eq!(files_open(cx), [Vec::<String>::new()], "an empty window");
}

#[gpui::test]
fn turned_off_nothing_is_saved_or_comes_back(cx: &mut TestAppContext) {
    let folder = two_windows("session-off", cx);
    launch(&folder, cx);
    cx.update(|cx| {
        Settings::update(cx, Save::Later, |s| s.bring_back_windows = false);
        open_at_launch(Vec::new(), cx);
    });
    assert_eq!(files_open(cx), [Vec::<String>::new()], "an empty window");
    open(&["clip.mp4"], cx);
    cx.update(|cx| note(Saving::Running, cx));
    cx.run_until_parked();
    assert!(!path(&folder).exists(), "nothing of it stays on the disk");

    // Turned on again, what is open is saved.
    cx.update(|cx| {
        Settings::update(cx, Save::Later, |s| s.bring_back_windows = true);
        note(Saving::Running, cx);
    });
    cx.run_until_parked();
    assert_eq!(read(&folder)["windows"].as_array().unwrap().len(), 1);
}

/// Plays ends as it opens the windows: the next launch opens none of their
/// files, as any of them can be why, and still brings the windows back.
#[gpui::test]
fn files_that_ended_plays_at_launch_are_not_opened_again(cx: &mut TestAppContext) {
    let folder = two_windows("session-crash", cx);
    let mut crashed = cx.new_app();
    launch(&folder, &mut crashed);
    crashed.update(|cx| open_at_launch(Vec::new(), cx));
    // On the disk before the first file opened, and not later by a task.
    let suspects = fs::read_to_string(path(&folder)).unwrap();
    crashed.quit();
    fs::write(path(&folder), &suspects).unwrap();
    assert_eq!(
        suspects.matches(r#""suspect": true"#).count(),
        3,
        "{suspects}"
    );

    launch(&folder, cx);
    cx.update(|cx| open_at_launch(Vec::new(), cx));
    assert_eq!(files_open(cx).len(), 2);
    let windows = cx.update(|cx| windows::front_to_back(cx));
    let blocks: Vec<_> = windows
        .into_iter()
        .filter_map(PlayerWindowHandle::of)
        .flat_map(|window| {
            window
                .read_with(cx, |player_window, _| player_window.all_blocks())
                .unwrap()
        })
        .collect();
    assert_eq!(blocks.len(), 3);
    for block in blocks {
        assert!(block.read_with(cx, |block, _| block.is_held()));
    }
}

/// A file that was open for a while is not why Plays ended.
#[gpui::test]
fn files_open_for_a_while_open_again_after_a_crash(cx: &mut TestAppContext) {
    let folder = Folder::for_test("session-trusted");
    let mut crashed = cx.new_app();
    launch(&folder, &mut crashed);
    let window = open(&["clip.mp4"], &mut crashed);
    let mut visual = VisualTestContext::from_window(window.into(), &crashed);
    wait_until(&mut visual, |cx| {
        window
            .read_with(cx, |player_window, cx| {
                let blocks = player_window.all_blocks();
                blocks.len() == 1 && blocks[0].read(cx).player().is_known()
            })
            .unwrap()
    });
    let suspect = |cx: &mut TestAppContext| {
        cx.update(|cx| note(Saving::Running, cx));
        cx.run_until_parked();
        read(&folder)["windows"][0]["window"]["blocks"][0]["suspect"].clone()
    };
    assert_eq!(suspect(&mut crashed), json!(true));
    assert_eq!(suspect(&mut crashed), json!(false));
}

/// The tick that saves the positions saves the windows, and writes nothing
/// while nothing changes.
#[gpui::test]
fn the_windows_are_saved_from_time_to_time(cx: &mut TestAppContext) {
    let folder = Folder::for_test("session-ticks");
    launch(&folder, cx);
    open(&["clip.mp4"], cx);
    cx.executor().advance_clock(crate::progress::SAVE_EVERY);
    cx.run_until_parked();
    assert_eq!(read(&folder)["windows"].as_array().unwrap().len(), 1);

    // Trusted by now, it changes no more.
    for _ in 0..2 {
        cx.update(|cx| note(Saving::Running, cx));
        cx.run_until_parked();
    }
    fs::remove_file(path(&folder)).unwrap();
    cx.update(|cx| note(Saving::Running, cx));
    cx.run_until_parked();
    assert!(!path(&folder).exists(), "not written again");
}
