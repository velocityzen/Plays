//! `audio`: a block's sound and its tracks; and every block's in a window,
//! or in every window.

use gpui::App;
use serde::Deserialize;
use serde_json::json;

use super::{ADD_FILE, Switch, add_file, done, select_track, select_tracks};
use crate::api::Error;
use crate::api::args::{Arg, Kind};
use crate::api::events::{EventField, EventKind};
use crate::api::registry::{Args, Outcome, Spec};
use crate::api::target;
use crate::media::tracks::TrackKind;
use crate::player_window::all::Players;

/// How far the volume commands change a block's volume.
const VOLUME_STEP: f32 = 0.05;
/// How far the delay commands move the sound.
const DELAY_STEP: f64 = 0.05;

pub const COMMANDS: &[Spec] = &[
    Spec::block(
        "block.audio.volume_up",
        "Volume Up",
        "Turn up the volume of the block, and unmute it.",
        |player, _, cx| player.change_volume(VOLUME_STEP, cx),
    )
    .tells(&["block.audio.volume_changed"])
    .keywords(&["louder", "sound"])
    .keys(&["up"]),
    Spec::block(
        "block.audio.volume_down",
        "Volume Down",
        "Turn the block's volume down.",
        |player, _, cx| player.change_volume(-VOLUME_STEP, cx),
    )
    .tells(&["block.audio.volume_changed"])
    .keywords(&["quieter", "softer", "sound"])
    .keys(&["down"]),
    Spec::block_with(
        "block.audio.set_volume",
        "Set Volume",
        "Set the volume of the block. If the volume is more than 0, also unmute the block.",
        VOLUME,
        |args, player, _, cx| {
            player.set_volume_to(volume(args)?, cx);
            done()
        },
    )
    .tells(&["block.audio.volume_changed"])
    .keywords(&["loudness", "sound", "level"]),
    Spec::block(
        "block.audio.mute.toggle",
        "Mute/Unmute",
        "Mute the block, or play its sound again.",
        |player, _, cx| player.turn_mute(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.audio.mute.on", "block.audio.mute.off"])
    .keywords(&["silence", "sound"])
    .keys(&["m"])
    .state(|target, cx| target::read_block(target, cx, |player, _| json!(player.is_muted()))),
    Spec::block(
        "block.audio.mute.on",
        "Mute",
        "Mute the block, unless it is muted already.",
        |player, _, cx| player.turn_mute(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.audio.mute.on"])
    .keywords(&["silence", "sound"]),
    Spec::block(
        "block.audio.mute.off",
        "Unmute",
        "Play the block's sound again, unless it plays already.",
        |player, _, cx| player.turn_mute(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.audio.mute.off"])
    .keywords(&["sound", "hear"]),
    Spec::block(
        "block.audio.next_track",
        "Next Audio Track",
        "Play the next audio track of the file. From the last track, go to the first.",
        |player, _, cx| player.next_track(TrackKind::Audio, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["language", "dub", "commentary"])
    .keys(&["w"]),
    Spec::block(
        "block.audio.previous_track",
        "Previous Audio Track",
        "Play the previous audio track of the file. From the first track, go to the last.",
        |player, _, cx| player.previous_track(TrackKind::Audio, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["language", "dub", "commentary"])
    .keys(&["shift-w"]),
    Spec::block_with(
        "block.audio.select_track",
        "Pick Audio Track",
        "Play one of the file's audio tracks.",
        TRACK,
        |args, player, _, cx| select_track(args, TrackKind::Audio, player, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["language", "dub", "commentary"])
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| {
            json!(player.picked(TrackKind::Audio))
        })
    }),
    Spec::block_with(
        "block.audio.add_file",
        "Add Audio File…",
        "Play the sound of another file with the picture of this file. The other file can have any \
         name and be in any folder. Its sound is a new track after the tracks of the file, and \
         Plays picks it. Plays keeps it with the file, and adds it again each time the file opens. \
         With no path, Plays asks for one.",
        ADD_FILE,
        |args, player, _, cx| add_file(args, TrackKind::Audio, player, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["sound", "dub", "commentary", "external", "load", "open"]),
    Spec::block(
        "block.audio.earlier",
        "Audio Earlier",
        "Play the block's sound a little earlier than its picture.",
        |player, _, cx| player.shift_audio(-DELAY_STEP, cx),
    )
    .keywords(&["delay", "sync", "offset", "lip sync"])
    .keys(&["q"]),
    Spec::block(
        "block.audio.later",
        "Audio Later",
        "Play the block's sound a little later than its picture.",
        |player, _, cx| player.shift_audio(DELAY_STEP, cx),
    )
    .keywords(&["delay", "sync", "offset", "lip sync"])
    .keys(&["e"]),
    Spec::block(
        "block.audio.reset_delay",
        "Reset Audio Delay",
        "Play the block's sound with its picture again.",
        |player, _, cx| player.set_audio_delay(0.0, cx),
    )
    .keywords(&["sync", "offset"])
    .keys(&["ctrl-backspace"]),
    Spec::blocks(
        "window.audio.volume_up",
        "Volume Up in Window",
        "Turn up the volume of every file in the window, and unmute each one. Each volume goes up \
         from its own level.",
        |players, cx| players.each(cx, |player, cx| player.change_volume(VOLUME_STEP, cx)),
    )
    .tells(&["block.audio.volume_changed"])
    .keywords(&["every", "all", "louder", "sound"])
    .every_window_keys(&["shift-up"]),
    Spec::blocks(
        "window.audio.volume_down",
        "Volume Down in Window",
        "Turn down the volume of every file in the window. Each volume goes down from its own \
         level.",
        |players, cx| players.each(cx, |player, cx| player.change_volume(-VOLUME_STEP, cx)),
    )
    .tells(&["block.audio.volume_changed"])
    .keywords(&["every", "all", "quieter", "softer", "sound"])
    .every_window_keys(&["shift-down"]),
    Spec::blocks_with(
        "window.audio.set_volume",
        "Set Volume in Window",
        "Set the volume of every file in the window. If the volume is more than 0, also unmute the \
         files.",
        VOLUME,
        set_volume_of_each,
    )
    .tells(&["block.audio.volume_changed"])
    .keywords(&["every", "all", "loudness", "sound", "level"]),
    Spec::blocks(
        "window.audio.mute.toggle",
        "Mute/Unmute in Window",
        "If any of the files in the window plays its sound, mute them all. If not, unmute them \
         all.",
        |players, cx| players.turn_mute(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.audio.mute.on", "block.audio.mute.off"])
    .keywords(&["every", "all", "silence", "sound"])
    .every_window_keys(&["shift-m"]),
    Spec::blocks(
        "window.audio.mute.on",
        "Mute in Window",
        "Mute every file in the window.",
        |players, cx| players.turn_mute(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.audio.mute.on"])
    .keywords(&["every", "all", "silence", "sound"]),
    Spec::blocks(
        "window.audio.mute.off",
        "Unmute in Window",
        "Play the sound of every file in the window again.",
        |players, cx| players.turn_mute(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.audio.mute.off"])
    .keywords(&["every", "all", "sound", "hear"]),
    Spec::blocks(
        "window.audio.next_track",
        "Next Audio Track in Window",
        "Play the next audio track of every file in the window. From the last track, go to the \
         first.",
        |players, cx| players.each(cx, |player, cx| player.next_track(TrackKind::Audio, cx)),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["every", "all", "language", "dub", "commentary"]),
    Spec::blocks(
        "window.audio.previous_track",
        "Previous Audio Track in Window",
        "Play the previous audio track of every file in the window. From the first track, go to \
         the last.",
        |players, cx| players.each(cx, |player, cx| player.previous_track(TrackKind::Audio, cx)),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["every", "all", "language", "dub", "commentary"]),
    Spec::blocks_with(
        "window.audio.select_track",
        "Pick Audio Track in Window",
        "Play an audio track in every file in the window that has that track.",
        TRACK,
        |args, players, cx| select_tracks(args, TrackKind::Audio, players, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["every", "all", "language", "dub", "commentary"]),
    Spec::blocks(
        "window.audio.earlier",
        "Audio Earlier in Window",
        "Play the sound of every file in the window a little earlier than its picture.",
        |players, cx| players.each(cx, |player, cx| player.shift_audio(-DELAY_STEP, cx)),
    )
    .keywords(&["every", "all", "delay", "sync", "offset", "lip sync"]),
    Spec::blocks(
        "window.audio.later",
        "Audio Later in Window",
        "Play the sound of every file in the window a little later than its picture.",
        |players, cx| players.each(cx, |player, cx| player.shift_audio(DELAY_STEP, cx)),
    )
    .keywords(&["every", "all", "delay", "sync", "offset", "lip sync"]),
    Spec::blocks(
        "window.audio.reset_delay",
        "Reset Audio Delay in Window",
        "Play the sound of every file in the window with its picture again.",
        |players, cx| players.each(cx, |player, cx| player.set_audio_delay(0.0, cx)),
    )
    .keywords(&["every", "all", "sync", "offset"]),
];

/// The blocks' events about their sound.
pub const EVENTS: &[EventKind] = &[
    EventKind::block(
        "block.audio.volume_changed",
        "A block's volume changed.",
        &[EventField::new(
            "volume",
            "The volume of the block, in percent, as `block.audio.set_volume` takes it.",
        )],
    ),
    EventKind::block("block.audio.mute.on", "A block was muted.", &[]),
    EventKind::block("block.audio.mute.off", "A block was unmuted.", &[])
        .causes(&["its volume going up"]),
];

/// A volume to set.
const VOLUME: &[Arg] = &[Arg::required(
    "volume",
    Kind::Number {
        min: 0.0,
        max: Some(100.0),
    },
    "How loud the sound is, from 0 to 100.",
)];

/// An audio track to play.
const TRACK: &[Arg] = &[Arg::required(
    "number",
    Kind::Integer { min: 1 },
    "The number of the track, from 1, in the order of the tracks menu.",
)];

#[derive(Deserialize)]
struct Volume {
    volume: f64,
}

/// The volume `args` set, from 0 to 1.
fn volume(args: Args) -> Result<f32, Error> {
    let Volume { volume } = args.read()?;
    #[expect(clippy::cast_possible_truncation, reason = "0 to 1")]
    Ok((volume / 100.0) as f32)
}

/// Set each one's volume as `args` say.
fn set_volume_of_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let volume = volume(args)?;
    players.each(cx, |player, cx| player.set_volume_to(volume, cx));
    done()
}
