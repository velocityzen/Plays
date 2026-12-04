//! The guides, `docs/lua.md` and `docs/lua-events.md`: every example in
//! them is Lua, and the scripts they name do as they say, run against a
//! Plays of the test's own.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::TestAppContext;
use mlua::Lua;
use serde_json::{Value, json};

use crate::api;
use crate::api::events::cues;
use crate::api::socket::tests::serving;
use crate::cli::tests::{playing_the_clip, plays, plays_while, step};
use crate::files;
use crate::player_window::PlayerWindowHandle;
use crate::settings::OverVideo;
use crate::testing::{self, fixture, wait_until};

const SCRIPTS: &str = include_str!("../../../../docs/lua.md");
const EVENTS: &str = include_str!("../../../../docs/lua-events.md");

/// The Lua examples in `guide`, in order.
fn examples(guide: &str) -> Vec<&str> {
    guide
        .split("```lua\n")
        .skip(1)
        .map(|rest| rest.split_once("```").expect("each example ends").0)
        .collect()
}

/// A folder of the test's own, gone as it ends.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("plays-{name}-files-{}", std::process::id()));
        let path = files::gone_as_test_ends(path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// The script named `name` in `guide`, on its first line, in the
    /// folder: its path.
    fn script(&self, guide: &str, name: &str) -> String {
        let named = format!("-- {name}:");
        let code = examples(guide)
            .into_iter()
            .find(|code| code.starts_with(&named))
            .unwrap_or_else(|| panic!("no {name}"));
        let path = self.0.join(name);
        fs::write(&path, code).unwrap();
        path.display().to_string()
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }
}

/// Open `files` in the window, waiting till it has `blocks`, each playing.
fn open(
    cx: &mut TestAppContext,
    path: &Path,
    window: PlayerWindowHandle,
    files: &[&str],
    blocks: usize,
) {
    let args = [&["open"], files].concat();
    plays(cx, path, &args);
    let opened = wait_until(cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.players().len())
            .unwrap()
            == blocks
    });
    assert!(opened, "{files:?} opened");
    let started = wait_until(cx, |cx| testing::all_started(window, blocks, cx));
    assert!(started, "{files:?} started");
}

/// Whether `times` are two, each within a frame of `time`.
fn about(times: &Value, time: f64) -> bool {
    let near = |at: &Value| at.as_f64().is_some_and(|at| (at - time).abs() < 0.1);
    times
        .as_array()
        .is_some_and(|times| times.len() == 2 && times.iter().all(near))
}

/// What `code` returns, run against the Plays at `path`.
fn returned(cx: &mut TestAppContext, path: &Path, code: &str) -> Value {
    plays(cx, path, &["--json", "do", "-e", code]).json()
}

#[test]
fn every_example_in_the_guides_is_lua() {
    let lua = Lua::new();
    for (guide, text) in [("lua.md", SCRIPTS), ("lua-events.md", EVENTS)] {
        let examples = examples(text);
        assert!(examples.len() > 4, "{guide} has examples");
        for code in examples {
            let compiled = lua.load(code).set_name(guide).into_function();
            assert!(compiled.is_ok(), "{compiled:?}\n{code}");
        }
    }
}

