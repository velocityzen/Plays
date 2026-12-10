//! `subtitles`: a block's subtitles, and how every file's look; and every
//! block's in a window, or in every window.

use gpui::{AppContext as _, Context};
use serde_json::{Value, json};

use super::{ADD_FILE, Switch, add_file, select_track, select_tracks};
use crate::api;
use crate::api::Error;
use crate::api::args::{Arg, Kind};
use crate::api::events::EventKind;
use crate::api::registry::Outcome;
use crate::api::registry::Spec;
use crate::api::target;
use crate::block::Block;
use crate::media::fitting::Speed;
use crate::media::tracks::TrackKind;
use crate::settings::{
    SUBTITLE_POSITION_RANGE, SUBTITLE_SIZE_RANGE, Save, Settings, SubtitleStyle,
};

/// How far the delay commands move the subtitles.
const DELAY_STEP: f64 = 0.1;
/// How much bigger or smaller the size commands make them.
const SIZE_STEP: f32 = 0.1;
/// How far up or down the height commands move them.
const HEIGHT_STEP: f32 = 0.01;

pub const COMMANDS: &[Spec] = &[
    Spec::block(
        "block.subtitles.next_track",
        "Next Subtitles",
        "Show the file's next subtitles, and none after the last.",
        |player, _, cx| player.next_track(TrackKind::Subtitle, cx),
    )
    .tells(&[
        "block.playback.track_changed",
        "block.subtitles.on",
        "block.subtitles.off",
    ])
    .keywords(&["captions", "language", "track"])
    .keys(&["s"]),
    Spec::block(
        "block.subtitles.previous_track",
        "Previous Subtitles",
        "Show the file's subtitles before these, the last after none.",
        |player, _, cx| player.previous_track(TrackKind::Subtitle, cx),
    )
    .tells(&[
        "block.playback.track_changed",
        "block.subtitles.on",
        "block.subtitles.off",
    ])
    .keywords(&["captions", "language", "track"])
    .keys(&["shift-s"]),
    Spec::block_with(
        "block.subtitles.select_track",
        "Pick Subtitles",
        "Show one of the file's subtitles, or none.",
        TRACK,
        |args, player, _, cx| select_track(args, TrackKind::Subtitle, player, cx),
    )
    .tells(&[
        "block.playback.track_changed",
        "block.subtitles.on",
        "block.subtitles.off",
    ])
    .keywords(&["captions", "language", "track", "off"])
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| json!(player.picked(TrackKind::Subtitle)))
    }),
    Spec::block_with(
        "block.subtitles.add_file",
        "Add Subtitle File…",
        "Show the subtitles of another file, wherever it is and whatever it's called: a \
         track of its own after the file's, picked, named as its name says, as those beside \
         a file are. It's kept with the file, and added again as the file opens again. With \
         no path, it asks for one.",
        ADD_FILE,
        |args, player, _, cx| add_file(args, TrackKind::Subtitle, player, cx),
    )
    .tells(&["block.playback.track_changed", "block.subtitles.on"])
    .keywords(&["captions", "srt", "external", "load", "open"]),
    Spec::block(
        "block.subtitles.toggle",
        "Show/Hide Subtitles",
        "Hide the subtitles showing, or show the ones hidden.",
        |player, _, cx| player.turn_subtitles(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&[
        "block.subtitles.on",
        "block.subtitles.off",
        "block.playback.track_changed",
    ])
    .keywords(&["captions", "off", "on"])
    .keys(&["secondary-s"])
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| json!(player.shows_subtitles()))
    }),
    Spec::block(
        "block.subtitles.on",
        "Show Subtitles",
        "Show the subtitles hidden, or the file's first, unless some show already.",
        |player, _, cx| player.turn_subtitles(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.subtitles.on", "block.playback.track_changed"])
    .keywords(&["captions", "on"]),
    Spec::block(
        "block.subtitles.off",
        "Hide Subtitles",
        "Hide the subtitles showing, unless none show.",
        |player, _, cx| player.turn_subtitles(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.subtitles.off", "block.playback.track_changed"])
    .keywords(&["captions", "off", "none"]),
    Spec::block(
        "block.subtitles.forced.toggle",
        "Forced Subtitles Only",
        "Show only the forced events of the bitmap subtitles showing, such as a film's foreign lines, or all of them again.",
        |player, _, cx| player.turn_forced(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.subtitles.forced.on", "block.subtitles.forced.off"])
    .keywords(&["captions", "foreign", "pgs", "vobsub"])
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| json!(player.shows_forced_alone()))
    }),
    Spec::block(
        "block.subtitles.forced.on",
        "Show Forced Subtitles Only",
        "Show only the forced events of the bitmap subtitles showing, unless only those show already.",
        |player, _, cx| player.turn_forced(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.subtitles.forced.on"])
    .keywords(&["captions", "foreign", "pgs", "vobsub"]),
    Spec::block(
        "block.subtitles.forced.off",
        "Show All Subtitles",
        "Show all the events of the bitmap subtitles showing, unless all show already.",
        |player, _, cx| player.turn_forced(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.subtitles.forced.off"])
    .keywords(&["captions", "foreign", "pgs", "vobsub"]),
    Spec::block(
        "block.subtitles.bigger",
        "Bigger Subtitles",
        "Make every file's subtitles bigger.",
        |player, _, cx| change_size(player, SIZE_STEP, cx),
    )
    .tells(&["app.settings.changed"])
    .keywords(&["captions", "size", "larger", "font"])
    .keys(&["="]),
    Spec::block(
        "block.subtitles.smaller",
        "Smaller Subtitles",
        "Make every file's subtitles smaller.",
        |player, _, cx| change_size(player, -SIZE_STEP, cx),
    )
    .tells(&["app.settings.changed"])
    .keywords(&["captions", "size", "font"])
    .keys(&["-"]),
    Spec::block(
        "block.subtitles.up",
        "Move Subtitles Up",
        "Show every file's subtitles higher up.",
        |player, _, cx| change_height(player, HEIGHT_STEP, cx),
    )
    .tells(&["app.settings.changed"])
    .keywords(&["captions", "position", "raise"])
    .keys(&["r"]),
    Spec::block(
        "block.subtitles.down",
        "Move Subtitles Down",
        "Show every file's subtitles lower down.",
        |player, _, cx| change_height(player, -HEIGHT_STEP, cx),
    )
    .tells(&["app.settings.changed"])
    .keywords(&["captions", "position", "lower"])
    .keys(&["f"]),
    Spec::block(
        "block.subtitles.earlier",
        "Subtitles Earlier",
        "Show the block's subtitles a little earlier.",
        |player, _, cx| player.shift_subtitles(-DELAY_STEP, cx),
    )
    .keywords(&["captions", "delay", "sync", "offset"])
    .keys(&["a"]),
    Spec::block(
        "block.subtitles.later",
        "Subtitles Later",
        "Show the block's subtitles a little later.",
        |player, _, cx| player.shift_subtitles(DELAY_STEP, cx),
    )
    .keywords(&["captions", "delay", "sync", "offset"])
    .keys(&["d"]),
    Spec::block(
        "block.subtitles.reset_delay",
        "Reset Subtitle Delay",
        "Show the block's subtitles at their own times again, as they're timed and with no \
         delay.",
        |player, _, cx| player.reset_subtitle_sync(cx),
    )
    .keywords(&["captions", "sync", "offset", "speed"])
    .keys(&["shift-backspace"]),
    Spec::block_with(
        "block.subtitles.sync",
        "Sync Subtitles to Sound",
        "Fit the block's subtitles showing to where people speak in its sound: sped up or \
         slowed down where they were timed for a video of another frame rate, then as much \
         later or earlier as they're off, as their delay. It hears all of the sound, which \
         takes a while. A file's subtitles, not a stream's, and not captions. Reset \
         Subtitle Delay puts them back.",
        &[],
        |_, player, _, cx| sync(player, cx),
    )
    .returns(
        "{speed: {from, to} or null, delay}: where it shows them, once it's done: the frame \
         rates they were timed for and the video's, or null as they're timed, and the delay \
         in seconds.",
    )
    .keywords(&["captions", "delay", "offset", "speed", "frame rate", "drift", "automatic"]),
    Spec::blocks(
        "window.subtitles.next_track",
        "Next Subtitles in Window",
        "Show the next subtitles of every file in the window, and none after the last.",
        |players, cx| players.each(cx, |player, cx| player.next_track(TrackKind::Subtitle, cx)),
    )
    .tells(&[
        "block.playback.track_changed",
        "block.subtitles.on",
        "block.subtitles.off",
    ])
    .keywords(&["every", "all", "captions", "language", "track"]),
    Spec::blocks(
        "window.subtitles.previous_track",
        "Previous Subtitles in Window",
        "Show the subtitles before these of every file in the window, the last after none.",
        |players, cx| {
            players.each(cx, |player, cx| {
                player.previous_track(TrackKind::Subtitle, cx)
            })
        },
    )
    .tells(&[
        "block.playback.track_changed",
        "block.subtitles.on",
        "block.subtitles.off",
    ])
    .keywords(&["every", "all", "captions", "language", "track"]),
    Spec::blocks_with(
        "window.subtitles.select_track",
        "Pick Subtitles in Window",
        "Show subtitles of every file in the window that has them, or none.",
        TRACK,
        |args, players, cx| select_tracks(args, TrackKind::Subtitle, players, cx),
    )
    .tells(&[
        "block.playback.track_changed",
        "block.subtitles.on",
        "block.subtitles.off",
    ])
    .keywords(&["every", "all", "captions", "language", "track", "off"]),
    Spec::blocks(
        "window.subtitles.toggle",
        "Show/Hide Subtitles in Window",
        "Hide the subtitles of every file in the window if each that has some shows them, else show them in all.",
        |players, cx| players.turn_subtitles(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&[
        "block.subtitles.on",
        "block.subtitles.off",
        "block.playback.track_changed",
    ])
    .keywords(&["every", "all", "captions", "off", "on"]),
    Spec::blocks(
        "window.subtitles.on",
        "Show Subtitles in Window",
        "Show the subtitles hidden, or the first, of every file in the window.",
        |players, cx| players.turn_subtitles(|on| Switch::On.turn(on), cx),
    )
    .tells(&[
        "block.subtitles.on",
        "block.playback.track_changed",
    ])
    .keywords(&["every", "all", "captions", "on"]),
    Spec::blocks(
        "window.subtitles.off",
        "Hide Subtitles in Window",
        "Hide the subtitles of every file in the window.",
        |players, cx| players.turn_subtitles(|on| Switch::Off.turn(on), cx),
    )
    .tells(&[
        "block.subtitles.off",
        "block.playback.track_changed",
    ])
    .keywords(&["every", "all", "captions", "off", "none"]),
    Spec::blocks(
        "window.subtitles.forced.toggle",
        "Forced Subtitles Only in Window",
        "Show only the forced events of the bitmap subtitles showing in every file in the window if each shows all of them, else all of them in each.",
        |players, cx| players.turn_forced(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.subtitles.forced.on", "block.subtitles.forced.off"])
    .keywords(&["every", "all", "captions", "foreign", "pgs", "vobsub"]),
    Spec::blocks(
        "window.subtitles.forced.on",
        "Show Forced Subtitles Only in Window",
        "Show only the forced events of the bitmap subtitles showing in every file in the window.",
        |players, cx| players.turn_forced(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.subtitles.forced.on"])
    .keywords(&["every", "all", "captions", "foreign", "pgs", "vobsub"]),
    Spec::blocks(
        "window.subtitles.forced.off",
        "Show All Subtitles in Window",
        "Show all the events of the bitmap subtitles showing in every file in the window.",
        |players, cx| players.turn_forced(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.subtitles.forced.off"])
    .keywords(&["every", "all", "captions", "foreign", "pgs", "vobsub"]),
    Spec::blocks(
        "window.subtitles.earlier",
        "Subtitles Earlier in Window",
        "Show the subtitles of every file in the window a little earlier.",
        |players, cx| players.each(cx, |player, cx| player.shift_subtitles(-DELAY_STEP, cx)),
    )
    .keywords(&["every", "all", "captions", "delay", "sync", "offset"]),
    Spec::blocks(
        "window.subtitles.later",
        "Subtitles Later in Window",
        "Show the subtitles of every file in the window a little later.",
        |players, cx| players.each(cx, |player, cx| player.shift_subtitles(DELAY_STEP, cx)),
    )
    .keywords(&["every", "all", "captions", "delay", "sync", "offset"]),
    Spec::blocks(
        "window.subtitles.reset_delay",
        "Reset Subtitle Delay in Window",
        "Show the subtitles of every file in the window at their own times again.",
        |players, cx| players.each(cx, |player, cx| player.reset_subtitle_sync(cx)),
    )
    .keywords(&["every", "all", "captions", "sync", "offset", "speed"]),
];

/// Subtitles to show, or none.
const TRACK: &[Arg] = &[Arg::optional(
    "number",
    Kind::Integer { min: 1 },
    "Which, from 1, as the tracks menu lists them; none for no subtitles.",
)];

/// The blocks' events about their subtitles.
pub const EVENTS: &[EventKind] = &[
    EventKind::block(
        "block.subtitles.on",
        "A block's subtitles show: a subtitle track was picked where none was.",
        &[],
    ),
    EventKind::block(
        "block.subtitles.off",
        "A block's subtitles hid: no subtitle track is picked now.",
        &[],
    ),
    EventKind::block(
        "block.subtitles.forced.on",
        "A block's bitmap subtitles show their forced events alone.",
        &[],
    ),
    EventKind::block(
        "block.subtitles.forced.off",
        "A block's subtitles show all their events, where they showed their forced ones alone.",
        &[],
    ),
];

/// Change how every file's subtitles look, and say so on `player`.
fn change_style(
    player: &mut Block,
    cx: &mut Context<Block>,
    change: impl FnOnce(&mut SubtitleStyle) -> String,
) {
    let mut note = String::new();
    Settings::update(cx, Save::Now, |settings| {
        let mut style = settings.subtitles.clamped();
        note = change(&mut style);
        settings.subtitles = style;
    });
    player.note_change(note, cx);
}

/// Fit `player`'s subtitles to its sound, answering once it has.
fn sync(player: &mut Block, cx: &mut Context<Block>) -> Outcome {
    let fitting = player.sync_subtitles(cx).map_err(Error::failed)?;
    let answer = cx.background_spawn(async move {
        let fit = fitting.await.map_err(Error::failed)?;
        let speed = match fit.speed {
            Speed::AsTimed => Value::Null,
            Speed::Rates { from, to, .. } => json!({"from": from, "to": to}),
        };
        let delay = (fit.offset * 1000.0).round() / 1000.0;
        Ok(json!({"speed": speed, "delay": delay}))
    });
    api::answer_later(answer, cx);
    Ok(Value::Null)
}

fn change_size(player: &mut Block, delta: f32, cx: &mut Context<Block>) {
    change_style(player, cx, |style| {
        let size = ((style.size + delta) * 20.0).round() / 20.0;
        style.size = size.clamp(*SUBTITLE_SIZE_RANGE.start(), *SUBTITLE_SIZE_RANGE.end());
        format!("Subtitle size {}%", (style.size * 100.0).round())
    });
}

fn change_height(player: &mut Block, delta: f32, cx: &mut Context<Block>) {
    change_style(player, cx, |style| {
        let position = ((style.position + delta) * 100.0).round() / 100.0;
        style.position = position.clamp(
            *SUBTITLE_POSITION_RANGE.start(),
            *SUBTITLE_POSITION_RANGE.end(),
        );
        format!("Subtitle height {}%", (style.position * 100.0).round())
    });
}
