//! Block, window and app alike: a feature with commands for more than one
//! of a block, a window and every window has the same for each, titled
//! alike, taking the same arguments, telling what the narrower one tells,
//! and doing to each block in the window, or in every window, what the
//! block's does to one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use gpui::{App, Entity, TestAppContext, VisualTestContext};
use serde_json::{Map, Value, json};

use crate::api::args::Kind;
use crate::api::registry::{self, Spec};
use crate::api::{self, Invocation, Target};
use crate::block::Block;
use crate::player_window::{Opening, PlayerWindow, PlayerWindowHandle};
use crate::settings::{Save, Settings, SeveralFiles};
use crate::testing::{self, fixture};
use media::Source;
use media::tempo::MIN_SPEED;
use ui::theme::layout::WINDOW_SIZE;

/// What each acts on, as its ids start, from the narrowest, and the end
/// of its commands' titles.
const SCOPES: [(&str, &str); 3] = [
    ("block", ""),
    ("window", " in Window"),
    ("app", " in Every Window"),
];

/// Features under more than one whose commands aren't alike, and why.
const UNLIKE: &[(&str, &str)] = &[(
    "move",
    "a block moves about its window's grid, and a window among the windows: neither moves what's \
     in it",
)];

/// Commands that the other scopes of their feature haven't, and why.
const ONLY: &[(&str, &str)] = &[
    (
        "block.playback.sync_all",
        "it brings every block in every window to where one is: to the block's",
    ),
    (
        "block.playback.skip",
        "an intro or credits are one file's, skipped as its own button shows them",
    ),
    (
        "block.playback.stay",
        "going on to the next file is one file's, called off as its own countdown shows it",
    ),
    (
        "block.playback.save_clip",
        "a clip is one file's, saved where it is said or picked for that one",
    ),
    (
        "block.playback.stop_clip",
        "a clip is one file's, stopped as its own progress shows it",
    ),
    (
        "block.audio.add_file",
        "a file is added to the one block it's picked for, as it plays with its file alone",
    ),
    (
        "block.audio.equalizer.save_preset",
        "a preset has the bands of one block",
    ),
    (
        "block.audio.equalizer.window.toggle",
        "the window shows the equalizer of one block",
    ),
    (
        "block.audio.equalizer.window.on",
        "the window shows the equalizer of one block",
    ),
    (
        "block.audio.equalizer.window.off",
        "the window shows the equalizer of one block",
    ),
    (
        "block.audio.equalizer.load_preset",
        "a file is picked for the one block that asks for it; its preset is set for all by name",
    ),
    (
        "block.subtitles.add_file",
        "a file is added to the one block it's picked for, as it plays with its file alone",
    ),
    (
        "block.subtitles.sync",
        "it hears all of one file's sound, which takes a while, and answers with where that \
         file's subtitles show",
    ),
    (
        "block.subtitles.bigger",
        "how subtitles look is a setting every file's follow: it acts on every window",
    ),
    (
        "block.subtitles.smaller",
        "how subtitles look is a setting every file's follow: it acts on every window",
    ),
    (
        "block.subtitles.up",
        "how subtitles look is a setting every file's follow: it acts on every window",
    ),
    (
        "block.subtitles.down",
        "how subtitles look is a setting every file's follow: it acts on every window",
    ),
    (
        "block.video.copy_screenshot",
        "the clipboard has one picture, so it is that of one block",
    ),
];

/// Every feature's commands: by feature, then scope, then name within the
/// feature, such as `playback` → `window` → `loop.on`. Commands that are
/// no feature's, as `block.close`, are left out.
fn features()
-> BTreeMap<&'static str, BTreeMap<&'static str, BTreeMap<&'static str, &'static Spec>>> {
    let mut features: BTreeMap<_, BTreeMap<_, BTreeMap<_, _>>> = BTreeMap::new();
    for spec in registry::all() {
        let Some((scope, rest)) = spec.id.split_once('.') else {
            continue;
        };
        if !SCOPES.iter().any(|&(name, _)| name == scope) {
            continue;
        }
        let Some((feature, name)) = rest.split_once('.') else {
            continue;
        };
        features
            .entry(feature)
            .or_default()
            .entry(scope)
            .or_default()
            .insert(name, spec);
    }
    features
}