#[gpui::test]
fn the_scripts_the_scripts_guide_names_do_as_it_says(cx: &mut TestAppContext) {
    let (path, window, mut cx) = serving("lua-guide-scripts", cx);
    let folder = Folder::new("lua-guide-scripts");
    let (clip, other) = ("tests/fixtures/clip.mp4", "tests/fixtures/clip-one-key.mp4");
    open(&mut cx, &path, window, &[clip, other], 2);
    // Paused, so each stays where it's sought.
    plays(&mut cx, &path, &["do", "app.playback.pause"]);
    let volumes = "local v = {} for _, b in ipairs(plays.block.ls()) do \
                   v[#v + 1] = plays.block.inspect{block_id = b.id}.volume end return v";

    plays(
        &mut cx,
        &path,
        &["-b", "1", "do", "block.audio.set_volume", "volume=50"],
    );
    plays(
        &mut cx,
        &path,
        &["-b", "2", "do", "block.audio.set_volume", "volume=95"],
    );
    let louder = folder.script(SCRIPTS, "louder.lua");
    let ran = plays(&mut cx, &path, &["do", &louder]);
    assert_eq!((ran.status, ran.err.as_str()), (0, ""), "{ran:?}");
    assert_eq!(returned(&mut cx, &path, volumes), json!([60.0, 100.0]));

    let same = folder.script(SCRIPTS, "same-time.lua");
    let ran = plays(&mut cx, &path, &["--json", "do", &same, "time=1"]);
    assert!(about(&ran.json(), 1.0), "{ran:?}");
    let seek = folder.script(SCRIPTS, "seek.lua");
    let ran = plays(&mut cx, &path, &["do", &seek]);
    assert_eq!((ran.status, ran.err.as_str()), (0, ""), "{ran:?}");
    let positions = "local p = {} for _, b in ipairs(plays.block.ls()) do \
                     p[#p + 1] = plays.block.inspect{block_id = b.id}.position end return p";
    assert!(about(&returned(&mut cx, &path, positions), 0.0));

    let where_ = folder.script(SCRIPTS, "where.lua");
    let to = folder.path("where.json");
    let to_arg = format!("to={to}");
    // Long enough to save once however slow the machine, not twice.
    let ran = plays(&mut cx, &path, &["do", "--for", "1", &where_, &to_arg]);
    assert_eq!(
        (ran.status, ran.err.as_str()),
        (0, "running: 1 timer; Ctrl-C to stop\n"),
        "{ran:?}"
    );
    let written: Value = serde_json::from_str(&fs::read_to_string(&to).unwrap()).unwrap();
    let field = |name: &str| -> Value {
        let blocks = written.as_array().unwrap();
        blocks.iter().map(|block| block[name].clone()).collect()
    };
    assert_eq!(field("title"), json!(["clip.mp4", "clip-one-key.mp4"]));
    assert!(about(&field("position"), 0.0), "{written}");

    let newest = folder.script(SCRIPTS, "newest.lua");
    let videos = Folder::new("lua-guide-newest");
    fs::copy(fixture("clip.mp4"), videos.path("old.mp4")).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    fs::copy(fixture("clip.mp4"), videos.path("new.mp4")).unwrap();
    let in_folder = format!("folder={}", videos.0.display());
    let ran = plays(&mut cx, &path, &["do", &newest, &in_folder]);
    assert_eq!((ran.status, ran.err.as_str()), (0, ""), "{ran:?}");
    let files = "local f = {} for _, b in ipairs(plays.block.ls()) do f[#f + 1] = b.file end \
                 return f";
    let opened = wait_until(&mut cx, |cx| {
        let files = returned(cx, &path, files);
        files.as_array().is_some_and(|files| files.len() == 3)
    });
    assert!(opened, "the newest opened");
    assert_eq!(
        returned(&mut cx, &path, files)[2],
        json!(videos.path("new.mp4"))
    );

    let listing = folder.script(SCRIPTS, "videos.lua");
    fs::copy(fixture("tune.flac"), videos.path("tune.flac")).unwrap();
    fs::create_dir(videos.path("folder.mkv")).unwrap();
    let ran = plays(&mut cx, &path, &["--json", "do", &listing, &in_folder]);
    assert_eq!(
        ran.json(),
        json!([videos.path("new.mp4"), videos.path("old.mp4")]),
        "{ran:?}"
    );

    plays(&mut cx, &path, &["do", "app.playback.play"]);
    let playing = "local p = {} for _, b in ipairs(plays.block.ls()) do \
                   p[#p + 1] = plays.block.inspect{block_id = b.id}.playing end return p";
    assert_eq!(returned(&mut cx, &path, playing), json!([true, true, true]));
    let tidy = folder.script(SCRIPTS, "tidy.lua");
    let ran = plays(&mut cx, &path, &["do", &tidy]);
    assert_eq!((ran.status, ran.err.as_str()), (0, ""), "{ran:?}");
    assert_eq!(
        returned(&mut cx, &path, playing),
        json!([false, false, false])
    );
}

