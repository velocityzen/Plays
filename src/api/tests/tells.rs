//! Each command tells the events it says it does (`Spec::tells`), and no
//! others: run in a world of its own, in each of the ways it's shown in,
//! while listening to everything.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc::UnboundedReceiver;
use gpui::{App, TestAppContext, VisualTestContext};
use serde_json::json;

use super::*;
use crate::api::events::{self, Event, Scope as Heard};
use crate::audio::AudioEngine;
use crate::cast::fake::FakeTarget;
use crate::cast::{Casting, Shows};
use crate::equalizer::Presets;
use crate::files::{self, Folder};
use crate::player_window::PlayerWindow;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture};
use media::output::DeviceInfo;
use ui::theme::layout::WINDOW_SIZE;

/// Commands not run here, and why. They say they tell nothing.
const NOT_RUN: [(&str, &str); 3] = [
    (
        "window.open_files",
        "it asks for files, as the test platform can't",
    ),
    ("cli.install", "it links plays into /usr/local/bin"),
    (
        "app.restart_to_update",
        "it installs an update downloaded, and starts Plays again",
    ),
];

/// What a file opened can tell as well as `opened`: the subtitle file
/// beside it, picked once the file is known, turned on. A look made as
/// the command is done, before that pick, tells these apart, after
/// `opened`; a look after it tells `opened` alone, with them on.
const PICKED_ONCE_OPENED: [&str; 2] = ["block.playback.track_changed", "block.subtitles.on"];

/// What `spec` was `heard` telling that it says it does, or that it may:
/// those it tells as a file it opens has its subtitles picked
/// (`PICKED_ONCE_OPENED`).
fn said<'a>(spec: &Spec, heard: &BTreeSet<&'a str>) -> BTreeSet<&'a str> {
    let opened = heard.contains("block.playback.opened");
    (heard.iter().copied())
        .filter(|kind| !opened || !PICKED_ONCE_OPENED.contains(kind) || spec.tells.contains(kind))
        .collect()
}

/// Whether the command `id` telling `kind` can be heard here.
fn heard_here(id: &str, kind: &str) -> bool {
    !NOT_HEARD
        .iter()
        .any(|&(not_id, event, _)| not_id == id && event == kind)
}

/// Events commands tell that can't be heard here, and why.
const NOT_HEARD: [(&str, &str, &str); 16] = [
    (
        "block.picture_in_picture.toggle",
        "block.picture_in_picture.on",
        PIP,
    ),
    (
        "block.picture_in_picture.toggle",
        "block.picture_in_picture.off",
        PIP,
    ),
    (
        "block.picture_in_picture.on",
        "block.picture_in_picture.on",
        PIP,
    ),
    (
        "block.picture_in_picture.off",
        "block.picture_in_picture.off",
        PIP,
    ),
    (
        "block.video.next_track",
        "block.playback.track_changed",
        NO_TWO_VIDEO_TRACKS,
    ),
    (
        "block.video.previous_track",
        "block.playback.track_changed",
        NO_TWO_VIDEO_TRACKS,
    ),
    (
        "block.video.select_track",
        "block.playback.track_changed",
        NO_TWO_VIDEO_TRACKS,
    ),
    (
        "window.video.next_track",
        "block.playback.track_changed",
        NO_TWO_VIDEO_TRACKS,
    ),
    (
        "window.video.previous_track",
        "block.playback.track_changed",
        NO_TWO_VIDEO_TRACKS,
    ),
    (
        "window.video.select_track",
        "block.playback.track_changed",
        NO_TWO_VIDEO_TRACKS,
    ),
    (
        "app.video.next_track",
        "block.playback.track_changed",
        NO_TWO_VIDEO_TRACKS,
    ),
    (
        "app.video.previous_track",
        "block.playback.track_changed",
        NO_TWO_VIDEO_TRACKS,
    ),
    (
        "app.video.select_track",
        "block.playback.track_changed",
        NO_TWO_VIDEO_TRACKS,
    ),
    (
        "output.set_device",
        "output.route_changed",
        "tests play no sound, so it goes nowhere",
    ),
    (
        "window.close",
        "block.console.window.off",
        "a player window is in front here, not a console window",
    ),
    (
        "window.close",
        "block.audio.equalizer.window.off",
        "a player window is in front here, not an equalizer window",
    ),
];

/// Why changing a video track can't be heard here.
const NO_TWO_VIDEO_TRACKS: &str = "no file here has two video tracks";

/// Why Picture in Picture's events can't be heard here.
const PIP: &str = "Picture in Picture is the system's";

/// What each command runs in: two player windows, the front one, in
/// front, with a file of several tracks (block 1, keys going to it) and
/// one of a picture and sound (block 2); the back one, first by number,
/// with sound alone.
struct World {
    back: String,
    device: String,
}

/// A step before listening: a command, or a change made directly.
enum Step {
    Run(Invocation),
    Do(fn(&mut App)),
}

/// A way to show what a command tells: from a world of its own, what's
/// done before listening, then the command's runs, while listening. The
/// first run must do what it does; another may find nothing left to.
struct Way {
    before: Vec<Step>,
    runs: Vec<Invocation>,
}

