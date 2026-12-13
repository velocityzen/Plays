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
        "Show the next subtitles of the file. After the last subtitles, show none.",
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
        "Show the previous subtitles of the file. If none show, show the last subtitles.",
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
        target::read_block(target, cx, |player, _| {
            json!(player.picked(TrackKind::Subtitle))
        })
    }),
    Spec::block_with(
        "block.subtitles.add_file",
        "Add Subtitle File…",
        "Show the subtitles of another file. The other file can have any name and be in any \
         folder. Its subtitles are a new track after the tracks of the file, and Plays picks it. \
         Plays names the track from the name of the file, as it does for subtitle files beside a \
         file. Plays keeps it with the file, and adds it again each time the file opens. With no \
         path, Plays asks for one.",
        ADD_FILE,
        |args, player, _, cx| add_file(args, TrackKind::Subtitle, player, cx),
    )
    .tells(&["block.playback.track_changed", "block.subtitles.on"])
    .keywords(&["captions", "srt", "external", "load", "open"]),
    Spec::block(
        "block.subtitles.toggle",
        "Show/Hide Subtitles",
        "Hide the subtitles that show, or show the hidden ones.",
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
        "Show the hidden subtitles, or the first subtitles of the file, unless some show already.",
        |player, _, cx| player.turn_subtitles(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.subtitles.on", "block.playback.track_changed"])
    .keywords(&["captions", "on"]),
    Spec::block(
        "block.subtitles.off",
        "Hide Subtitles",
        "Hide the subtitles that show, unless none show.",
        |player, _, cx| player.turn_subtitles(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.subtitles.off", "block.playback.track_changed"])
    .keywords(&["captions", "off", "none"]),
    Spec::block(
        "block.subtitles.forced.toggle",
        "Forced Subtitles Only",
        "Show only the forced events of the bitmap subtitles that show, such as the foreign lines \
         of a film, or show all events again.",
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
        "Show only the forced events of the bitmap subtitles that show, unless only those show \
         already.",
        |player, _, cx| player.turn_forced(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.subtitles.forced.on"])
    .keywords(&["captions", "foreign", "pgs", "vobsub"]),
    Spec::block(
        "block.subtitles.forced.off",
        "Show All Subtitles",
        "Show all events of the bitmap subtitles that show, unless all show already.",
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
        "Show the block's subtitles at their own times again, as they are timed and with no \
         delay.",
        |player, _, cx| player.reset_subtitle_sync(cx),
    )
    .keywords(&["captions", "sync", "offset", "speed"])
    .keys(&["shift-backspace"]),
    Spec::block_with(
        "block.subtitles.sync",
        "Sync Subtitles to Sound",
        "Fit the subtitles that show in the block to the speech in its sound. If they were timed \
         for a video of another frame rate, Plays speeds them up or slows them down. Then Plays \
         moves them later or earlier by as much as they are off, as their delay. Plays listens to \
         all of the sound, which takes a while. This works for the subtitles of a file, not of a \
         stream, and not for captions. Reset Subtitle Delay puts them back.",
        &[],
        |_, player, _, cx| sync(player, cx),
    )
    .returns(
        "{speed: {from, to} or null, delay}: the new timing of the subtitles, which Plays sends \
         once it is done. The speed has the frame rate that they were timed for and the frame rate \
         of the video. It is null for subtitles shown as they are timed. The delay is in seconds.",
    )
    .keywords(&[
        "captions",
        "delay",
        "offset",
        "speed",
        "frame rate",
        "drift",
        "automatic",
    ]),
    Spec::blocks(
        "window.subtitles.next_track",
        "Next Subtitles in Window",
        "Show the next subtitles of every file in the window. After the last subtitles, show \
         none.",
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
        "Show the previous subtitles of every file in the window. If none show, show the last \
         subtitles.",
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
        "Show subtitles in every file in the window that has them, or show none.",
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
        "If each of the files in the window that has subtitles shows them, hide the subtitles in \
         all of them. If not, show the subtitles in all of them.",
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
        "Show the hidden subtitles, or the first subtitles, of every file in the window.",
        |players, cx| players.turn_subtitles(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.subtitles.on", "block.playback.track_changed"])
    .keywords(&["every", "all", "captions", "on"]),
    Spec::blocks(
        "window.subtitles.off",
        "Hide Subtitles in Window",
        "Hide the subtitles of every file in the window.",
        |players, cx| players.turn_subtitles(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.subtitles.off", "block.playback.track_changed"])
    .keywords(&["every", "all", "captions", "off", "none"]),
    Spec::blocks(
        "window.subtitles.forced.toggle",
        "Forced Subtitles Only in Window",
        "If each of the files in the window shows all events of its bitmap subtitles, show only \
         the forced events in all of them. If not, show all events in each one.",
        |players, cx| players.turn_forced(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.subtitles.forced.on", "block.subtitles.forced.off"])
    .keywords(&["every", "all", "captions", "foreign", "pgs", "vobsub"]),
    Spec::blocks(
        "window.subtitles.forced.on",
        "Show Forced Subtitles Only in Window",
        "Show only the forced events of the bitmap subtitles that show in every file in the \
         window.",
        |players, cx| players.turn_forced(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.subtitles.forced.on"])
    .keywords(&["every", "all", "captions", "foreign", "pgs", "vobsub"]),
    Spec::blocks(
        "window.subtitles.forced.off",
        "Show All Subtitles in Window",
        "Show all events of the bitmap subtitles that show in every file in the window.",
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
    "The number of the track, from 1, in the order of the tracks menu. Without a number, no \
     subtitles show.",
)];

/// The blocks' events about their subtitles.
pub const EVENTS: &[EventKind] = &[
    EventKind::block(
        "block.subtitles.on",
        "A block's subtitles show. Before, no subtitle track was picked, and now one is.",
        &[],
    ),
    EventKind::block(
        "block.subtitles.off",
        "A block's subtitles hid. No subtitle track is picked now.",
        &[],
    ),
    EventKind::block(
        "block.subtitles.forced.on",
        "A block's bitmap subtitles show only their forced events.",
        &[],
    ),
    EventKind::block(
        "block.subtitles.forced.off",
        "A block's subtitles show all their events. Before, they showed only their forced events.",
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
