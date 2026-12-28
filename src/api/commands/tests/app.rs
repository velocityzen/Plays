use std::fs;
use std::path::PathBuf;

use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use crate::api::{self, Error, Invocation};
use crate::app::about::{REPOSITORY, SPONSORS};
use crate::files::test_folder;
use crate::player_window::PlayerWindowHandle;
use crate::progress::{self, Kept, Note};
use crate::settings::{Save, Settings, SeveralFiles};
use crate::testing::{self, fixture};

#[gpui::test]
fn sponsor_plays_and_plays_on_github_open_their_pages(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    for (command, page) in [
        ("app.sponsor", SPONSORS),
        ("app.open_repository", REPOSITORY),
    ] {
        let ran = TestAppContext::update(&cx, |cx| api::run(Invocation::new(command), cx));
        cx.run_until_parked();
        assert!(ran.is_ok(), "{command}: {ran:?}");
        assert_eq!(cx.opened_url().as_deref(), Some(page), "{command}");
    }
}

/// The gallery is a debug build's alone.
#[cfg(debug_assertions)]
#[gpui::test]
fn show_components_opens_the_gallery_once(cx: &mut TestAppContext) {
    let (_, cx) = testing::start(cx);
    for _ in 0..2 {
        let done = TestAppContext::update(&cx, |cx| {
            api::run(Invocation::new("app.show_components"), cx)
        });
        cx.run_until_parked();
        assert_eq!(done, Ok(serde_json::Value::Null));
    }
    let galleries = TestAppContext::update(&cx, |cx| {
        cx.windows()
            .into_iter()
            .filter(|window| window.downcast::<ui::gallery::GalleryView>().is_some())
            .count()
    });
    assert_eq!(galleries, 1, "brought to the front, not opened again");
}

/// Run `invocation` as a deferred command does, and what it hands back,
/// once what it opened is in.
fn run(cx: &mut VisualTestContext, invocation: Invocation) -> Result<Value, Error> {
    let done = TestAppContext::update(cx, |cx| api::run(invocation, cx));
    cx.run_until_parked();
    done
}

/// The player windows open.
fn windows(cx: &VisualTestContext) -> Vec<PlayerWindowHandle> {
    let windows = cx.windows().into_iter();
    windows.filter_map(PlayerWindowHandle::of).collect()
}

/// The player window app.open's answer names.
fn opened_in(answer: &Value, cx: &VisualTestContext) -> PlayerWindowHandle {
    let id = answer["window"].as_str().expect("a window");
    (windows(cx).into_iter())
        .find(|window| {
            window
                .read_with(cx, |player_window, _| player_window.id().to_string() == id)
                .unwrap_or(false)
        })
        .unwrap_or_else(|| panic!("no window {id}"))
}

/// How many files each of `window`'s blocks plays in turn.
fn playlists(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<usize> {
    window
        .read_with(cx, |player_window, cx| {
            (player_window.all_blocks().iter())
                .map(|block| block.read(cx).playlist_len())
                .collect()
        })
        .unwrap()
}

/// Open `paths` as app.open does, given `args` too; the window they
/// opened in.
fn open(cx: &mut VisualTestContext, paths: &[PathBuf], args: Value) -> PlayerWindowHandle {
    let mut with =
        json!({"urls": paths.iter().map(|path| path.display().to_string()).collect::<Vec<_>>()});
    if let (Some(with), Value::Object(args)) = (with.as_object_mut(), args) {
        with.extend(args);
    }
    let answer = run(cx, Invocation::new("app.open").with_args(with)).unwrap();
    opened_in(&answer, cx)
}

/// Settings that open each time in a new window, several files in turn
/// in one block.
fn opening_in_new_windows(cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.open_in_new_window = true;
            s.several_files = SeveralFiles::Playlist;
        });
    });
}

