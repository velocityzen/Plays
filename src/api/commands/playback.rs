//! Commands and events for playback (`block.playback.`).
//!
//! They play, pause and seek, and change the speed. They also go to other
//! chapters, and to other files in the same folder.

use std::path::PathBuf;

use gpui::{App, AppContext as _, Context, Window};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Switch, done};
use crate::api::args::{Arg, Kind};
use crate::api::events::{EventField, EventKind};
use crate::api::registry::{Args, Outcome, Scope, Spec};
use crate::api::target;
use crate::api::{self, Error, Run};
use crate::block::{Block, Direction, HowToSave, LoopPoint, Refused};
use crate::player_window::all::{self, Blocks};
use crate::settings::{Save, Settings};
use crate::time::Seconds;
use media::Source;
use media::source::{self, contains_nul};
use media::tempo::{MAX_SPEED, MIN_SPEED};

/// The commands for playback.
pub const COMMANDS: &[Spec] = &[
    Spec::block(
        "block.playback.play_pause",
        "Play/Pause",
        "If the block plays, pause it. If not, play it.",
        |block, _, cx| block.play_pause(cx),
    )
    .tells(&["block.playback.playing", "block.playback.paused"])
    .keywords(&["play", "pause", "resume", "stop"])
    .keys(&["space", "p"])
    .in_window_by(
        "If any of the files in {window} plays, pause them all. If not, play them all.",
        |blocks, cx| blocks.play_pause(cx),
    )
    .every_window_keys(&["shift-space"]),
    Spec::block(
        "block.playback.play",
        "Play",
        "Play the block, unless it plays already. If it played to its end, play it from the start, \
         or from A if its A-B loop is set.",
        |block, _, cx| {
            block.play();
            cx.notify();
        },
    )
    .tells(&["block.playback.playing"])
    .keywords(&["resume", "start", "unpause"])
    .in_window_by("Play every file in {window}.", |blocks, cx| {
        blocks.set_playing(true, cx)
    }),
    Spec::block(
        "block.playback.pause",
        "Pause",
        "Pause the block, unless it is paused already.",
        |block, _, cx| {
            block.pause();
            cx.notify();
        },
    )
    .tells(&["block.playback.paused"])
    .keywords(&["stop", "hold"])
    .in_window_by("Pause every file in {window}.", |blocks, cx| {
        blocks.set_playing(false, cx)
    }),
    Spec::block_with(
        "block.playback.seek",
        "Seek To",
        "Play from a time in the file, here or on the device that it is cast to.",
        TIME,
        |args, block, _, cx| {
            let Seek { time } = args.read()?;
            block.seek_to(time, cx);
            done()
        },
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.ended",
        "block.playback.chapter_changed",
    ])
    .keywords(&["jump", "position", "time", "go to", "scrub"])
    .in_window_with(
        "Play every file in {window} from a time in the file.",
        seek_each,
    ),
    Spec::block_with(
        "block.playback.seek_to_percent",
        "Seek to Percent",
        "Play from a part of the way through the file, as its seek bar has it there, here or on \
         the device that it is cast to. The keys 1 to 9 seek to 10% to 90%. A stream of no known \
         length shows a note and does not seek.",
        PERCENT,
        |args, block, _, cx| {
            let SeekPercent { percent } = args.read()?;
            block.seek_to_percent(percent, cx);
            done()
        },
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.ended",
        "block.playback.chapter_changed",
    ])
    .keywords(&["jump", "position", "percent", "part", "go to"])
    .in_window_with(
        "Play every file in {window} from a part of the way through it. A stream of no known \
         length shows a note and does not seek.",
        seek_each_to_percent,
    ),
    Spec::block(
        "block.playback.seek_forward",
        "Seek Forward",
        "Skip ahead by the seek step set in Settings.",
        |block, _, cx| {
            let step = seek_step(cx);
            block.seek_by(step, cx);
        },
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.ended",
        "block.playback.chapter_changed",
    ])
    .keywords(&["skip", "forward", "jump"])
    .keys(&["right"])
    .in_window("Skip every file in {window} ahead by the seek step.")
    .every_window_keys(&["shift-right"]),
    Spec::block(
        "block.playback.seek_backward",
        "Seek Backward",
        "Skip back by the seek step set in Settings. If the subtitles are off, one or two skips \
         back show them for twice that time, unless Settings say otherwise.",
        |block, _, cx| {
            let step = seek_step(cx);
            block.seek_by(Seconds(-step.0), cx);
        },
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.chapter_changed",
        "block.playback.track_changed",
        "block.subtitles.on",
    ])
    .keywords(&["skip", "back", "rewind", "jump"])
    .keys(&["left"])
    .in_window("Skip every file in {window} back by the seek step.")
    .every_window_keys(&["shift-left"]),
    Spec::block(
        "block.playback.next_frame",
        "Next Frame",
        "Pause and show the next frame.",
        |block, _, cx| block.step_frame(Direction::Forward, cx),
    )
    .tells(&["block.playback.paused", "block.playback.seeked"])
    .keywords(&["step"])
    .keys(&["alt-right", ".", ">"])
    .in_window("Pause every file in {window} and show its next frame.")
    .every_window_keys(&["alt-shift-right"]),
    Spec::block(
        "block.playback.previous_frame",
        "Previous Frame",
        "Pause and show the frame before.",
        |block, _, cx| block.step_frame(Direction::Backward, cx),
    )
    .tells(&["block.playback.paused", "block.playback.seeked"])
    .keywords(&["step", "back"])
    .keys(&["alt-left", ",", "<"])
    .in_window("Pause every file in {window} and show the frame before.")
    .every_window_keys(&["alt-shift-left"]),
    Spec::block(
        "block.playback.next_chapter",
        "Next Chapter",
        "Play from the start of the next chapter.",
        |block, _, cx| block.next_chapter(cx),
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["skip"])
    .keys(&["pagedown"])
    .in_window("Play every file in {window} from the start of its next chapter."),
    Spec::block(
        "block.playback.previous_chapter",
        "Previous Chapter",
        "Play from the start of this chapter. If the file is near the start of this chapter, play \
         from the start of the chapter before.",
        |block, _, cx| block.previous_chapter(cx),
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["back"])
    .keys(&["pageup"])
    .in_window(
        "Play every file in {window} from the start of its chapter. If a file is near the start of \
         its chapter, play it from the start of the chapter before.",
    ),
    Spec::block(
        "block.playback.skip",
        "Skip Intro or Credits",
        "Skip past the intro or the credits that play, as the chapters mark them. In the credits \
         that end a video, or in its last seconds while the countdown to it shows, play its next \
         episode instead. That is the file after it in its playlist, or else the file in its \
         folder with a number one higher.",
        |block, _, cx| block.skip(cx),
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.chapter_changed",
        "block.playback.opened",
        "block.playback.playing",
    ])
    .keywords(&["intro", "opening", "credits", "ending", "episode", "next"]),
    Spec::block(
        "block.playback.stay",
        "Stay on This File",
        "Stop at the end of the file instead of going on to the next file in its playlist or its \
         next episode. The cross on the countdown does the same. In the last seconds, Next Episode \
         shows instead, so that you can play it by hand. This applies to this file only.",
        |block, _, cx| block.stay(cx),
    )
    .keywords(&[
        "cancel",
        "next",
        "episode",
        "countdown",
        "autoplay",
        "up next",
        "stop",
    ])
    // Whether going on to the next file at its end is called off.
    .state(|target, cx| target::read_block(target, cx, |block, _| json!(block.stays()))),
    Spec::app(
        "app.next_episode_countdown.toggle",
        "Show/Hide Next Episode Countdown",
        "Count down the last seconds of a video before its next episode, or the next file in its \
         playlist, plays. Or go on to it with no countdown. Settings → Playback does the same.",
        |cx| switch_countdown(Switch::Toggle, cx),
    )
    .tells(&["app.settings.changed"])
    .keywords(COUNTDOWN_KEYWORDS)
    .state(|_, cx| Ok(json!(cx.global::<Settings>().next_episode_countdown))),
    Spec::app(
        "app.next_episode_countdown.on",
        "Show Next Episode Countdown",
        "Count down the last seconds of a video before its next episode, or the next file in its \
         playlist, plays. Settings → Playback does the same.",
        |cx| switch_countdown(Switch::On, cx),
    )
    .tells(&["app.settings.changed"])
    .keywords(COUNTDOWN_KEYWORDS),
    Spec::app(
        "app.next_episode_countdown.off",
        "Hide Next Episode Countdown",
        "Go on from a video to its next episode, or to the next file in its playlist, and show \
         nothing over its last seconds. Settings → Playback does the same. Stay on This File still \
         cancels going on.",
        |cx| switch_countdown(Switch::Off, cx),
    )
    .tells(&["app.settings.changed"])
    .keywords(COUNTDOWN_KEYWORDS),
    Spec::block_with(
        "block.playback.go_to_chapter",
        "Go to Chapter",
        "Play from the start of a chapter.",
        CHAPTER,
        |args, block, _, cx| {
            let Chapter { number } = args.read()?;
            if number > block.chapters().len() {
                return Err(Error::not_found("chapter", number.to_string()));
            }
            block.go_to_chapter(number - 1, cx);
            done()
        },
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["chapters", "jump", "skip"])
    // The chapter it's in, from 1.
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| {
            block
                .chapter()
                .map_or(Value::Null, |index| json!(index + 1))
        })
    })
    .in_window_with(
        "Play each file in {window} that has the chapter, from the start of that chapter.",
        go_to_chapter_in_each,
    ),
    Spec::block(
        "block.playback.restart",
        "Restart",
        "Play from the start.",
        |block, _, cx| block.restart(cx),
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["beginning", "rewind"])
    .keys(&["home"])
    .in_window("Play every file in {window} from the start.")
    .every_window_keys(&["shift-home"]),
    Spec::block(
        "block.playback.go_live",
        "Go Live",
        "If a live stream plays behind, play it from where the stream is now.",
        |block, _, cx| block.go_live(cx),
    )
    .keywords(&["live", "edge", "now", "stream", "catch up"])
    .keys(&["end"])
    .in_window("Play every live stream in {window} from where it is now.")
    .every_window_keys(&["shift-end"]),
    Spec::block(
        "block.playback.previous_file",
        "Previous File",
        "Play the file before this one in its playlist, or else in its folder, instead. It plays \
         in the languages picked in this file, and with the delays of this file, unless it has \
         delays of its own.",
        |block, _, cx| block.open_neighbor(-1, cx),
    )
    .tells(&["block.playback.opened", "block.playback.playing"])
    .keywords(&["folder", "episode", "back"])
    .keys(&["secondary-left"])
    .in_window(
        "For every file in {window}, play the file before it in its playlist, or else in its \
         folder, instead. Each new file plays in the languages picked in the old file. It also \
         takes the delays of the old file, unless it has delays of its own.",
    ),
    Spec::block(
        "block.playback.next_file",
        "Next File",
        "Play the file after this one in its playlist, or else in its folder, instead. It plays in \
         the languages picked in this file, and with the delays of this file, unless it has delays \
         of its own.",
        |block, _, cx| block.open_neighbor(1, cx),
    )
    .tells(&["block.playback.opened", "block.playback.playing"])
    .keywords(&["folder", "episode", "skip"])
    .keys(&["secondary-right"])
    .in_window(
        "For every file in {window}, play the file after it in its playlist, or else in its \
         folder, instead. Each new file plays in the languages picked in the old file. It also \
         takes the delays of the old file, unless it has delays of its own.",
    ),
    Spec::block_with(
        "block.playback.play_file",
        "Play File Instead",
        "Play another file in the block instead, for example a file in its folder. The new file \
         plays at the same volume, muted and looping as this file is. It plays in the languages \
         picked in this file, and with the delays of this file, unless it has delays of its own. \
         If this file plays, the new file plays too.",
        FILE,
        |args, block, _, cx| {
            block.play_instead(file(args)?, cx);
            done()
        },
    )
    .tells(&["block.playback.opened", "block.playback.playing"])
    .keywords(&["open", "folder", "episode", "switch", "replace"])
    .in_window_with(
        "Play another file instead of every file in {window}. In each block, the new file plays at \
         the volume of the old file, muted and looping as the old file is. It plays in the \
         languages picked in the old file, and with the delays of the old file, unless it has \
         delays of its own. If the old file plays, the new file plays too.",
        play_file_in_each,
    ),
    Spec::block(
        "block.playback.loop.toggle",
        "Loop",
        "Play the file again from the start at its end, or stop at its end.",
        |block, _, cx| block.turn_loop(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.playback.loop.on", "block.playback.loop.off"])
    .keywords(&["repeat"])
    .keys(&["l"])
    .state(|target, cx| target::read_block(target, cx, |block, _| json!(block.is_looping())))
    .in_window_by(
        "Play every file in {window} again from the start at its end, unless all of them loop \
         already. If they do, stop them all at their end.",
        |blocks, cx| blocks.turn_loop(|on| Switch::Toggle.turn(on), cx),
    ),
    Spec::block(
        "block.playback.loop.on",
        "Start Looping",
        "Play the file again from the start at its end, unless it loops already.",
        |block, _, cx| block.turn_loop(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.playback.loop.on"])
    .keywords(&["repeat", "loop"])
    .in_window_by(
        "Play every file in {window} again from the start at its end.",
        |blocks, cx| blocks.turn_loop(|on| Switch::On.turn(on), cx),
    ),
    Spec::block(
        "block.playback.loop.off",
        "Stop Looping",
        "Stop the file at its end, unless it stops there already.",
        |block, _, cx| block.turn_loop(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.playback.loop.off"])
    .keywords(&["repeat", "loop", "once"])
    .in_window_by("Stop every file in {window} at its end.", |blocks, cx| {
        blocks.turn_loop(|on| Switch::Off.turn(on), cx)
    }),
    Spec::block_with(
        "block.playback.ab_loop.toggle",
        "A-B Loop",
        "Repeat the part of the file between two points, A and B, or play on past B. The points \
         stay either way. It fails if a point is not set, and for a live stream.",
        &[],
        |_, block, _, cx| turn_ab_loop(Switch::Toggle, block, cx),
    )
    .tells(AB_LOOP_TURNED)
    .keywords(&["repeat", "section", "part", "segment", "practice"])
    .keys(&["shift-l"])
    .state(|target, cx| target::read_block(target, cx, |block, _| json!(block.ab_loop().is_on())))
    .in_window_by(
        "Repeat the part between A and B of every file in {window}, unless all files with both \
         points do so already. If they do, play them all on past B. A file without both points \
         shows a note and does not repeat.",
        |blocks, cx| blocks.turn_ab_loop(|on| Switch::Toggle.turn(on), cx),
    ),
    Spec::block_with(
        "block.playback.ab_loop.on",
        "Start A-B Loop",
        "Repeat the part of the file between A and B, unless it repeats already. Each time the \
         file plays to B, it goes back to A. A seek past B plays on from there, until the file is \
         before B again. It fails if a point is not set, and for a live stream.",
        &[],
        |_, block, _, cx| turn_ab_loop(Switch::On, block, cx),
    )
    .tells(&["block.playback.ab_loop.on"])
    .keywords(&["repeat", "section", "part", "segment", "practice"])
    .in_window_by(
        "Repeat the part between A and B of every file in {window}. A file without both points \
         shows a note and does not repeat.",
        |blocks, cx| blocks.turn_ab_loop(|on| Switch::On.turn(on), cx),
    ),
    Spec::block_with(
        "block.playback.ab_loop.off",
        "Stop A-B Loop",
        "Play the file on past B, unless it does so already. The points stay.",
        &[],
        |_, block, _, cx| turn_ab_loop(Switch::Off, block, cx),
    )
    .tells(&["block.playback.ab_loop.off"])
    .keywords(&["repeat", "section", "part", "segment"])
    .in_window_by(
        "Play every file in {window} on past B. The points stay.",
        |blocks, cx| blocks.turn_ab_loop(|on| Switch::Off.turn(on), cx),
    ),
    Spec::block_with(
        "block.playback.ab_loop.set_a",
        "Set A-B Loop Start",
        "Set where the part between A and B starts (A). If A is then after B, the two change \
         places. The part repeats only while the loop is on (`block.playback.ab_loop.on`). A live \
         stream does not repeat, but you can save the part (`block.playback.save_clip`). It fails \
         if A is less than 0.1 seconds from B, and for a cast of a live stream.",
        POINT,
        |args, block, _, cx| set_point(LoopPoint::A, args, block, cx),
    )
    .tells(&["block.playback.ab_loop_changed"])
    .keywords(&["repeat", "section", "part", "segment", "begin", "point a"])
    .works_without_args()
    .keys(&[";"])
    .in_window_with(
        "Set where the part between A and B starts (A) in every file in {window}. A file whose B \
         is less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as \
         it is.",
        |args, blocks, cx| set_point_in_each(LoopPoint::A, args, blocks, cx),
    ),
    Spec::block_with(
        "block.playback.ab_loop.set_b",
        "Set A-B Loop End",
        "Set where the part between A and B ends (B). If B is then before A, the two change \
         places. The part repeats only while the loop is on (`block.playback.ab_loop.on`). A live \
         stream does not repeat, but you can save the part (`block.playback.save_clip`). It fails \
         if B is less than 0.1 seconds from A, and for a cast of a live stream.",
        POINT,
        |args, block, _, cx| set_point(LoopPoint::B, args, block, cx),
    )
    .tells(&["block.playback.ab_loop_changed"])
    .keywords(&["repeat", "section", "part", "segment", "stop", "point b"])
    .works_without_args()
    .keys(&["'"])
    .in_window_with(
        "Set where the part between A and B ends (B) in every file in {window}. A file whose A is \
         less than 0.1 seconds from it, or a cast of a live stream, shows a note and stays as it \
         is.",
        |args, blocks, cx| set_point_in_each(LoopPoint::B, args, blocks, cx),
    ),
    Spec::block(
        "block.playback.ab_loop.clear",
        "Clear A-B Loop",
        "Clear both points of the A-B loop, which also turns it off. The file plays on from where \
         it is.",
        |block, _, cx| block.clear_ab_loop(cx),
    )
    .tells(&[
        "block.playback.ab_loop_changed",
        "block.playback.ab_loop.off",
    ])
    .keywords(&["repeat", "section", "part", "off", "stop"])
    .keys(&["alt-shift-l"])
    .in_window("Clear both points of the A-B loop of every file in {window}."),
    Spec::block_with(
        "block.playback.save_clip",
        "Save Clip…",
        "Save the part of the file or the stream between A and B as a file of its own, with all \
         its sound and subtitle tracks. The A-B loop can be on or off. A clip is a copy, or it is \
         exact. A copy has the quality of the file, but its video can start only at certain \
         frames, so it can start before A. An exact clip starts at A and ends at B, and has your \
         changes to the picture. For that, Plays encodes its video again, which needs a hardware \
         encoder. With no path, Plays asks for all that you do not give. Plays gets the part of a \
         stream from its server again. Of a live stream, you can save what Plays recorded, or what \
         the server keeps. It fails if a point is not set, if the server does not send the whole \
         part, for a live stream that nobody keeps, and while another clip of the block is saved.",
        CLIP,
        save_clip,
    )
    .returns(
        "{path, from, to, left_out} or null: the clip, which Plays sends once it is saved, or \
         null if you cancel it. The times are in seconds from the start of the file, or from where \
         a live stream was opened. `left_out` is the number of tracks that the format of the clip \
         cannot hold.",
    )
    .works_without_args()
    .keywords(&["cut", "trim", "export", "extract", "part", "a-b"]),
    Spec::block_with(
        "block.playback.stop_clip",
        "Stop Saving Clip",
        "Stop saving the block's clip. Nothing is left of its file. It fails if no clip is being \
         saved.",
        &[],
        |_, block, _, cx| match block.stop_clip(cx) {
            true => done(),
            false => Err(Error::failed("no clip is being saved")),
        },
    )
    .keywords(&["cancel", "cut", "trim", "export"]),
    Spec::block(
        "block.playback.faster",
        "Faster",
        "Play the block at the next higher speed, with its sound at the same pitch.",
        |block, _, cx| block.change_speed(true, cx),
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["speed", "fast", "rate", "tempo"])
    .keys(&["]"])
    .in_window(
        "Play every file in {window} at the next higher speed from its current one, with its sound \
         at the same pitch.",
    ),
    Spec::block(
        "block.playback.slower",
        "Slower",
        "Play the block at the next lower speed, with its sound at the same pitch.",
        |block, _, cx| block.change_speed(false, cx),
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["speed", "slow", "rate", "tempo"])
    .keys(&["["])
    .in_window(
        "Play every file in {window} at the next lower speed from its current one, with its sound \
         at the same pitch.",
    ),
    Spec::block(
        "block.playback.normal_speed",
        "Normal Speed",
        "Play the block at its own speed again.",
        |block, _, cx| block.set_speed(1.0, cx),
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["speed", "reset", "rate", "tempo"])
    .keys(&["backspace"])
    .in_window("Play every file in {window} at its own speed again."),
    Spec::block_with(
        "block.playback.set_speed",
        "Speed",
        "Play the block faster or slower, with its sound at the same pitch.",
        SPEED,
        |args, block, _, cx| {
            block.set_speed(speed(args)?, cx);
            done()
        },
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["fast", "slow", "rate", "tempo"])
    // How fast it plays: 1 at its own speed.
    .state(|target, cx| target::read_block(target, cx, |block, _| json!(block.speed())))
    .in_window_with(
        "Play every file in {window} faster or slower, with its sound at the same pitch.",
        set_speed_of_each,
    ),
    Spec::custom(
        "block.playback.sync_all",
        "Sync All to This Block",
        "Bring every file in every window to the same time as the block, and make each play or \
         pause as the block does.",
        Scope::Block,
        |_, target, cx| {
            let (_, block) = target::block(target, cx)?;
            all::sync_to(&block, cx);
            Ok(Value::Null)
        },
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.playing",
        "block.playback.paused",
    ])
    .keywords(&["every", "align", "same time"])
    .keys(&["j"]),
];

/// What opens a file, and plays it, other than a command: a playlist or
/// a folder's episodes going on.
const NEXT: &str = "a playlist going on to its next file, or a folder going on to its next \
                    episode, after a file plays to its end";

/// Where a file is, as the events of how it plays say.
const PLAYHEAD: &[EventField] = &[
    EventField::new(
        "position",
        "How far through the file it is, from 0 to 1. It is none while the duration is not known, \
         as for a live stream.",
    ),
    EventField::new("time", "Where it is, in seconds."),
    EventField::new(
        "frame",
        "The number of the frame that shows at that time, from 0, or none for sound alone.",
    ),
];

/// The events for playback.
pub const EVENTS: &[EventKind] = &[
    EventKind::block(
        "block.playback.loop.on",
        "A block's file now plays again from the start at its end.",
        &[],
    ),
    EventKind::block(
        "block.playback.loop.off",
        "A block's file now stops at its end.",
        &[],
    ),
    EventKind::block(
        "block.playback.ab_loop.on",
        "The part between A and B of a block's file now repeats.",
        &[],
    ),
    EventKind::block(
        "block.playback.ab_loop.off",
        "A block's file now plays on past B.",
        &[],
    )
    .causes(&["another file that opens in the block, which clears both points"]),
    EventKind::block(
        "block.playback.ab_loop_changed",
        "A point of the A-B loop of a block changed. The part from A to B repeats while the loop \
         is on.",
        &[
            EventField::new(
                "a",
                "Where the part starts, in seconds, or none if A is not set.",
            ),
            EventField::new(
                "b",
                "Where the part ends, in seconds, or none if B is not set.",
            ),
        ],
    )
    .causes(&["another file that opens in the block, which clears both points"]),
    EventKind::block(
        "block.playback.opened",
        "A file opened in a block, and it is paused at its start.",
        &[
            EventField::new(
                "title",
                "What its header shows without a label: the name of the file or of the stream.",
            ),
            EventField::new("file", "Its path, or none for a stream."),
            EventField::new("url", "The URL of the stream, or none for a file."),
            EventField::new(
                "duration",
                "How long it plays, in seconds, or none for a live stream.",
            ),
        ],
    )
    .causes(&[super::DROPPED, NEXT]),
    EventKind::block(
        "block.playback.open_failed",
        "A file failed to open.",
        &[EventField::new("error", "The reason.")],
    )
    .causes(&["a file that Plays cannot play, or a stream that it cannot reach"]),
    EventKind::block(
        "block.playback.failed",
        "A file stopped playing because of an error.",
        &[EventField::new("error", "The reason.")],
    )
    .causes(&["a damaged file, or a stream that went away"]),
    EventKind::block(
        "block.playback.playing",
        "A file began to play. This event comes once the file moves. It does not come while the \
         file is set to play but waits for data, such as just after it opens or after a seek.",
        PLAYHEAD,
    )
    .causes(&["a file that opens while Autoplay is on", NEXT]),
    EventKind::block("block.playback.paused", "A file paused.", PLAYHEAD),
    EventKind::block(
        "block.playback.seeked",
        "A seek moved a file to another time, here or on the device that it is cast to. The \
         payload tells where it went.",
        PLAYHEAD,
    ),
    EventKind::block(
        "block.playback.ended",
        "A file played to its end, and stopped there.",
        PLAYHEAD,
    )
    .causes(&["a file playing to its end"]),
    EventKind::block(
        "block.playback.position",
        "Where a file is as it plays. Only listeners who ask for positions get this event, at most \
         once a second, and only after the file moves.",
        &[
            EventField::new(
                "position",
                "How far through the file it is, from 0 to 1. It is none while the duration is not \
                 known, as for a live stream.",
            ),
            EventField::new("time", "Where it is, in seconds."),
            EventField::new(
                "frame",
                "The number of the frame that shows at that time, from 0, or none for sound alone.",
            ),
            EventField::new(
                "duration",
                "How long it plays, in seconds, or none for a live stream.",
            ),
        ],
    )
    .causes(&["a file playing"]),
    EventKind::block(
        "block.playback.speed_changed",
        "A block's file plays faster or slower.",
        &[EventField::new(
            "speed",
            "How fast it plays, as `block.playback.set_speed` takes it, where 1 is its own speed.",
        )],
    )
    .causes(&[
        "the start of a cast to a device that plays at its own speed, as all but another \
         Plays do",
    ]),
    EventKind::block(
        "block.playback.chapter_changed",
        "A file is now in another chapter.",
        &[EventField::new(
            "chapter",
            "The chapter, from 1, or none before the first chapter.",
        )],
    )
    .causes(&["a file playing into its next chapter"]),
    EventKind::block(
        "block.playback.track_changed",
        "Another track of a file plays, or no track of its kind plays.",
        &[
            EventField::new("kind", "The kind of track: video, audio or subtitles."),
            EventField::new(
                "track",
                "The track that plays, from 1 among the tracks of its kind as the tracks menu \
                 lists them, or none for no track.",
            ),
        ],
    ),
];

/// A time to play from.
const TIME: &[Arg] = &[Arg::required(
    "time",
    Kind::Number {
        min: 0.0,
        max: None,
    },
    "Seconds from the start, where a time past the end means the end.",
)];

/// What turning the A-B loop on or off tells.
const AB_LOOP_TURNED: &[&str] = &["block.playback.ab_loop.on", "block.playback.ab_loop.off"];

/// A point of the A-B loop.
const POINT: &[Arg] = &[Arg::optional(
    "time",
    Kind::Number {
        min: 0.0,
        max: None,
    },
    "Seconds from the start, where a time past the end means the end. Without it, the point is \
     where the file is.",
)];

/// Where to save a clip, and how.
const CLIP: &[Arg] = &[
    Arg::optional(
        "path",
        Kind::Text,
        "The full path of the new file. Its extension is the format: `.mp4`, `.mov` or `.mkv`, or \
         `.m4a` or `.mka` for sound. With no extension, Plays adds that of the format that holds \
         most tracks. If there is a file at the path, the command fails. With no path, you pick \
         it in a dialog.",
    )
    .path(),
    Arg::optional(
        "exact",
        Kind::Toggle,
        "True for an exact clip, and false for a copy. If it is not given, a clip with a path is a \
         copy, and Plays asks for one without.",
    ),
];

/// How far through the file to play from.
const PERCENT: &[Arg] = &[Arg::required(
    "percent",
    Kind::Number {
        min: 0.0,
        max: Some(100.0),
    },
    "How far through the file, from 0 at its start to 100 at its end.",
)];

/// How fast to play.
const SPEED: &[Arg] = &[Arg::required(
    "speed",
    Kind::Number {
        min: MIN_SPEED,
        max: Some(MAX_SPEED),
    },
    "How fast to play: 1 is its own speed, 2 is twice as fast, and 0.5 is half as fast.",
)];

/// A chapter to play from.
const CHAPTER: &[Arg] = &[Arg::required(
    "number",
    Kind::Integer { min: 1 },
    "The number of the chapter, from 1.",
)];

/// A file to play instead.
const FILE: &[Arg] = &[Arg::required(
    "path",
    Kind::Text,
    "The file's full path, or its file:// URL.",
)
.path()];

#[derive(Deserialize)]
struct Speed {
    speed: f64,
}

/// The speed `args` say.
fn speed(args: Args) -> Result<f64, Error> {
    let Speed { speed } = args.read()?;
    Ok(speed)
}

/// Play each as fast as `args` say.
fn set_speed_of_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let speed = speed(args)?;
    blocks.each(cx, |block, cx| block.set_speed(speed, cx));
    done()
}

#[derive(Deserialize)]
struct Chapter {
    number: usize,
}

#[derive(Deserialize)]
struct Seek {
    time: Seconds,
}

#[derive(Deserialize)]
struct Point {
    time: Option<Seconds>,
}

#[derive(Deserialize)]
struct Clip {
    path: Option<PathBuf>,
    exact: Option<bool>,
}

#[derive(Deserialize)]
struct SeekPercent {
    percent: f64,
}

#[derive(Deserialize)]
struct PlayFile {
    path: String,
}

/// The full path of the file `args` name, by itself or by its file://
/// URL, as one whose name isn't UTF-8 is named (`media::source::address`).
fn file(args: Args) -> Result<PathBuf, Error> {
    let PlayFile { path: given } = args.read()?;
    let path = source::addressed(&given);
    if !path.is_absolute() || contains_nul(&path) {
        let why = format!("{given}: give a file's full path");
        return Err(Error::bad_args(args.command, why));
    }
    Ok(path)
}

/// Play each from the time `args` say.
fn seek_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let Seek { time } = args.read()?;
    blocks.each(cx, |block, cx| block.seek_to(time, cx));
    done()
}

/// Turn the A-B loop of `block` as `switch` says.
fn turn_ab_loop(switch: Switch, block: &mut Block, cx: &mut Context<Block>) -> Outcome {
    block
        .turn_ab_loop(|on| switch.turn(on), cx)
        .map_err(refused)?;
    done()
}

/// Set `point` of `block`, as `args` say.
/// Save the part of `block`'s file between A and B, answering once it is.
fn save_clip(
    args: Args,
    block: &mut Block,
    window: &mut Window,
    cx: &mut Context<Block>,
) -> Outcome {
    let Clip { path, exact } = args.read()?;
    if let Some(path) = path.as_ref().filter(|path| !path.is_absolute()) {
        let why = format!("{}: give a file's full path", path.display());
        return Err(Error::bad_args(args.command, why));
    }
    let saving = block
        .save_clip(HowToSave { path, exact }, window, cx)
        .map_err(Error::failed)?;
    let milliseconds = |seconds: f64| (seconds * 1000.0).round() / 1000.0;
    let answer = cx.background_spawn(async move {
        let saved = saving.await.map_err(Error::failed)?;
        Ok(saved.map_or(Value::Null, |clip| {
            json!({
                "path": Source::File(clip.path).address(),
                "from": milliseconds(clip.from),
                "to": milliseconds(clip.to),
                "left_out": clip.left_out,
            })
        }))
    });
    api::answer_later(answer, cx);
    Ok(Value::Null)
}

fn set_point(point: LoopPoint, args: Args, block: &mut Block, cx: &mut Context<Block>) -> Outcome {
    let Point { time } = args.read()?;
    block.set_loop_point(point, time, cx).map_err(refused)?;
    done()
}

/// The error for a change to the A-B loop that wasn't made.
fn refused(why: Refused) -> Error {
    Error::failed(why.note())
}

/// Set `point` in each, as `args` say. Those that refuse say so in their
/// notes.
fn set_point_in_each(point: LoopPoint, args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let Point { time } = args.read()?;
    blocks.each(cx, |block, cx| {
        let _ = block.set_loop_point(point, time, cx);
    });
    done()
}

/// Play each from as far through its file as `args` say.
fn seek_each_to_percent(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let SeekPercent { percent } = args.read()?;
    blocks.each(cx, |block, cx| block.seek_to_percent(percent, cx));
    done()
}

/// Play each that has the chapter `args` number from its start.
fn go_to_chapter_in_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let Chapter { number } = args.read()?;
    if blocks.go_to_chapter(number - 1, cx) {
        done()
    } else {
        Err(Error::not_found("chapter", number.to_string()))
    }
}

/// Play the file `args` name instead of each.
fn play_file_in_each(args: Args, blocks: &Blocks, cx: &mut App) -> Outcome {
    let path = file(args)?;
    blocks.each(cx, |block, cx| block.play_instead(path.clone(), cx));
    done()
}

/// What the commands showing or hiding the countdown to the next episode
/// are found by.
const COUNTDOWN_KEYWORDS: &[&str] = &["up next", "autoplay", "episode", "timer", "ring"];

/// Count down to the next episode, or not, as `switch` says, and keep it
/// so.
fn switch_countdown(switch: Switch, cx: &mut App) {
    Settings::update(cx, Save::Now, |settings| {
        settings.next_episode_countdown = switch.turn(settings.next_episode_countdown);
    });
}

/// How far the seek commands skip.
fn seek_step(cx: &App) -> Seconds {
    Seconds(f64::from(cx.global::<Settings>().seek_step_seconds))
}

/// Returns the action that sets the playback speed of the active block. Normal
/// speed is 1.
pub fn set_speed(speed: f64) -> Run {
    Run::with("block.playback.set_speed", json!({"speed": speed}))
}

/// Returns the action that moves the active block to the start of a chapter.
/// The first chapter is 1.
pub fn go_to_chapter(number: usize) -> Run {
    Run::with("block.playback.go_to_chapter", json!({"number": number}))
}

/// Returns the action that moves the active block to `percent` of the duration
/// of its file, from 0 to 100.
pub fn seek_to_percent(percent: usize) -> Run {
    Run::with(
        "block.playback.seek_to_percent",
        json!({"percent": percent}),
    )
}

#[cfg(test)]
#[path = "tests/playback.rs"]
mod tests;