fn way(before: Vec<Invocation>, runs: Vec<Invocation>) -> Way {
    Way {
        before: before.into_iter().map(Step::Run).collect(),
        runs,
    }
}

fn path(name: &str) -> String {
    fixture(name).display().to_string()
}

/// Open `files` in the window in front, after those there.
fn open(files: &[&str]) -> Invocation {
    let urls: Vec<String> = files.iter().map(|file| path(file)).collect();
    Invocation::new("app.open").with_args(json!({"urls": urls}))
}

/// What `id` is run as, in `world`: the ways it's shown in are made of
/// these.
struct Plan<'a> {
    id: &'static str,
    world: &'a World,
}

impl Plan<'_> {
    /// It, aimed at what's in front.
    fn it(&self) -> Invocation {
        Invocation::new(self.id)
    }

    /// It, on the block numbered `block` in the window in front.
    fn on(&self, block: &str) -> Invocation {
        self.it().on_block(block)
    }

    fn with(&self, args: serde_json::Value) -> Invocation {
        self.it().with_args(args)
    }

    /// It, in the back window.
    fn back(&self) -> Invocation {
        self.it().in_window(self.world.back.clone())
    }

    /// Run twice, from the world as it is.
    fn twice(invocation: Invocation) -> Vec<Way> {
        vec![way(Vec::new(), vec![invocation.clone(), invocation])]
    }
}

fn command(id: &str) -> Invocation {
    Invocation::new(id)
}

/// A file of chapters, third in the front window: Opening, Middle from
/// 0.8 s and End from 1.4 s.
fn chapters() -> Invocation {
    open(&["clip-chapters.mkv"])
}

/// The first of two episodes, third in the front window: credits from
/// 2 s to its end, and the second after it in its folder.
fn episode() -> Invocation {
    let (first, _) = testing::episodes();
    Invocation::new("app.open").with_args(json!({"urls": [first.display().to_string()]}))
}

/// Seek the block keys go to to `time`.
fn at(time: f64) -> Invocation {
    command("block.playback.seek").with_args(json!({"time": time}))
}

/// Four blocks in the front window, two to a row.
fn four() -> Invocation {
    open(&["clip-ip.mkv", "clip-subs.mkv"])
}

/// The ways `spec` is shown in, in `world`: run twice from it as it is,
/// unless it turns a feature on or off, or its namespace says otherwise.
fn ways(spec: &Spec, world: &World) -> Vec<Way> {
    let plan = Plan { id: spec.id, world };
    let ways = forced_ways(&plan)
        .or_else(|| dialogue_ways(&plan))
        .or_else(|| own_equalizer_ways(&plan))
        .or_else(|| float_ways(&plan))
        .or_else(|| ab_loop_ways(&plan))
        .or_else(|| clip_ways(&plan))
        .or_else(|| switch_ways(&plan));
    if let Some(ways) = ways {
        return ways;
    }
    match spec.namespace() {
        "app" | "window" => window_ways(&plan),
        "block" => block_ways(&plan),
        "block.playback" | "window.playback" | "app.playback" => playback_ways(&plan),
        "block.playlist" => playlist_ways(&plan),
        _ => other_ways(&plan),
    }
    .unwrap_or_else(|| Plan::twice(plan.it()))
}

/// A feature's `.on` run twice from it turned off, and its `.off` from
/// it turned on: the second run finds nothing left to do.
fn switch_ways(plan: &Plan) -> Option<Vec<Way>> {
    let (feature, from) = match plan.id.rsplit_once('.')? {
        (feature, "on") => (feature, "off"),
        (feature, "off") => (feature, "on"),
        _ => return None,
    };
    let before = command(&format!("{feature}.{from}"));
    Some(vec![way(vec![before], vec![plan.it(), plan.it()])])
}

/// Forced events alone turned on and off in clip-dvdsub.mkv's VobSub,
/// shown whole in a third block in the front window, the one keys go
/// to; `.off` from them shown alone.
fn forced_ways(plan: &Plan) -> Option<Vec<Way>> {
    let (_, switch) = plan.id.split_once(".subtitles.forced.")?;
    let mut before = vec![
        open(&["clip-dvdsub.mkv"]),
        command("block.focus").on_block("3"),
        command("block.subtitles.select_track").with_args(json!({"number": 1})),
    ];
    if switch == "off" {
        before.push(command("block.subtitles.forced.on"));
    }
    Some(vec![way(before, vec![plan.it(), plan.it()])])
}

/// The dialogue boost turned on and off for sound with a center channel, in
/// a third block in the front window, the one keys go to; `.off` from it
/// turned on.
fn dialogue_ways(plan: &Plan) -> Option<Vec<Way>> {
    let (_, switch) = plan.id.split_once(".audio.dialogue_boost.")?;
    let surround = testing::surround_sound().display().to_string();
    let mut before = vec![
        command("app.open").with_args(json!({"urls": [surround]})),
        command("block.focus").on_block("3"),
    ];
    if switch == "off" {
        before.push(command("block.audio.dialogue_boost.on"));
    }
    Some(vec![way(before, vec![plan.it(), plan.it()])])
}

