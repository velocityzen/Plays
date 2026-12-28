//! Commands and events for the sound of a block (`block.audio.`).
//!
//! They change the volume, mute the block, select an audio track, add one from
//! a file, and change the delay of the sound.

use gpui::App;
use serde::Deserialize;
use serde_json::json;

use super::{ADD_FILE, Switch, add_file, done, select_track, select_tracks};
use crate::api::Error;
use crate::api::args::{Arg, Kind};
use crate::api::events::{EventField, EventKind};
use crate::api::registry::{Args, Outcome, Spec};
use crate::api::target;
use crate::player_window::all::Blocks;
use crate::time::Seconds;
use media::MAX_VOLUME;
use media::tracks::TrackKind;

/// How far the volume commands change a block's volume.
const VOLUME_STEP: f32 = 0.05;
/// How far the delay commands move the sound.
const DELAY_STEP: f64 = 0.05;

/// The commands for the sound of a block.
pub const COMMANDS: &[Spec] = &[
    Spec::block(
        "block.audio.volume_up",
        "Volume Up",
        "Turn up the volume of the block, and unmute it. The volume goes up to 200%. Above 100%, \
         loud moments are limited so that they do not distort.",
        |block, _, cx| block.change_volume(VOLUME_STEP, cx),
    )
    .tells(&["block.audio.volume_changed"])
    .keywords(&["louder", "sound"])
    .keys(&["up"])
    .in_window(
        "Turn up the volume of every file in {window}, and unmute each one. Each volume goes up \
         from its own level.",
    )
    .every_window_keys(&["shift-up"]),
    Spec::block(
        "block.audio.volume_down",
        "Volume Down",
        "Turn the block's volume down.",
        |block, _, cx| block.change_volume(-VOLUME_STEP, cx),
    )
    .tells(&["block.audio.volume_changed"])
    .keywords(&["quieter", "softer", "sound"])
    .keys(&["down"])
    .in_window(
        "Turn down the volume of every file in {window}. Each volume goes down from its own level.",
    )
    .every_window_keys(&["shift-down"]),
    Spec::block_with(
        "block.audio.set_volume",
        "Set Volume",
        "Set the volume of the block. If the volume is more than 0, also unmute the block.",
        VOLUME,
        |args, block, _, cx| {
            block.set_volume_to(volume(args)?, cx);
            done()
        },
    )
    .tells(&["block.audio.volume_changed"])
    .keywords(&["loudness", "sound", "level"])
    .in_window_with(
        "Set the volume of every file in {window}. If the volume is more than 0, also unmute the \
         files.",
        set_volume_of_each,
    ),
    Spec::block(
        "block.audio.mute.toggle",
        "Mute/Unmute",
        "Mute the block, or play its sound again.",
        |block, _, cx| block.turn_mute(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.audio.mute.on", "block.audio.mute.off"])
    .keywords(&["silence", "sound"])
    .keys(&["m"])
    .state(|target, cx| target::read_block(target, cx, |block, _| json!(block.is_muted())))
    .in_window_by(
        "If any of the files in {window} plays its sound, mute them all. If not, unmute them all.",
        |blocks, cx| blocks.turn_mute(|on| Switch::Toggle.turn(on), cx),
    )
    .every_window_keys(&["shift-m"]),
    Spec::block(
        "block.audio.mute.on",
        "Mute",
        "Mute the block, unless it is muted already.",
        |block, _, cx| block.turn_mute(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.audio.mute.on"])
    .keywords(&["silence", "sound"])
    .in_window_by("Mute every file in {window}.", |blocks, cx| {
        blocks.turn_mute(|on| Switch::On.turn(on), cx)
    }),
    Spec::block(
        "block.audio.mute.off",
        "Unmute",
        "Play the block's sound again, unless it plays already.",
        |block, _, cx| block.turn_mute(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.audio.mute.off"])
    .keywords(&["sound", "hear"])
    .in_window_by(
        "Play the sound of every file in {window} again.",
        |blocks, cx| blocks.turn_mute(|on| Switch::Off.turn(on), cx),
    ),
    Spec::block(
        "block.audio.next_track",
        "Next Audio Track",
        "Play the next audio track of the file. From the last track, go to the first.",
        |block, _, cx| block.next_track(TrackKind::Audio, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["language", "dub", "commentary"])
    .keys(&["w"])
    .in_window(
        "Play the next audio track of every file in {window}. From the last track, go to the \
         first.",
    ),
    Spec::block(
        "block.audio.previous_track",
        "Previous Audio Track",
        "Play the previous audio track of the file. From the first track, go to the last.",
        |block, _, cx| block.previous_track(TrackKind::Audio, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["language", "dub", "commentary"])
    .keys(&["shift-w"])
    .in_window(
        "Play the previous audio track of every file in {window}. From the first track, go to the \
         last.",
    ),
    Spec::block_with(
        "block.audio.select_track",
        "Pick Audio Track",
        "Play one of the file's audio tracks.",
        TRACK,
        |args, block, _, cx| select_track(args, TrackKind::Audio, block, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["language", "dub", "commentary"])
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.picked(TrackKind::Audio)))
    })
    .in_window_with(
        "Play an audio track in every file in {window} that has that track.",
        |args, blocks, cx| select_tracks(args, TrackKind::Audio, blocks, cx),
    ),
    Spec::block_with(
        "block.audio.add_file",
        "Add Audio File…",
        "Play the sound of another file with the picture of this file. The other file can have any \
         name and be in any folder. Its sound is a new track after the tracks of the file, and \
         Plays picks it. Plays keeps it with the file, and adds it again each time the file opens. \
         With no path, Plays asks for one.",
        ADD_FILE,
        |args, block, _, cx| add_file(args, TrackKind::Audio, block, cx),
    )
    .tells(&["block.playback.track_changed"])
    .keywords(&["sound", "dub", "commentary", "external", "load", "open"]),
    Spec::block(
        "block.audio.earlier",
        "Audio Earlier",
        "Play the block's sound a little earlier than its picture.",
        |block, _, cx| block.shift_audio(Seconds(-DELAY_STEP), cx),
    )
    .keywords(&["delay", "sync", "offset", "lip sync"])
    .keys(&["q"])
    .in_window("Play the sound of every file in {window} a little earlier than its picture."),
    Spec::block(
        "block.audio.later",
        "Audio Later",
        "Play the block's sound a little later than its picture.",
        |block, _, cx| block.shift_audio(Seconds(DELAY_STEP), cx),
    )
    .keywords(&["delay", "sync", "offset", "lip sync"])
    .keys(&["e"])
    .in_window("Play the sound of every file in {window} a little later than its picture."),
    Spec::block(
        "block.audio.reset_delay",
        "Reset Audio Delay",
        "Play the block's sound with its picture again.",
        |block, _, cx| block.set_audio_delay(Seconds(0.0), cx),
    )
    .keywords(&["sync", "offset"])
    .keys(&["ctrl-backspace"])
    .in_window("Play the sound of every file in {window} with its picture again."),
];

/// The events for the sound of a block.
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
        max: Some(MAX_VOLUME as f64 * 100.0),
    },
    "How loud the sound is, in percent. 100 is the volume of the file. Above 100, loud moments are \
     limited so that they do not distort.",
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

/// The volume `args` set, where 1 is the volume of the file.
fn volume(args: Args) -> Result<f32, Error> {
    let Volume { volume } = args.read()?;
    #[expect(clippy::cast_possible_truncation, reason = "0 to 2")]
    Ok((volume / 100.0) as f32)
}

/// Set each one's volume as `args` say.
fn set_volume_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let volume = volume(args)?;
    blocks.each(cx, |block, cx| block.set_volume_to(volume, cx));
    done()
}