#[gpui::test]
fn each_open_makes_a_window_one_file_alone_several_or_a_folder_in_turn(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    opening_in_new_windows(&mut cx);
    let here = open(&mut cx, &[fixture("clip.mp4")], Value::Null);
    assert_eq!(here, first, "the window in front, empty");

    // While that one plays.
    let alone = open(&mut cx, &[fixture("tone.m4a")], Value::Null);
    assert_ne!(alone, first);
    assert_eq!(playlists(alone, &cx), [1], "one file alone");
    let several = open(
        &mut cx,
        &[fixture("clip-ip.mkv"), fixture("tone.m4a")],
        Value::Null,
    );
    assert_eq!(playlists(several, &cx), [2], "several in turn in one block");
    let folder = test_folder("opened-in-a-new-window");
    fs::create_dir_all(&folder).unwrap();
    for (from, to) in [("clip.mp4", "1.mp4"), ("tone.m4a", "2.m4a")] {
        fs::copy(fixture(from), folder.join(to)).unwrap();
    }
    let its = open(&mut cx, &[folder], Value::Null);
    assert_eq!(playlists(its, &cx), [2], "a folder's in turn in one block");

    let all = windows(&cx);
    assert_eq!(all.len(), 4, "a window each time");
    for window in [first, alone, several, its] {
        assert!(all.contains(&window));
    }
    assert_eq!(playlists(first, &cx), [1], "the first as it was");
}

#[gpui::test]
fn opening_stays_in_the_window_with_new_windows_off_or_asked_for_none(cx: &mut TestAppContext) {
    let (first, mut cx) = testing::start(cx);
    open(&mut cx, &[fixture("clip.mp4")], Value::Null);
    // Settings as Plays starts out.
    let beside = open(&mut cx, &[fixture("tone.m4a")], Value::Null);
    assert_eq!(beside, first);
    assert_eq!(playlists(first, &cx), [1, 1], "beside the other");

    opening_in_new_windows(&mut cx);
    let asked = json!({"new_window": false});
    assert_eq!(open(&mut cx, &[fixture("clip-ip.mkv")], asked), first);
    assert_eq!(windows(&cx).len(), 1, "asked for none");

    // Asked for one, Settings or not; the window named has blocks.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.open_in_new_window = false));
    let name = first
        .read_with(&cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    let new = Invocation::new("app.open")
        .with_args(json!({"urls": [fixture("tone.m4a")], "new_window": true}))
        .in_window(name);
    let answer = run(&mut cx, new).unwrap();
    assert_ne!(opened_in(&answer, &cx), first);
    assert_eq!(windows(&cx).len(), 2);

    let wrong = run(
        &mut cx,
        Invocation::new("app.open")
            .with_args(json!({"urls": [fixture("tone.m4a")], "new_window": "yes"})),
    );
    assert!(matches!(wrong, Err(Error::BadArgs { .. })), "{wrong:?}");
    assert_eq!(windows(&cx).len(), 2, "nothing opened");
}

/// What's saved of every file is forgotten, and counted. A file that is open
/// keeps what it has, and is saved again.
#[gpui::test]
fn clearing_the_saved_file_settings_forgets_every_file(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let clear = || Invocation::new("app.clear_saved_file_settings");
    assert_eq!(run(&mut cx, clear()), Ok(json!(0)), "none saved yet");

    let clip = fixture("clip.mp4");
    let delayed = |file: &PathBuf| Note {
        file: file.clone(),
        position: 0.0,
        duration: 2.0,
        kept: Kept {
            audio_delay: 0.5,
            ..Kept::default()
        },
    };
    let gone = PathBuf::from("/videos/gone.mkv");
    let delay = |file: &PathBuf, cx: &mut VisualTestContext| {
        cx.update(|_, cx| progress::kept(file, false, cx).audio_delay)
    };
    cx.update(|_, cx| progress::note([delayed(&clip), delayed(&gone)], false, cx));
    open(&mut cx, std::slice::from_ref(&clip), Value::Null);
    // The delay of the open file, once the file is open.
    let window = windows(&cx)[0];
    let shown = |cx: &mut TestAppContext| {
        let note = window.read_with(cx, |player_window, cx| {
            player_window.all_blocks()[0].read(cx).progress(cx)
        });
        note.unwrap().map(|note| note.kept.audio_delay)
    };
    testing::wait_until(&mut cx, |cx| shown(cx).is_some());
    assert_eq!(shown(&mut cx), Some(0.5), "as it was left");

    assert_eq!(run(&mut cx, clear()), Ok(json!(2)));
    assert_eq!(delay(&clip, &mut cx), 0.0);
    assert_eq!(delay(&gone, &mut cx), 0.0);
    assert_eq!(shown(&mut cx), Some(0.5), "the open file goes on as it was");

    run(&mut cx, Invocation::new("block.close")).unwrap();
    assert_eq!(delay(&clip, &mut cx), 0.5, "saved again as it closed");
    assert_eq!(delay(&gone, &mut cx), 0.0);
}