/// The equalizer of Settings in place of a block's own, on, which goes off, and
/// where Settings' is on, in place of none.
fn own_equalizer_ways(plan: &Plan) -> Option<Vec<Way>> {
    if !plan.id.ends_with(".audio.equalizer.use_settings") {
        return None;
    }
    let set = |key: &str| {
        let args = json!({"key": key, "value": true});
        command("app.settings.set").with_args(args)
    };
    let band = json!({"band": "125", "gain": 3});
    let own = command("block.audio.equalizer.set_band").with_args(band);
    let none = command("block.audio.equalizer.off");
    Some(vec![
        way(vec![own], vec![plan.it(), plan.it()]),
        way(vec![set("equalizer.on"), none], vec![plan.it(), plan.it()]),
    ])
}

/// A point of the A-B loop set, and set again; the loop turned on and off,
/// or its points cleared, once both are set.
fn ab_loop_ways(plan: &Plan) -> Option<Vec<Way>> {
    let (scope, name) = plan.id.split_once(".playback.ab_loop.")?;
    let ab_loop = |name: &str| command(&format!("{scope}.playback.ab_loop.{name}"));
    let mut before = vec![
        ab_loop("set_a").with_args(json!({"time": 0.0})),
        ab_loop("set_b").with_args(json!({"time": 0.5})),
    ];
    match name {
        "toggle" | "on" => {}
        "off" | "clear" => before.push(ab_loop("on")),
        _ => return None,
    }
    Some(vec![way(before, vec![plan.it(), plan.it()])])
}

/// The part between A and B saved twice, each to a file of its own; saving
/// stopped while the user is asked where to.
fn clip_ways(plan: &Plan) -> Option<Vec<Way>> {
    let save = || command("block.playback.save_clip");
    let point = |name: &str, time: f64| {
        command(&format!("block.playback.ab_loop.{name}")).with_args(json!({"time": time}))
    };
    let mut before = vec![point("set_a", 0.0), point("set_b", 0.5)];
    let runs = match plan.id {
        "block.playback.save_clip" => {
            let folder = files::test_folder("tells-clip");
            std::fs::create_dir_all(&folder).unwrap();
            ["1", "2"]
                .map(|name| plan.with(json!({"path": folder.join(name).display().to_string()})))
                .into()
        }
        "block.playback.stop_clip" => {
            before.push(save().with_args(json!({"exact": false})));
            vec![plan.it()]
        }
        _ => return None,
    };
    Some(vec![way(before, runs)])
}

/// A block floated twice, and the one block left in the grid floated: the
/// one that floated before fills the window.
fn float_ways(plan: &Plan) -> Option<Vec<Way>> {
    let args = match plan.id {
        "block.float.on" => serde_json::Value::Null,
        "block.float.set_size" => json!({"width": 40}),
        "block.float.set_position" => json!({"x": 0, "y": 0}),
        _ => return None,
    };
    let it = || plan.with(args.clone());
    Some(vec![
        way(Vec::new(), vec![it(), it()]),
        way(vec![second_floats()], vec![it().on_block("1")]),
    ])
}

/// The second block in the front window floats over the first.
fn second_floats() -> Invocation {
    command("block.float.on").on_block("2")
}

fn window_ways(plan: &Plan) -> Option<Vec<Way>> {
    let ip = || plan.with(json!({"urls": [path("clip-ip.mkv")]}));
    Some(match plan.id {
        "app.open" => vec![
            way(Vec::new(), vec![ip()]),
            // With no window open, in a new one.
            way(
                vec![
                    command("window.close").in_window(plan.world.back.clone()),
                    command("window.close"),
                ],
                vec![ip()],
            ),
        ],
        "app.equalizer.save_preset" => Plan::twice(plan.with(json!({"name": "Kitchen"}))),
        "app.equalizer.load_preset" => Plan::twice(plan.with(json!({"path": preset_file()}))),
        "app.equalizer.delete_preset" => vec![way(
            vec![
                command("block.audio.equalizer.save_preset").with_args(json!({"name": "Kitchen"})),
            ],
            vec![plan.with(json!({"preset": "Kitchen"}))],
        )],
        "app.equalizer.add_default_presets" => vec![way(
            vec![command("app.equalizer.delete_preset").with_args(json!({"preset": "Rock"}))],
            vec![plan.it()],
        )],
        "window.focus" => Plan::twice(plan.back()),
        "window.rename" => Plan::twice(plan.with(json!({"label": "Den"}))),
        "window.set_ui" => Plan::twice(plan.with(json!({"visible": []}))),
        "window.back" | "window.recent" => vec![way(vec![command("window.next")], vec![plan.it()])],
        "window.move" => Plan::twice(plan.with(json!({"position": 1}))),
        "window.show_on_screen" => Plan::twice(plan.with(json!({"screen": 1}))),
        "window.fit" | "app.fit" => Plan::twice(plan.with(json!({"fit": "fill"}))),
        _ => return None,
    })
}