#[gpui::test]
fn the_scripts_the_events_guide_names_do_as_it_says(cx: &mut TestAppContext) {
    let (path, window, mut cx) = serving("lua-guide-events", cx);
    let folder = Folder::new("lua-guide-events");
    let (clip, other) = ("tests/fixtures/clip.mp4", "tests/fixtures/clip-one-key.mp4");
    open(&mut cx, &path, window, &[clip, other], 2);
    let playing = "local p = {} for _, b in ipairs(plays.block.ls()) do p[#p + 1] = b.playing end \
                   return p";
    plays(&mut cx, &path, &["-b", "1", "do", "block.playback.play"]);
    plays(&mut cx, &path, &["-b", "2", "do", "block.playback.pause"]);
    assert_eq!(returned(&mut cx, &path, playing), json!([true, false]));

    // The second plays, once the script listens, as slow as the machine is
    // to start it: the first pauses.
    let solo = folder.script(EVENTS, "solo.lua");
    let ran = plays_while(&mut cx, &path, &["do", "--for", "5", &solo], |cx, time| {
        if time == 0 {
            let listens = wait_until(cx, |cx| cx.update(api::events::listeners) == 1);
            assert!(listens, "it listens");
            plays(cx, &path, &["-b", "2", "do", "block.playback.play"]);
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    });
    assert_eq!(
        (ran.status, ran.err.as_str()),
        (0, "listening: 1 handler; Ctrl-C to stop\n"),
        "{ran:?}"
    );
    assert_eq!(returned(&mut cx, &path, playing), json!([false, true]));
    // Gone, so the next one's listening is its own.
    let gone = wait_until(&mut cx, |cx| cx.update(api::events::listeners) == 0);
    assert!(gone, "it stopped listening");

    let opened = folder.script(EVENTS, "opened.lua");
    let log = folder.path("opened.log");
    let to = format!("to={log}");
    let ran = plays_while(
        &mut cx,
        &path,
        &["do", "--for", "5", &opened, &to],
        |cx, time| {
            if time == 0 {
                let listens = wait_until(cx, |cx| cx.update(api::events::listeners) == 1);
                assert!(listens, "it listens");
                plays(cx, &path, &["open", "tests/fixtures/tone.m4a"]);
            }
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        },
    );
    assert_eq!(
        (ran.status, ran.err.as_str()),
        (0, "listening: 1 handler; Ctrl-C to stop\n"),
        "{ran:?}"
    );
    let logged = fs::read_to_string(&log).unwrap();
    let tone = fixture("tone.m4a").display().to_string();
    assert!(
        logged.lines().count() == 1 && logged.trim_end().ends_with(&format!(" {tone}")),
        "{logged:?}"
    );
}

#[gpui::test]
fn the_events_guides_clean_script_hides_the_panels_while_the_window_is_full_screen(
    cx: &mut TestAppContext,
) {
    let (path, window, mut cx) = serving("lua-guide-clean", cx);
    let folder = Folder::new("lua-guide-clean");
    open(&mut cx, &path, window, &["tests/fixtures/clip.mp4"], 1);
    let shown = |cx: &mut TestAppContext| {
        window
            .read_with(cx, |player_window, _| player_window.over_video())
            .unwrap()
    };

    let clean = folder.script(EVENTS, "clean.lua");
    let (mut full_screen, mut out_of_it) = (None, None);
    // Each step once the last is done, as slow as the machine is.
    let ran = plays_while(&mut cx, &path, &["do", "--for", "5", &clean], |cx, time| {
        if time == 0 {
            let listens = wait_until(cx, |cx| cx.update(api::events::listeners) == 1);
            assert!(listens, "it listens");
            plays(cx, &path, &["do", "window.full_screen.on"]);
            wait_until(cx, |cx| shown(cx) == OverVideo::NONE);
            full_screen = Some(shown(cx));
            plays(cx, &path, &["do", "window.full_screen.off"]);
            wait_until(cx, |cx| shown(cx) == OverVideo::default());
            out_of_it = Some(shown(cx));
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    });
    assert_eq!(
        (ran.status, ran.err.as_str()),
        (0, "listening: 2 handlers; Ctrl-C to stop\n"),
        "{ran:?}"
    );
    assert_eq!(full_screen, Some(OverVideo::NONE), "none in full screen");
    assert_eq!(out_of_it, Some(OverVideo::default()), "all once out of it");
}

#[gpui::test]
fn the_cue_the_events_guide_sets_pauses_the_block_at_its_frame(cx: &mut TestAppContext) {
    let (path, window, mut cx) = serving("lua-guide-cue", cx);
    let folder = Folder::new("lua-guide-cue");
    playing_the_clip(&mut cx, &path, window);
    let id = window
        .read_with(&cx, |player_window, cx| {
            player_window.players()[0].read(cx).id()
        })
        .unwrap();
    // Played from its start once the script has set its cue, as slow as
    // the machine is to start it: played as it starts, the block may be
    // past the frame as the cue is set, which then waits for it to come
    // again.
    plays(&mut cx, &path, &["do", "block.playback.pause"]);
    plays(&mut cx, &path, &["do", "block.playback.seek", "time=0"]);
    let stop_at = folder.script(EVENTS, "stop-at.lua");
    let ran = plays_while(
        &mut cx,
        &path,
        &["do", "--for", "10", &stop_at, "frame=30"],
        |cx, time| {
            if time == 0 {
                let set = wait_until(cx, |cx| cx.update(|cx| cues::watched(id, cx)));
                assert!(set, "it set its cue");
                let played = plays(cx, &path, &["do", "block.playback.play"]);
                assert_eq!(played.status, 0, "{played:?}");
            }
            step(cx);
        },
    );
    let (listening, paused) = ran.err.split_once('\n').unwrap_or_default();
    assert_eq!(
        (ran.status, listening),
        (0, "listening: 1 handler; Ctrl-C to stop"),
        "its one handler run, it ends: {ran:?}"
    );
    // The frame it was at as it ticked there: the thirtieth, or past it
    // as long as the machine took between ticks.
    let frame = paused
        .strip_prefix("paused at frame ")
        .and_then(|rest| rest.split_once(','))
        .and_then(|(frame, _)| frame.parse::<u32>().ok());
    assert!(frame.is_some_and(|frame| frame >= 30), "{ran:?}");
    let block = returned(
        &mut cx,
        &path,
        "local b = plays.block.inspect() return {playing = b.playing, position = b.position}",
    );
    assert_eq!(block["playing"], json!(false));
    assert!(block["position"].as_f64().unwrap() >= 1.2, "{block}");
}
