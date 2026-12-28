//! Commands and events for the sound of a block (`block.audio.`).
//!
//! They change the volume, mute the block, select an audio track, add one from
//! a file, change the delay of the sound, and turn its effects on and off.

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
        "Turn up the volume of the block, and unmute it. The volume goes up to the maximum volume, \
         which you set in Settings. Above 100%, loud moments are limited so that they do not \
         distort.",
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
        "Set the volume of the block. If the volume is more than the maximum volume, which you set \
         in Settings, the block gets the maximum volume. If the volume is more than 0, also unmute \
         the block.",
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
    Spec::block(
        "block.audio.night_mode.toggle",
        "Night Mode",
        "Make the loud parts of the sound quieter and the quiet parts louder, or play them as they \
         are. Plays keeps this with the file.",
        |block, _, cx| block.turn_night_mode(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.audio.night_mode.on", "block.audio.night_mode.off"])
    .keywords(NIGHT_MODE)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.effects().night_mode))
    })
    .in_window_by(
        "Turn on night mode for every file in {window}, unless it is on for all of them. If it \
         is, turn it off.",
        |blocks, cx| blocks.turn_night_mode(|on| Switch::Toggle.turn(on), cx),
    ),
    Spec::block(
        "block.audio.night_mode.on",
        "Start Night Mode",
        "Make the loud parts of the sound quieter and the quiet parts louder, unless they are \
         already.",
        |block, _, cx| block.turn_night_mode(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.audio.night_mode.on"])
    .keywords(NIGHT_MODE)
    .in_window_by(
        "Make the loud parts quieter and the quiet parts louder in every file in {window}.",
        |blocks, cx| blocks.turn_night_mode(|on| Switch::On.turn(on), cx),
    ),
    Spec::block(
        "block.audio.night_mode.off",
        "Stop Night Mode",
        "Play the loud and the quiet parts of the sound as they are, unless they play that way \
         already.",
        |block, _, cx| block.turn_night_mode(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.audio.night_mode.off"])
    .keywords(NIGHT_MODE)
    .in_window_by(
        "Play the loud and the quiet parts of every file in {window} as they are.",
        |blocks, cx| blocks.turn_night_mode(|on| Switch::Off.turn(on), cx),
    ),
    Spec::block(
        "block.audio.dialogue_boost.toggle",
        "Dialogue Boost",
        "Make the center channel louder, where films have most of their dialogue, or play it as it \
         is. This is for sound with a center channel, such as 5.1 or 7.1. Plays keeps this with \
         the file.",
        |block, _, cx| block.turn_dialogue_boost(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&[
        "block.audio.dialogue_boost.on",
        "block.audio.dialogue_boost.off",
    ])
    .keywords(DIALOGUE_BOOST)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.effects().dialogue_boost))
    })
    .in_window_by(
        "Make the center channel louder in every file in {window} that has one, unless it is \
         louder in all of them. If it is, play it as it is.",
        |blocks, cx| blocks.turn_dialogue_boost(|on| Switch::Toggle.turn(on), cx),
    ),
    Spec::block(
        "block.audio.dialogue_boost.on",
        "Start Dialogue Boost",
        "Make the center channel louder, where films have most of their dialogue, unless it is \
         louder already.",
        |block, _, cx| block.turn_dialogue_boost(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.audio.dialogue_boost.on"])
    .keywords(DIALOGUE_BOOST)
    .in_window_by(
        "Make the center channel louder in every file in {window} that has one.",
        |blocks, cx| blocks.turn_dialogue_boost(|on| Switch::On.turn(on), cx),
    ),
    Spec::block(
        "block.audio.dialogue_boost.off",
        "Stop Dialogue Boost",
        "Play the center channel as it is, unless it plays that way already.",
        |block, _, cx| block.turn_dialogue_boost(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.audio.dialogue_boost.off"])
    .keywords(DIALOGUE_BOOST)
    .in_window_by(
        "Play the center channel of every file in {window} as it is.",
        |blocks, cx| blocks.turn_dialogue_boost(|on| Switch::Off.turn(on), cx),
    ),
    Spec::block(
        "block.audio.same_loudness.toggle",
        "Same Loudness",
        "Play every file at the same loudness, or as loud as it is. Plays takes the loudness from \
         the ReplayGain or R128 tags of a file, or else measures it, and keeps this with the file.",
        |block, _, cx| block.turn_same_loudness(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&[
        "block.audio.same_loudness.on",
        "block.audio.same_loudness.off",
    ])
    .keywords(SAME_LOUDNESS)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.effects().same_loudness))
    })
    .in_window_by(
        "Play every file in {window} at the same loudness, unless all of them play so. If they \
         do, play them as loud as they are.",
        |blocks, cx| blocks.turn_same_loudness(|on| Switch::Toggle.turn(on), cx),
    ),
    Spec::block(
        "block.audio.same_loudness.on",
        "Start Same Loudness",
        "Play every file at the same loudness, unless they play so already.",
        |block, _, cx| block.turn_same_loudness(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.audio.same_loudness.on"])
    .keywords(SAME_LOUDNESS)
    .in_window_by(
        "Play every file in {window} at the same loudness.",
        |blocks, cx| blocks.turn_same_loudness(|on| Switch::On.turn(on), cx),
    ),
    Spec::block(
        "block.audio.same_loudness.off",
        "Stop Same Loudness",
        "Play every file as loud as it is, unless they play so already.",
        |block, _, cx| block.turn_same_loudness(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.audio.same_loudness.off"])
    .keywords(SAME_LOUDNESS)
    .in_window_by(
        "Play every file in {window} as loud as it is.",
        |blocks, cx| blocks.turn_same_loudness(|on| Switch::Off.turn(on), cx),
    ),
    Spec::block(
        "block.audio.skip_silence.toggle",
        "Skip Silence",
        "Play the pauses in the sound at 4 times the speed, with the picture, or play them as long \
         as they are. A pause is at least half a second long. This is not for live streams, and a \
         cast device plays all pauses as long as they are. Plays keeps this with the file.",
        |block, _, cx| block.turn_skip_silence(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&[
        "block.audio.skip_silence.on",
        "block.audio.skip_silence.off",
    ])
    .keywords(SKIP_SILENCE)
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.effects().skip_silence))
    })
    .in_window_by(
        "Play the pauses in the sound of every file in {window} faster, unless they are faster in \
         all of them. If they are, play them as long as they are.",
        |blocks, cx| blocks.turn_skip_silence(|on| Switch::Toggle.turn(on), cx),
    ),
    Spec::block(
        "block.audio.skip_silence.on",
        "Start Skipping Silence",
        "Play the pauses in the sound at 4 times the speed, with the picture, unless they play so \
         already.",
        |block, _, cx| block.turn_skip_silence(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.audio.skip_silence.on"])
    .keywords(SKIP_SILENCE)
    .in_window_by(
        "Play the pauses in the sound of every file in {window} faster.",
        |blocks, cx| blocks.turn_skip_silence(|on| Switch::On.turn(on), cx),
    ),
    Spec::block(
        "block.audio.skip_silence.off",
        "Stop Skipping Silence",
        "Play the pauses in the sound as long as they are, unless they play so already.",
        |block, _, cx| block.turn_skip_silence(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.audio.skip_silence.off"])
    .keywords(SKIP_SILENCE)
    .in_window_by(
        "Play the pauses in the sound of every file in {window} as long as they are.",
        |blocks, cx| blocks.turn_skip_silence(|on| Switch::Off.turn(on), cx),
    ),
];

/// Other words for the same loudness, to find its commands by.
const SAME_LOUDNESS: &[&str] = &[
    "replaygain",
    "r128",
    "lufs",
    "normalize",
    "level",
    "volume",
    "sound",
];
/// Other words for skip silence, to find its commands by.
const SKIP_SILENCE: &[&str] = &["pauses", "gaps", "quiet", "podcast", "faster", "sound"];
/// Other words for night mode, to find its commands by.
const NIGHT_MODE: &[&str] = &[
    "compressor",
    "dynamic range",
    "loud",
    "quiet",
    "late",
    "sound",
];
/// Other words for the dialogue boost, to find its commands by.
const DIALOGUE_BOOST: &[&str] = &[
    "speech",
    "voice",
    "center channel",
    "clear",
    "surround",
    "sound",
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
    )
    .causes(&["a change of the maximum volume in Settings"]),
    EventKind::block("block.audio.mute.on", "A block was muted.", &[]),
    EventKind::block("block.audio.mute.off", "A block was unmuted.", &[])
        .causes(&["its volume going up"]),
    EventKind::block(
        "block.audio.night_mode.on",
        "A block makes loud parts quieter and quiet parts louder.",
        &[],
    ),
    EventKind::block(
        "block.audio.night_mode.off",
        "A block plays loud and quiet parts as they are again.",
        &[],
    ),
    EventKind::block(
        "block.audio.dialogue_boost.on",
        "A block makes the center channel louder.",
        &[],
    ),
    EventKind::block(
        "block.audio.dialogue_boost.off",
        "A block plays the center channel as it is again.",
        &[],
    ),
    EventKind::block(
        "block.audio.same_loudness.on",
        "A block plays every file at the same loudness.",
        &[],
    ),
    EventKind::block(
        "block.audio.equalizer.on",
        "The equalizer of a block was turned on.",
        &[],
    ),
    EventKind::block(
        "block.audio.equalizer.off",
        "The equalizer of a block was turned off.",
        &[],
    ),
    EventKind::block(
        "block.audio.equalizer_changed",
        "The bands of a block's equalizer changed.",
        &[EventField::new(
            "bands",
            "The gain of each band in decibels, from 31 Hz to 16 kHz.",
        )],
    ),
    EventKind::block(
        "block.audio.equalizer.window.on",
        "A block's equalizer window opened.",
        &[],
    ),
    EventKind::block(
        "block.audio.equalizer.window.off",
        "A block's equalizer window closed, but the block did not close.",
        &[],
    )
    .causes(&["the window's own close button"]),
    EventKind::block(
        "block.audio.same_loudness.off",
        "A block plays every file as loud as it is again.",
        &[],
    ),
    EventKind::block(
        "block.audio.skip_silence.on",
        "A block plays the pauses in its sound faster.",
        &[],
    ),
    EventKind::block(
        "block.audio.skip_silence.off",
        "A block plays the pauses in its sound as long as they are again.",
        &[],
    ),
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

#[cfg(test)]
#[path = "tests/audio.rs"]
pub(super) mod tests;