fn block_ways(plan: &Plan) -> Option<Vec<Way>> {
    let third = || command("block.focus").on_block("3");
    let first = || command("block.focus").on_block("1");
    Some(match plan.id {
        "block.focus" => vec![
            way(Vec::new(), vec![plan.on("2")]),
            way(Vec::new(), vec![plan.back().on_block("1")]),
        ],
        "block.focus.left" | "block.move.left" => {
            vec![way(vec![command("block.focus.right")], vec![plan.it()])]
        }
        // Gone to the second block, then back to the first.
        "block.back" | "block.recent" => vec![way(
            vec![command("block.focus.right"), command("block.focus.left")],
            vec![plan.it()],
        )],
        "block.focus.up" | "block.move.up" => vec![way(vec![four(), third()], vec![plan.it()])],
        // From the first block, as what opens comes in front.
        "block.focus.down" | "block.move.down" => {
            vec![way(vec![four(), first()], vec![plan.it()])]
        }
        "block.zoom" => vec![
            way(Vec::new(), vec![plan.it(), plan.it()]),
            // A window's only block fills the screen.
            way(Vec::new(), vec![plan.back()]),
        ],
        "block.rename" => Plan::twice(plan.with(json!({"label": "Low"}))),
        "block.move" => {
            let last = || plan.with(json!({"position": 2}));
            vec![
                way(Vec::new(), vec![last(), last()]),
                way(vec![second_floats()], vec![last().on_block("2")]),
            ]
        }
        // The last block under a floating one, which fills the window then.
        "block.close" => vec![
            way(Vec::new(), vec![plan.it(), plan.it()]),
            way(vec![second_floats()], vec![plan.on("1")]),
        ],
        "block.close_others" => vec![
            way(Vec::new(), vec![plan.it(), plan.it()]),
            way(vec![second_floats()], vec![plan.on("2")]),
        ],
        "block.move_to_new_window" => vec![
            way(Vec::new(), vec![plan.it(), plan.it()]),
            way(vec![second_floats()], vec![plan.on("2")]),
        ],
        "block.focus.number" => Plan::twice(plan.with(json!({"number": 2}))),
        "block.move_to_window" => {
            let back = || plan.with(json!({"window": plan.world.back}));
            vec![
                way(Vec::new(), vec![back(), back()]),
                way(vec![second_floats()], vec![back().on_block("2")]),
            ]
        }
        // The block keys go to below the second, then the back window's
        // beside it, by its label, from the back window brought in front,
        // which closes.
        "block.place" => {
            let below = json!({"beside": "2", "side": "below"});
            let beside = json!({"beside": "Second", "side": "left"});
            let label = json!({"label": "Second"});
            let named = command("block.rename").with_args(label).on_block("2");
            let back = command("window.focus").in_window(plan.world.back.clone());
            vec![
                way(Vec::new(), vec![plan.with(below.clone()), plan.with(below)]),
                way(vec![named, back], vec![plan.back().with_args(beside)]),
                way(
                    vec![second_floats()],
                    vec![
                        plan.on("2")
                            .with_args(json!({"beside": "1", "side": "left"})),
                    ],
                ),
            ]
        }
        // The block keys go to with the second, then the back window's
        // with it, from the back window.
        "block.swap" => vec![
            way(Vec::new(), vec![plan.with(json!({"with": "2"}))]),
            way(
                Vec::new(),
                vec![plan.back().with_args(json!({"with": "2"}))],
            ),
            way(vec![second_floats()], vec![plan.with(json!({"with": "2"}))]),
        ],
        "block.set_ui" => Plan::twice(plan.with(json!({"visible": ["notes"]}))),
        "block.fit" => Plan::twice(plan.with(json!({"fit": "fill"}))),
        _ => return None,
    })
}