/// What `spec` takes, as the others must take it.
fn args(spec: &Spec) -> Vec<(&str, bool, &str)> {
    spec.args
        .iter()
        .map(|arg| (arg.name, arg.required, arg.description))
        .collect()
}

#[test]
fn a_feature_for_more_than_one_scope_has_the_same_commands_for_each() {
    let mut wrong = Vec::new();
    for (feature, scopes) in features() {
        if scopes.len() < 2 || UNLIKE.iter().any(|&(unlike, _)| unlike == feature) {
            continue;
        }
        let names = |scope: &str| -> BTreeSet<&str> {
            scopes.get(scope).map_or_else(BTreeSet::new, |specs| {
                specs
                    .iter()
                    .filter(|(_, spec)| !ONLY.iter().any(|&(id, _)| id == spec.id))
                    .map(|(&name, _)| name)
                    .collect()
            })
        };
        let all: BTreeSet<&str> = SCOPES.iter().flat_map(|&(scope, _)| names(scope)).collect();
        for (scope, _) in SCOPES {
            let has = names(scope);
            let missing: Vec<_> = all.difference(&has).collect();
            if !missing.is_empty() {
                wrong.push(format!("{scope}.{feature} hasn't {missing:?}"));
            }
        }
        for name in &all {
            let found: Vec<(&str, &Spec)> = SCOPES
                .iter()
                .filter_map(|&(scope, end)| Some((end, *scopes.get(scope)?.get(name)?)))
                .collect();
            for pair in found.windows(2) {
                let [(_, narrow), (end, wide)] = pair else {
                    continue;
                };
                let (_, block) = found[0];
                if wide.title != format!("{}{end}", block.title) {
                    wrong.push(format!(
                        "{} is titled {:?}, not {:?}",
                        wide.id,
                        wide.title,
                        format!("{}{end}", block.title)
                    ));
                }
                if args(wide) != args(narrow) {
                    wrong.push(format!(
                        "{} takes other arguments than {}",
                        wide.id, narrow.id
                    ));
                }
                let untold: Vec<_> = narrow
                    .tells
                    .iter()
                    .filter(|kind| !wide.tells.contains(kind))
                    .collect();
                if !untold.is_empty() {
                    wrong.push(format!(
                        "{} doesn't tell {untold:?}, as {} does",
                        wide.id, narrow.id
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn what_isnt_alike_is_there_and_says_why() {
    let features = features();
    for (feature, why) in UNLIKE {
        let scopes = features.get(feature).map_or(0, BTreeMap::len);
        assert!(scopes > 1, "{feature} isn't under more than one scope");
        assert!(why.len() > 20, "why {feature} isn't alike");
    }
    for (id, why) in ONLY {
        assert!(registry::find(id).is_some(), "{id} isn't a command");
        assert!(why.len() > 20, "why {id} is only its scope's");
    }
}

/// Window and app commands that don't do to each block what their block
/// command does to one, and why.
const NOT_EACH: &[(&str, &str)] = &[];

/// Block commands that change nothing seen here, and why.
const UNSEEN: &[(&str, &str)] = &[
    ("block.video.next_track", NO_TWO_VIDEO_TRACKS),
    ("block.video.previous_track", NO_TWO_VIDEO_TRACKS),
    ("block.video.select_track", NO_TWO_VIDEO_TRACKS),
    (
        "block.video.take_screenshot",
        "it saves a picture, changing nothing of the block's",
    ),
    ("block.playback.go_live", "no file here is a live stream"),
];

/// Why changing a video track can't be seen here.
const NO_TWO_VIDEO_TRACKS: &str = "no file here has two video tracks";

/// A value for each argument `spec` takes that has one to give: one past
/// the least a number may be, the last choice, the first of choices, a
/// file of sound alone.
fn sample_args(spec: &Spec) -> Value {
    let mut args = Map::new();
    for arg in spec.args {
        let value = match &arg.kind {
            Kind::Integer { min } => json!(min + 1),
            Kind::Integers { min } => json!([min + 1]),
            Kind::Number { min, max } => json!(max.map_or(min + 1.0, |max| (min + 1.0).min(max))),
            Kind::Toggle => json!(true),
            Kind::Choice(choices) => json!(choices().last()),
            Kind::Choices(choices) => json!(choices().first().into_iter().collect::<Vec<_>>()),
            Kind::Text if arg.path => json!(fixture("tone.m4a")),
            Kind::Text if arg.name == "preset" => json!("Rock"),
            Kind::Text | Kind::Texts | Kind::Any => continue,
        };
        args.insert(arg.name.into(), value);
    }
    Value::Object(args)
}

/// What `name` of `feature` is run in, and how what it does is seen.
struct Case<'a> {
    feature: &'a str,
    name: &'a str,
}

impl Case<'_> {
    fn id(&self, scope: &str) -> String {
        format!("{scope}.{}.{}", self.feature, self.name)
    }

    /// The file each window's first block plays: HDR, for video, as only
    /// it is tone mapped; a VobSub with forced events, for them; sound with
    /// a center channel, to boost it; else a file of several audio and
    /// subtitle tracks.
    fn first(&self) -> PathBuf {
        match self.feature {
            "video" => fixture("clip-hdr10.mkv"),
            "subtitles" if self.name.starts_with("forced.") => fixture("clip-dvdsub.mkv"),
            "audio" if self.name.starts_with("dialogue_boost.") => testing::surround_sound(),
            _ => fixture("clip-languages.mkv"),
        }
    }

    /// Block commands run on every block first, so that it has something
    /// to change: what it turns on turned off, and the other way round,
    /// subtitles to show forced events of, a delay, speed or picture to set
    /// back, an equalizer of its own, an A-B loop to turn on or clear, something playing to pause, as
    /// slowly as it plays, so it's in its file still when the last is
    /// paused, and a time to go back from.
    fn before(&self) -> Vec<(String, Value)> {
        let step = |name: &str, args: Value| (format!("block.{}.{name}", self.feature), args);
        let mut steps = Vec::new();
        if self.feature == "subtitles" && self.name.starts_with("forced.") {
            steps.push(step("on", Value::Null));
        }
        if self.name.starts_with("ab_loop.") && !self.name.contains("set_") {
            steps.push(step("ab_loop.set_a", json!({"time": 1.0})));
            steps.push(step("ab_loop.set_b", json!({"time": 1.5})));
        }
        let (switch, end) = self
            .name
            .rsplit_once('.')
            .map_or(("", self.name), |(switch, end)| (switch, end));
        let other = |end: &str| {
            if switch.is_empty() {
                end.to_owned()
            } else {
                format!("{switch}.{end}")
            }
        };
        match end {
            "on" => steps.push(step(&other("off"), Value::Null)),
            "off" => steps.push(step(&other("on"), Value::Null)),
            _ => {}
        }
        match self.name {
            "reset_delay" => steps.push(step("later", Value::Null)),
            "normal_speed" => steps.push(step("faster", Value::Null)),
            "pause" => {
                steps.push(step("set_speed", json!({"speed": MIN_SPEED})));
                steps.push(step("play", Value::Null));
            }
            "reset_picture" => steps.push(step("rotate_right", Value::Null)),
            "zoom_out" | "reset_zoom" | "look_left" | "look_right" | "look_up" | "look_down" => {
                steps.push(step("set_zoom", json!({"zoom": 400})));
            }
            "look_to_front" => {
                steps.push(step("set_zoom", json!({"zoom": 400})));
                steps.push(step("look_left", Value::Null));
            }
            "equalizer.use_settings" => {
                let args = json!({"band": "125", "gain": 3});
                steps.push(step("equalizer.set_band", args));
            }
            "restart" | "seek_backward" | "previous_chapter" | "previous_frame" => {
                steps.push(step("seek", json!({"time": 1.5})));
            }
            _ => {}
        }
        steps
    }

    /// Whether where a block is in its file says when it was done, not what
    /// was done: paused from playing, it's wherever it got to.
    fn timeless(&self) -> bool {
        self.name == "pause"
    }
}

/// Each player window's blocks, as `block.inspect` and each block
/// command's state say them, but for where each is among them and in the
/// windows, and where in its file one is, as it plays or as `case` says.
fn states(case: &Case, windows: &[PlayerWindowHandle], cx: &mut TestAppContext) -> Vec<Vec<Value>> {
    cx.update(|cx| {
        windows
            .iter()
            .map(|&window| {
                let blocks = window.read(cx).unwrap().all_blocks();
                blocks
                    .iter()
                    .map(|block| state(case, window, block, cx))
                    .collect()
            })
            .collect()
    })
}

fn state(case: &Case, window: PlayerWindowHandle, block: &Entity<Block>, cx: &mut App) -> Value {
    let Some(Value::Object(mut state)) = window.read(cx).unwrap().inspect_block(block, cx) else {
        panic!("a block inspected");
    };
    let target = Target {
        window: None,
        block: Some(block.read(cx).id().to_string()),
    };
    for spec in
        registry::all().filter(|spec| spec.namespace().starts_with("block") && spec.state.is_some())
    {
        let now = api::state(spec.id, &target, cx).unwrap_or_else(|err| json!(err.to_string()));
        state.insert(spec.id.into(), now);
    }
    for placed in [
        "id",
        "number",
        "front",
        "window",
        "window_title",
        "buffering",
    ] {
        state.remove(placed);
    }
    if state["playing"] == json!(true) || case.timeless() {
        for moving in [
            "position",
            "chapter",
            "skip",
            "ended",
            "block.playback.seek",
            "block.playback.go_to_chapter",
        ] {
            state.remove(moving);
        }
    }
    Value::Object(state)
}

/// The API's names for each window's blocks.
fn names(windows: &[PlayerWindowHandle], cx: &mut TestAppContext) -> Vec<Vec<String>> {
    cx.update(|cx| {
        windows
            .iter()
            .map(|window| {
                let blocks = window.read(cx).unwrap().all_blocks();
                blocks
                    .iter()
                    .map(|block| block.read(cx).id().to_string())
                    .collect()
            })
            .collect()
    })
}

/// A world of its own for `case`: two player windows, each with its first
/// file and, beside it, a file of chapters then another, played in turn,
/// every block paused at its start, then as `case` has it before; the
/// second window in front.
fn world(case: &Case, cx: &mut TestAppContext) -> Vec<PlayerWindowHandle> {
    for window in cx.windows() {
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.update(|window, _| window.remove_window());
        visual.run_until_parked();
    }
    cx.update(|cx| {
        Settings::update(cx, Save::Later, |settings| {
            *settings = Settings::default();
            settings.resume_files = false;
        })
    });
    let blocks = [
        (vec![case.first()], SeveralFiles::Together),
        (
            ["clip-chapters.mkv", "clip.mp4"].map(fixture).to_vec(),
            SeveralFiles::Playlist,
        ),
    ];
    let windows: Vec<PlayerWindowHandle> = (0..2)
        .map(|_| {
            let window = cx
                .update(|cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
                .unwrap();
            for (count, (files, several)) in blocks.iter().enumerate() {
                let sources = files
                    .iter()
                    .map(|file| Source::File(file.clone()))
                    .collect();
                let opening = Opening {
                    autoplay: Some(false),
                    several_files: Some(*several),
                    ..Opening::default()
                };
                window
                    .update(cx, |player_window, _, cx| {
                        drop(player_window.open_as(sources, opening, cx));
                    })
                    .unwrap();
                testing::wait_until(cx, |cx| {
                    cx.update(|cx| {
                        let blocks = window.read(cx).unwrap().all_blocks();
                        blocks.len() == count + 1
                            && blocks
                                .iter()
                                .all(|block| block.read(cx).player().is_known())
                    })
                });
            }
            window
        })
        .collect();
    settle(cx);
    for (command, args) in case.before() {
        for name in names(&windows, cx).into_iter().flatten() {
            run(
                Invocation::new(&command)
                    .with_args(args.clone())
                    .on_block(name),
                cx,
            );
        }
    }
    windows
}

/// Run what's left to, and draw every window, which the test platform
/// does only when asked: a block shows a frame, to step from, only once
/// drawn.
fn settle(cx: &mut TestAppContext) {
    // Once what plays has what's due, however long the machine takes.
    testing::wait_until_caught_up(cx, Duration::ZERO);
    // Again while a block's video has yet to show its first frame, or a
    // seek or frame step is on its way, as its window goes on drawing it
    // till it's there: one opening alongside others, prefetching, may
    // take a while, and a step waiting for a seek goes on a tick after
    // the seek's frame shows. Drawn again at once while drawing moves it
    // on, else once a decoder has more. And till each block knows what
    // its file holds and has picked its subtitles, from those beside it
    // too, found on a thread of their own.
    let mut was = None;
    loop {
        let seen = testing::changes();
        for window in cx.windows() {
            let mut visual = VisualTestContext::from_window(window, cx);
            visual.update(|window, _| window.refresh());
            visual.run_until_parked();
        }
        let now = drawing(cx);
        if now.is_empty() && opened(cx) {
            return;
        }
        if was.as_ref() == Some(&now) {
            testing::wait_for_change(seen);
        }
        was = Some(now);
    }
}

/// Whether each block knows what its file holds and has picked its
/// subtitles, or failed.
fn opened(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| {
        let windows = cx.windows().into_iter();
        windows
            .filter_map(PlayerWindowHandle::of)
            .filter_map(|window| window.read(cx).ok().map(PlayerWindow::all_blocks))
            .flatten()
            .all(|block| {
                let player = block.read(cx).player();
                (player.is_known() && player.subtitles_settled()) || player.error().is_some()
            })
    })
}

/// Each block its window would go on drawing: its video's first frame
/// not shown yet, or a seek or frame step on its way. Its frame's time,
/// and where it seeks to, to tell whether drawing it moved it on.
fn drawing(cx: &mut TestAppContext) -> Vec<(Option<f64>, Option<f64>)> {
    cx.update(|cx| {
        let windows = cx.windows().into_iter();
        windows
            .filter_map(PlayerWindowHandle::of)
            .filter_map(|window| window.read(cx).ok().map(PlayerWindow::all_blocks))
            .flatten()
            .filter_map(|block| {
                let player = block.read(cx).player();
                let frame = player.frame_pts();
                let unshown = player.info().is_some_and(|info| info.has_video) && frame.is_none();
                let seeking = player.seeking_to();
                (unshown || seeking.is_some()).then_some((frame, seeking))
            })
            .collect()
    })
}

/// Run `invocation`, as the command line does, and let it settle.
fn run(invocation: Invocation, cx: &mut TestAppContext) {
    // What it does, not whether it could, is what's compared.
    let _ = cx.update(|cx| api::run(invocation, cx));
    settle(cx);
}

/// What's wrong with `case`, run on each block, then in the back window,
/// then in every window, each in a world of its own.
fn reach(case: &Case, cx: &mut TestAppContext) -> Vec<String> {
    let block = registry::find(&case.id("block")).expect("a block command");
    let args = sample_args(block);
    let mut wrong = Vec::new();

    let windows = world(case, cx);
    let before = states(case, &windows, cx);
    let mut each = before.clone();
    for (in_window, names) in names(&windows, cx).into_iter().enumerate() {
        for (at, name) in names.into_iter().enumerate() {
            run(
                Invocation::new(block.id)
                    .with_args(args.clone())
                    .on_block(name),
                cx,
            );
            let now = states(case, &windows, cx);
            for (other_window, others) in now.iter().enumerate() {
                for (other, state) in others.iter().enumerate() {
                    if (other_window, other) != (in_window, at)
                        && *state != each[other_window][other]
                    {
                        wrong.push(format!(
                            "{} on block {} of window {} changed block {} of window {}",
                            block.id,
                            at + 1,
                            in_window + 1,
                            other + 1,
                            other_window + 1
                        ));
                    }
                }
            }
            each[in_window][at] = now[in_window][at].clone();
        }
    }
    let unseen = UNSEEN.iter().any(|&(unseen, _)| unseen == block.id);
    if (each == before) != unseen {
        wrong.push(if unseen {
            format!(
                "{} is seen to change a block:\n{}",
                block.id,
                differences(&before, &each)
            )
        } else {
            format!("{} changes nothing seen", block.id)
        });
    }

    for scope in ["window", "app"] {
        let Some(wide) = registry::find(&case.id(scope)) else {
            continue;
        };
        let windows = world(case, cx);
        let mut invocation = Invocation::new(wide.id).with_args(args.clone());
        let mut expected = each.clone();
        if scope == "window" {
            let back = cx.update(|cx| windows[0].read(cx).unwrap().id().to_string());
            invocation = invocation.in_window(back);
            expected[1] = before[1].clone();
        }
        run(invocation, cx);
        let now = states(case, &windows, cx);
        let not_each = NOT_EACH.iter().any(|&(not_each, _)| not_each == wide.id);
        if (now == expected) == not_each {
            wrong.push(if not_each {
                format!("{} does to each block what {} does", wide.id, block.id)
            } else {
                format!(
                    "{} doesn't do to each block what {} does:\n{}",
                    wide.id,
                    block.id,
                    differences(&expected, &now)
                )
            });
        }
    }
    wrong
}

#[gpui::test]
fn a_block_playing_on_while_others_are_run_on_is_seen_as_it_was(cx: &mut TestAppContext) {
    // Past where its file would end at its own speed, on the app's clock,
    // and into its next chapter.
    let _ = testing::start(cx);
    let case = Case {
        feature: "playback",
        name: "pause",
    };
    let windows = world(&case, cx);
    let before = states(&case, &windows, cx);
    let chapters = cx.update(|cx| windows[0].read(cx).unwrap().all_blocks()[1].clone());
    // Longer than the file of chapters is, at its own speed.
    let long = Duration::from_secs_f64(2.1);
    let mut played = Duration::ZERO;
    let on = testing::play_until(cx, |cx| {
        played += testing::STEP;
        played > long && cx.update(|cx| chapters.read(cx).chapter() == Some(1))
    });
    assert!(on, "the file of chapters played into its second chapter");
    let now = states(&case, &windows, cx);
    assert!(now == before, "{}", differences(&before, &now));
}

/// Where `now` isn't as `expected`, block by block.
fn differences(expected: &[Vec<Value>], now: &[Vec<Value>]) -> String {
    let mut said = Vec::new();
    for (in_window, (expected, now)) in expected.iter().zip(now).enumerate() {
        for (at, (expected, now)) in expected.iter().zip(now).enumerate() {
            let (Value::Object(expected), Value::Object(now)) = (expected, now) else {
                continue;
            };
            for (key, value) in expected {
                if now.get(key) != Some(value) {
                    said.push(format!(
                        "  window {} block {}: {key} is {:?}, not {value}",
                        in_window + 1,
                        at + 1,
                        now.get(key)
                    ));
                }
            }
        }
    }
    said.join("\n")
}

/// Check that each window and app command of `feature` does to each
/// block what its block command does to one.
fn check_reach(feature: &str, cx: &mut TestAppContext) {
    let _ = testing::start(cx);
    let features = features();
    let scopes = &features[feature];
    let mut wrong = Vec::new();
    for (name, spec) in &scopes["block"] {
        let wider = ["window", "app"].iter().any(|scope| {
            scopes
                .get(scope)
                .is_some_and(|specs| specs.contains_key(name))
        });
        if wider && !spec.query {
            wrong.extend(reach(&Case { feature, name }, cx));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

macro_rules! reaching {
    ($($test:ident: $feature:literal),* $(,)?) => {
        $(
            #[gpui::test]
            fn $test(cx: &mut TestAppContext) {
                check_reach($feature, cx);
            }
        )*

        /// The features each checked by a test of its own.
        const REACHING: &[&str] = &[$($feature),*];
    };
}

reaching! {
    audio_commands_reach_each_block: "audio",
    controls_commands_reach_each_block: "controls",
    fit_commands_reach_each_block: "fit",
    notes_commands_reach_each_block: "notes",
    playback_commands_reach_each_block: "playback",
    subtitles_commands_reach_each_block: "subtitles",
    top_bar_commands_reach_each_block: "top_bar",
    track_switcher_commands_reach_each_block: "track_switcher",
    ui_commands_reach_each_block: "ui",
    video_commands_reach_each_block: "video",
}

#[test]
fn every_feature_of_a_block_and_more_is_checked_to_reach_each() {
    let wider: Vec<&str> = features()
        .into_iter()
        .filter(|(_, scopes)| scopes.contains_key("block") && scopes.len() > 1)
        .map(|(feature, _)| feature)
        .filter(|feature| !UNLIKE.iter().any(|&(unlike, _)| unlike == *feature))
        .collect();
    assert_eq!(wider, REACHING);
}

#[test]
fn what_doesnt_reach_each_is_there_and_says_why() {
    for (id, why) in NOT_EACH.iter().chain(UNSEEN) {
        assert!(registry::find(id).is_some(), "{id} isn't a command");
        assert!(why.len() > 20, "why {id}");
    }
}