fn playback_ways(plan: &Plan) -> Option<Vec<Way>> {
    let it = || plan.it();
    let third = || plan.on("3");
    let playing = || command("block.playback.play_pause");
    // The block's on the file of chapters; the window's and every
    // window's on it among the others.
    let on_chapters = || {
        if plan.id.starts_with("block.") {
            third()
        } else {
            it()
        }
    };
    let name = plan
        .id
        .split_once(".playback.")
        .map_or(plan.id, |(_, name)| name);
    Some(match name {
        "seek" => vec![
            way(
                vec![chapters()],
                vec![on_chapters().with_args(json!({"time": 1}))],
            ),
            way(Vec::new(), vec![plan.with(json!({"time": 100}))]),
        ],
        "seek_forward" | "next_chapter" => {
            vec![way(vec![chapters()], vec![on_chapters(), on_chapters()])]
        }
        // The second shows the subtitles, which are off.
        "seek_backward" => vec![
            way(vec![chapters(), at(1.5).on_block("3")], vec![on_chapters()]),
            way(vec![at(1.5)], vec![it()]),
        ],
        "restart" | "previous_chapter" => {
            vec![way(
                vec![chapters(), at(1.5).on_block("3")],
                vec![on_chapters()],
            )]
        }
        "seek_to_percent" => vec![
            way(
                vec![chapters()],
                vec![on_chapters().with_args(json!({"percent": 50}))],
            ),
            way(Vec::new(), vec![plan.with(json!({"percent": 100}))]),
        ],
        "go_to_chapter" => vec![way(
            vec![chapters()],
            vec![on_chapters().with_args(json!({"number": 2}))],
        )],
        // Past the file of chapters' opening, paused at its start, then
        // nothing in its middle; past credits an episode ends with,
        // playing, to the next.
        "skip" => vec![
            way(
                vec![
                    chapters(),
                    command("block.playback.pause").on_block("3"),
                    at(0.0).on_block("3"),
                ],
                vec![third(), third()],
            ),
            way(
                vec![
                    episode(),
                    at(2.2).on_block("3"),
                    command("block.playback.play").on_block("3"),
                ],
                vec![third()],
            ),
        ],
        "set_speed" => Plan::twice(plan.with(json!({"speed": 1.5}))),
        // Back from faster; the second run finds it there.
        "normal_speed" => vec![way(
            vec![command(&plan.id.replace("normal_speed", "faster"))],
            vec![it(), it()],
        )],
        // Paused from playing; then played, last, as what tells it waits
        // for the file to move.
        "play_pause" => vec![
            way(vec![playing()], vec![it()]),
            way(Vec::new(), vec![it()]),
        ],
        "next_frame" | "previous_frame" => vec![way(vec![playing()], vec![it()])],
        "pause" if plan.id.starts_with("block.") => {
            vec![way(vec![playing()], vec![it(), it()])]
        }
        "pause" => vec![way(
            vec![command(&plan.id.replace("pause", "play"))],
            vec![it(), it()],
        )],
        // Paused, and playing on, as it was.
        "previous_file" | "next_file" => {
            vec![
                way(Vec::new(), vec![it()]),
                way(vec![playing()], vec![it()]),
            ]
        }
        "play_file" => {
            let file = || plan.with(json!({"path": path("clip-ip.mkv")}));
            vec![
                way(Vec::new(), vec![file()]),
                way(vec![playing()], vec![file()]),
            ]
        }
        // Where keys go, playing, or paused.
        "sync_all" => vec![
            way(vec![playing()], vec![it()]),
            way(vec![command("app.playback.play"), playing()], vec![it()]),
        ],
        _ => return None,
    })
}

/// Keys for the play button, as Settings → Shortcuts sets them.
fn hotkeys() -> serde_json::Value {
    json!({"key": "hotkeys", "value": {"block.playback.play_pause": ["ctrl-p"]}})
}

/// Notes over the video hidden, in every window and block.
fn hide_notes() -> serde_json::Value {
    json!({"key": "over_video.notes", "value": false})
}

/// From the block keys go to playing clip.mp4 and tone.m4a after its
/// own file, where there's one to play, move or take out.
fn playlist_ways(plan: &Plan) -> Option<Vec<Way>> {
    let added = || {
        command("block.playlist.add")
            .with_args(json!({"paths": [path("clip.mp4"), path("tone.m4a")]}))
    };
    Some(match plan.id {
        "block.playlist.play" => vec![way(
            vec![added()],
            vec![
                plan.with(json!({"number": 2})),
                plan.with(json!({"number": 2})),
            ],
        )],
        "block.playlist.move" => vec![way(
            vec![added()],
            vec![plan.with(json!({"from": [3], "to": 1}))],
        )],
        "block.playlist.remove" => {
            vec![way(vec![added()], vec![plan.with(json!({"numbers": [2]}))])]
        }
        "block.playlist.reveal" => Plan::twice(plan.with(json!({"numbers": [1]}))),
        "block.playlist.add" => Plan::twice(plan.with(json!({"paths": [path("clip.mp4")]}))),
        "block.playlist.save" => {
            let saved = files::test_folder("tells-playlist").join("saved.m3u8");
            Plan::twice(plan.with(json!({"path": saved.display().to_string()})))
        }
        _ => return None,
    })
}

/// A file with a preset of the equalizer.
fn preset_file() -> std::path::PathBuf {
    let folder = files::test_folder("tells-preset");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Desk.txt");
    std::fs::write(&path, "GraphicEQ: 20 3; 1000 0; 20000 0").unwrap();
    path
}

fn other_ways(plan: &Plan) -> Option<Vec<Way>> {
    let device = || json!({"device": plan.world.device});
    Some(match plan.id {
        "block.audio.set_volume" | "window.audio.set_volume" | "app.audio.set_volume" => {
            Plan::twice(plan.with(json!({"volume": 30})))
        }
        "block.video.set_zoom" | "window.video.set_zoom" | "app.video.set_zoom" => {
            Plan::twice(plan.with(json!({"zoom": 200})))
        }
        "block.audio.select_track" | "window.audio.select_track" | "app.audio.select_track" => {
            Plan::twice(plan.with(json!({"number": 2})))
        }
        "block.audio.equalizer.set_band"
        | "window.audio.equalizer.set_band"
        | "app.audio.equalizer.set_band" => {
            Plan::twice(plan.with(json!({"band": "125", "gain": 3})))
        }
        "block.audio.equalizer.set_preset"
        | "window.audio.equalizer.set_preset"
        | "app.audio.equalizer.set_preset" => Plan::twice(plan.with(json!({"preset": "Rock"}))),
        "block.audio.equalizer.save_preset" => Plan::twice(plan.with(json!({"name": "Kitchen"}))),
        "block.audio.equalizer.load_preset" => {
            Plan::twice(plan.with(json!({"path": preset_file()})))
        }
        // Shown, then none.
        "block.subtitles.select_track"
        | "window.subtitles.select_track"
        | "app.subtitles.select_track" => vec![way(
            Vec::new(),
            vec![plan.with(json!({"number": 2})), plan.with(json!({}))],
        )],
        // The first, the second, then none after the last; the last, the
        // one before, then none before the first.
        "block.subtitles.next_track"
        | "window.subtitles.next_track"
        | "app.subtitles.next_track"
        | "block.subtitles.previous_track"
        | "window.subtitles.previous_track"
        | "app.subtitles.previous_track" => {
            vec![way(Vec::new(), vec![plan.it(), plan.it(), plan.it()])]
        }
        // Added, picked; then added again, as another, picked instead.
        "block.audio.add_file" => Plan::twice(plan.with(json!({"path": path("tone.m4a")}))),
        "block.subtitles.add_file" => Plan::twice(plan.with(json!({"path": path("clip.srt")}))),
        // With subtitles to sync, shown.
        "block.subtitles.sync" => vec![way(
            vec![command("block.subtitles.select_track").with_args(json!({"number": 1}))],
            vec![plan.it()],
        )],
        "cast.to" | "cast.pair" | "cast.trust" => Plan::twice(plan.with(device())),
        "cast.stop" => vec![way(
            vec![command("cast.to").with_args(device())],
            vec![plan.it()],
        )],
        "output.set_device" | "output.set_block_device" => vec![
            way(Vec::new(), vec![plan.with(json!({"id": "speakers"}))]),
            // One not connected, waited for.
            way(
                Vec::new(),
                vec![plan.with(json!({"id": "headphones", "name": "Headphones"}))],
            ),
        ],
        "app.settings.set" => vec![
            way(
                Vec::new(),
                vec![plan.with(json!({"key": "autoplay", "value": true}))],
            ),
            way(Vec::new(), vec![plan.with(hotkeys())]),
            way(Vec::new(), vec![plan.with(hide_notes())]),
        ],
        "app.settings.reset" => vec![
            way(Vec::new(), vec![plan.with(json!({"key": "autoplay"}))]),
            way(
                vec![command("app.settings.set").with_args(hotkeys())],
                vec![plan.with(json!({"key": "hotkeys"}))],
            ),
            way(
                vec![command("app.settings.set").with_args(hide_notes())],
                vec![plan.with(json!({"key": "over_video.notes"}))],
            ),
        ],
        // The file says otherwise than the settings Plays has.
        "app.settings.reload" => vec![Way {
            before: vec![Step::Do(|cx| {
                let kept = cx.global::<Settings>().clone();
                Settings::update(cx, Save::Now, |settings| {
                    settings.autoplay = !settings.autoplay;
                    crate::hotkeys::change(settings, |hotkeys| {
                        hotkeys.add("block.playback.play_pause", "ctrl-p");
                    });
                    settings.over_video.notes = !settings.over_video.notes;
                });
                Settings::update(cx, Save::Later, |settings| *settings = kept);
            })],
            runs: vec![plan.it()],
        }],
        _ => return other_video_ways(plan),
    })
}

/// Those of the commands for the picture.
fn other_video_ways(plan: &Plan) -> Option<Vec<Way>> {
    Some(match plan.id {
        "block.video.select_track" | "window.video.select_track" | "app.video.select_track" => {
            Plan::twice(plan.with(json!({"number": 1})))
        }
        "block.video.set_tone_mapping"
        | "window.video.set_tone_mapping"
        | "app.video.set_tone_mapping" => Plan::twice(plan.with(json!({"curve": "reinhard"}))),
        "block.video.set_upscaling" | "window.video.set_upscaling" | "app.video.set_upscaling" => {
            Plan::twice(plan.with(json!({"upscaling": "nearest"})))
        }
        "block.video.set_deblocking"
        | "window.video.set_deblocking"
        | "app.video.set_deblocking" => Plan::twice(plan.with(json!({"deblocking": "strong"}))),
        "block.video.set_debanding" | "window.video.set_debanding" | "app.video.set_debanding" => {
            Plan::twice(plan.with(json!({"debanding": "strong"})))
        }
        _ => return None,
    })
}

/// Open `files` in a new player window, and wait for them to open.
fn new_window(files: &[&str], cx: &mut TestAppContext) -> PlayerWindowHandle {
    let window = cx
        .update(|cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    super::open(window, files, &mut visual);
    window
}

/// A world of its own, every window there was closed, `settings` as they
/// were set out.
fn world(settings: &Settings, device: &str, cx: &mut TestAppContext) -> World {
    // One at a time, as each is still open: a block's console and playlist
    // windows close as the block does.
    while let Some(window) = cx.windows().into_iter().next() {
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.update(|window, _| window.remove_window());
        visual.run_until_parked();
    }
    cx.update(|cx| Settings::update(cx, Save::Later, |set| *set = settings.clone()));
    let back = new_window(&["tone.m4a"], cx);
    let front = new_window(&["clip-languages.mkv", "clip.mp4"], cx);
    let mut visual = VisualTestContext::from_window(front.into(), cx);
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    let back = back
        .read_with(cx, |player_window, _| player_window.id().to_string())
        .unwrap();
    World {
        back,
        device: device.to_owned(),
    }
}

/// What a block not at rest yet is at: whether its file has opened,
/// whether it has moved since it was set to play, its frame's time, and
/// where it seeks to. While drawing changes it, it's drawn again at once.
type Restless = (bool, bool, Option<f64>, Option<f64>);

/// Each block in every window not at rest yet: its file not opened, nor
/// failed to; set to play, and not moved since; its video's first frame
/// not shown yet; or a seek or a frame step on its way.
fn restless(cx: &mut TestAppContext) -> Vec<Restless> {
    cx.update(|cx| {
        let windows = cx.windows().into_iter();
        windows
            .filter_map(PlayerWindowHandle::of)
            .filter_map(|window| window.read(cx).ok().map(PlayerWindow::all_blocks))
            .flatten()
            .filter_map(|block| {
                let block = block.read(cx);
                let player = block.player();
                let failed = player.error().is_some();
                let open = (player.is_known() && player.subtitles_settled()) || failed;
                // A file set to play is seen paused till it moves.
                let moved = !block.is_playing() || block.has_started();
                let frame = player.frame_pts();
                let video = player.info().is_some_and(|info| info.has_video);
                let unshown = video && frame.is_none() && !failed;
                let seeking = player.seeking_to();
                let restless = !open || !moved || unshown || seeking.is_some();
                restless.then_some((open, moved, frame, seeking))
            })
            .collect()
    })
}

/// Once the app is at rest, however long the machine takes: what's ready
/// has run, every file has opened, and every player has what's due now,
/// as the app's clock stands still. Every window is drawn, which the test
/// platform does only when asked: a block shows a frame, to step from,
/// only once drawn. At rest, nothing more is told until something else
/// is done.
///
/// The rest of what a command sets off is done by then too. Settings and
/// screenshots are saved on the app's executor, which runs what's ready.
/// The sound of tests plays nowhere, so no output is routed. A block
/// looks at the device it casts to, and pairing at the device it pairs
/// with, only on the app's clock. Till then, a block shows what it asked
/// the device for, which is what the fake device does.
fn settle(cx: &mut TestAppContext) {
    let mut was = None;
    loop {
        let seen = testing::changes();
        // Its blocks ticked meanwhile, so what's set to play moves.
        testing::wait_until_caught_up(cx, Duration::ZERO);
        for window in cx.windows() {
            let mut visual = VisualTestContext::from_window(window, cx);
            visual.update(|window, _| window.refresh());
            visual.run_until_parked();
        }
        let now = restless(cx);
        if now.is_empty() {
            return;
        }
        // Drawn again at once while drawing moves it on, else once a
        // thread has more.
        if was.as_ref() == Some(&now) {
            testing::wait_for_change(seen);
        }
        was = Some(now);
    }
}

/// The types of the events `listener` has heard, but commands run.
fn told(listener: &mut UnboundedReceiver<Event>) -> impl Iterator<Item = &'static str> {
    std::iter::from_fn(|| listener.try_recv().ok())
        .map(|event| event.kind)
        .filter(|&kind| kind != "app.command_run")
}

/// The events `spec` tells, in each of its ways, each in a world of its
/// own; what went wrong running it, if anything.
fn hear(
    spec: &Spec,
    settings: &Settings,
    device: &str,
    cx: &mut TestAppContext,
) -> (BTreeSet<&'static str>, Vec<String>) {
    let mut heard = BTreeSet::new();
    let mut wrong = Vec::new();
    let unseen = World {
        back: String::new(),
        device: device.to_owned(),
    };
    let count = ways(spec, &unseen).len();
    for at in 0..count {
        let world = world(settings, device, cx);
        let way = ways(spec, &world).swap_remove(at);
        for step in way.before {
            match step {
                Step::Run(invocation) => {
                    let command = invocation.command.clone();
                    if let Err(err) = cx.update(|cx| run(invocation, cx)) {
                        wrong.push(format!("{}: {command}, before, failed: {err}", spec.id));
                    }
                }
                Step::Do(change) => cx.update(change),
            }
            settle(cx);
        }
        // Listening sees what it hears from as it starts: a file set to play
        // that hasn't moved yet is seen paused, and pausing it tells nothing.
        settle(cx);
        let mut listener = cx.update(|cx| events::listen(Heard::All, false, cx));
        for (run_at, invocation) in way.runs.into_iter().enumerate() {
            let done = cx.update(|cx| run(invocation, cx));
            if let (0, Err(err)) = (run_at, done) {
                wrong.push(format!("{}, way {}: {err}", spec.id, at + 1));
            }
            settle(cx);
        }
        // The test platform doesn't quit: what quitting tells is told as
        // the socket tells it as Plays quits.
        if spec.id == "app.quit" {
            cx.update(events::quit);
        }
        // At rest, all the way tells is there to see.
        cx.update(events::look);
        heard.extend(told(&mut listener));
    }
    (heard, wrong)
}

/// Check that each command in `namespace` tells what it says it does.
fn check(namespace: &str, cx: &mut TestAppContext) {
    let _ = testing::start(cx);
    let screenshots = files::test_folder(&format!("tells-shots-{namespace}"));
    std::fs::create_dir_all(&screenshots).unwrap();
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|cx| {
        // Settings kept in a file, to reveal and read again.
        let folder = Folder::for_test(&format!("tells-{namespace}"));
        cx.set_global(Presets::load(&folder));
        cx.set_global(folder);
        Settings::update(cx, Save::Later, |settings| {
            settings.autoplay = false;
            // Each file starts at its start, with the tracks it says.
            settings.resume_files = false;
            settings.screenshots.folder = Some(screenshots.clone());
        });
        cx.set_global(Casting::local(vec![Arc::new(fake.clone())]));
        Casting::refresh(cx);
        AudioEngine::set_devices(
            vec![DeviceInfo {
                id: "speakers".into(),
                name: "Speakers".into(),
                bluetooth: false,
                built_in_speakers: false,
            }],
            cx,
        );
    });
    let settings = cx.update(|cx| cx.global::<Settings>().clone());
    let mut wrong = Vec::new();
    let specs = all().filter(|spec| spec.namespace() == namespace && !spec.query);
    for spec in specs {
        if NOT_RUN.iter().any(|&(id, _)| id == spec.id) {
            assert!(spec.tells.is_empty(), "{} isn't run to hear it", spec.id);
            continue;
        }
        let (heard, mut failed) = hear(spec, &settings, &tv.id, cx);
        wrong.append(&mut failed);
        let heard = said(spec, &heard);
        let declared: BTreeSet<&str> = spec
            .tells
            .iter()
            .copied()
            .filter(|&kind| heard_here(spec.id, kind))
            .collect();
        if heard != declared {
            wrong.push(format!(
                "{} tells {heard:?}, and says {declared:?}",
                spec.id
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_file_opened_may_tell_its_subtitles_picked_and_only_then() {
    let spec = |id| all().find(|spec| spec.id == id).unwrap();
    let picked = PICKED_ONCE_OPENED;
    // Told as well as opened, they're not what it says it tells.
    let opening = spec("app.playback.previous_file");
    let heard = BTreeSet::from(["block.playback.opened", picked[0], picked[1]]);
    assert_eq!(
        said(opening, &heard),
        BTreeSet::from(["block.playback.opened"])
    );
    // With no file opened, they are, so not saying them fails.
    let pausing = spec("block.playback.pause");
    let heard = BTreeSet::from([picked[0], picked[1]]);
    assert_eq!(said(pausing, &heard), heard);
    // Said, they're kept, a file opened or not.
    let on = spec("block.subtitles.on");
    let heard = BTreeSet::from(["block.playback.opened", picked[1]]);
    assert_eq!(said(on, &heard), heard);
}

macro_rules! namespaces {
    ($($test:ident: $namespace:literal),* $(,)?) => {
        $(
            #[gpui::test]
            fn $test(cx: &mut TestAppContext) {
                check($namespace, cx);
            }
        )*

        /// The namespaces each checked by a test of its own.
        const CHECKED: &[&str] = &[$($namespace),*];
    };
}

namespaces! {
    app_commands_tell_what_they_say: "app",
    window_commands_tell_what_they_say: "window",
    block_commands_tell_what_they_say: "block",
    block_playback_commands_tell_what_they_say: "block.playback",
    window_playback_commands_tell_what_they_say: "window.playback",
    app_playback_commands_tell_what_they_say: "app.playback",
    block_playlist_commands_tell_what_they_say: "block.playlist",
    block_audio_commands_tell_what_they_say: "block.audio",
    window_audio_commands_tell_what_they_say: "window.audio",
    app_audio_commands_tell_what_they_say: "app.audio",
    block_subtitles_commands_tell_what_they_say: "block.subtitles",
    window_subtitles_commands_tell_what_they_say: "window.subtitles",
    app_subtitles_commands_tell_what_they_say: "app.subtitles",
    block_video_commands_tell_what_they_say: "block.video",
    window_video_commands_tell_what_they_say: "window.video",
    app_video_commands_tell_what_they_say: "app.video",
    cast_commands_tell_what_they_say: "cast",
    output_commands_tell_what_they_say: "output",
    settings_commands_tell_what_they_say: "app.settings",
    cli_commands_tell_what_they_say: "cli",
}

#[test]
fn every_namespace_that_changes_anything_is_checked() {
    let mut changing: Vec<&str> = all()
        .filter(|spec| !spec.query)
        .map(Spec::namespace)
        .collect();
    changing.dedup();
    // The command line's isn't there off macOS, which has none to install.
    let here: Vec<&str> = CHECKED
        .iter()
        .copied()
        .filter(|namespace| cfg!(target_os = "macos") || *namespace != "cli")
        .collect();
    assert_eq!(changing, here);
}

#[test]
fn what_cant_be_heard_here_is_said_and_why() {
    for (id, event, why) in NOT_HEARD {
        // Picture in Picture's aren't there on a system without it.
        let Some(spec) = find(id) else {
            assert!(id.contains("picture_in_picture"), "{id} is a command");
            continue;
        };
        assert!(spec.tells.contains(&event), "{id} says it tells {event}");
        assert!(why.len() > 10);
    }
}
