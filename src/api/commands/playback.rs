//! `playback`: playing a block, its chapters, the files beside it in its
//! folder, and how fast; and every block in a window, or in every window,
//! at once.

use std::path::PathBuf;

use gpui::App;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Switch, done};
use crate::api::args::{Arg, Kind};
use crate::api::events::{EventField, EventKind};
use crate::api::registry::{Args, Outcome, Scope, Spec};
use crate::api::target;
use crate::api::{Error, Run};
use crate::block::Block;
use crate::files;
use crate::media::tempo::{MAX_SPEED, MIN_SPEED};
use crate::player_window::all::{self, Players};
use crate::settings::{Save, Settings};

pub const COMMANDS: &[Spec] = &[
    Spec::block(
        "block.playback.play_pause",
        "Play/Pause",
        "If the block plays, pause it. If not, play it.",
        |player, _, cx| player.play_pause(cx),
    )
    .tells(&["block.playback.playing", "block.playback.paused"])
    .keywords(&["play", "pause", "resume", "stop"])
    .keys(&["space", "p"]),
    Spec::block(
        "block.playback.play",
        "Play",
        "Play the block, unless it plays already. If it played to its end, play it from the start.",
        |player, _, cx| {
            player.play();
            cx.notify();
        },
    )
    .tells(&["block.playback.playing"])
    .keywords(&["resume", "start", "unpause"]),
    Spec::block(
        "block.playback.pause",
        "Pause",
        "Pause the block, unless it is paused already.",
        |player, _, cx| {
            player.pause();
            cx.notify();
        },
    )
    .tells(&["block.playback.paused"])
    .keywords(&["stop", "hold"]),
    Spec::block_with(
        "block.playback.seek",
        "Seek To",
        "Play from a time in the file, here or on the device that it is cast to.",
        TIME,
        |args, player, _, cx| {
            let Seek { time } = args.read()?;
            player.seek_to(time, cx);
            done()
        },
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.ended",
        "block.playback.chapter_changed",
    ])
    .keywords(&["jump", "position", "time", "go to", "scrub"]),
    Spec::block_with(
        "block.playback.seek_to_percent",
        "Seek to Percent",
        "Play from a part of the way through the file, as its seek bar has it there, here or on \
         the device that it is cast to. The keys 1 to 9 seek to 10% to 90%. A stream of no known \
         length shows a note and does not seek.",
        PERCENT,
        |args, player, _, cx| {
            let SeekPercent { percent } = args.read()?;
            player.seek_to_percent(percent, cx);
            done()
        },
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.ended",
        "block.playback.chapter_changed",
    ])
    .keywords(&["jump", "position", "percent", "part", "go to"]),
    Spec::block(
        "block.playback.seek_forward",
        "Seek Forward",
        "Skip ahead by the seek step set in Settings.",
        |player, _, cx| {
            let step = seek_step(cx);
            player.seek_by(step, cx);
        },
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.ended",
        "block.playback.chapter_changed",
    ])
    .keywords(&["skip", "forward", "jump"])
    .keys(&["right"]),
    Spec::block(
        "block.playback.seek_backward",
        "Seek Backward",
        "Skip back by the seek step set in Settings.",
        |player, _, cx| {
            let step = seek_step(cx);
            player.seek_by(-step, cx);
        },
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["skip", "back", "rewind", "jump"])
    .keys(&["left"]),
    Spec::block(
        "block.playback.next_frame",
        "Next Frame",
        "Pause and show the next frame.",
        |player, _, cx| player.step_frame(1.0, cx),
    )
    .tells(&["block.playback.paused", "block.playback.seeked"])
    .keywords(&["step"])
    .keys(&["alt-right", ".", ">"]),
    Spec::block(
        "block.playback.previous_frame",
        "Previous Frame",
        "Pause and show the frame before.",
        |player, _, cx| player.step_frame(-1.0, cx),
    )
    .tells(&["block.playback.paused", "block.playback.seeked"])
    .keywords(&["step", "back"])
    .keys(&["alt-left", ",", "<"]),
    Spec::block(
        "block.playback.next_chapter",
        "Next Chapter",
        "Play from the start of the next chapter.",
        |player, _, cx| player.next_chapter(cx),
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["skip"])
    .keys(&["pagedown"]),
    Spec::block(
        "block.playback.previous_chapter",
        "Previous Chapter",
        "Play from the start of this chapter. If the file is near the start of this chapter, play \
         from the start of the chapter before.",
        |player, _, cx| player.previous_chapter(cx),
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["back"])
    .keys(&["pageup"]),
    Spec::block(
        "block.playback.skip",
        "Skip Intro or Credits",
        "Skip past the intro or the credits that play, as the chapters mark them. In the credits \
         that end a video, or in its last seconds while the countdown to it shows, play its next \
         episode instead. That is the file after it in its playlist, or else the file in its \
         folder with a number one higher.",
        |player, _, cx| player.skip(cx),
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
        |player, _, cx| player.stay(cx),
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
    .state(|target, cx| target::read_block(target, cx, |player, _| json!(player.stays()))),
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
        |args, player, _, cx| {
            let Chapter { number } = args.read()?;
            if number > player.chapters().len() {
                return Err(Error::not_found("chapter", number.to_string()));
            }
            player.go_to_chapter(number - 1, cx);
            done()
        },
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["chapters", "jump", "skip"])
    // The chapter it's in, from 1.
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| {
            player
                .chapter()
                .map_or(Value::Null, |index| json!(index + 1))
        })
    }),
    Spec::block(
        "block.playback.restart",
        "Restart",
        "Play from the start.",
        |player, _, cx| player.restart(cx),
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["beginning", "rewind"])
    .keys(&["home"]),
    Spec::block(
        "block.playback.go_live",
        "Go Live",
        "If a live stream plays behind, play it from where the stream is now.",
        |player, _, cx| player.go_live(cx),
    )
    .keywords(&["live", "edge", "now", "stream", "catch up"])
    .keys(&["end"]),
    Spec::block(
        "block.playback.previous_file",
        "Previous File",
        "Play the file before this one in its playlist, or else in its folder, instead. It plays \
         in the languages picked in this file, and with the delays of this file, unless it has \
         delays of its own.",
        |player, _, cx| player.open_neighbor(-1, cx),
    )
    .tells(&["block.playback.opened", "block.playback.playing"])
    .keywords(&["folder", "episode", "back"])
    .keys(&["secondary-left"]),
    Spec::block(
        "block.playback.next_file",
        "Next File",
        "Play the file after this one in its playlist, or else in its folder, instead. It plays in \
         the languages picked in this file, and with the delays of this file, unless it has delays \
         of its own.",
        |player, _, cx| player.open_neighbor(1, cx),
    )
    .tells(&["block.playback.opened", "block.playback.playing"])
    .keywords(&["folder", "episode", "skip"])
    .keys(&["secondary-right"]),
    Spec::block_with(
        "block.playback.play_file",
        "Play File Instead",
        "Play another file in the block instead, for example a file in its folder. The new file \
         plays at the same volume, muted and looping as this file is. It plays in the languages \
         picked in this file, and with the delays of this file, unless it has delays of its own. \
         If this file plays, the new file plays too.",
        FILE,
        |args, player, _, cx| {
            player.play_instead(file(args)?, cx);
            done()
        },
    )
    .tells(&["block.playback.opened", "block.playback.playing"])
    .keywords(&["open", "folder", "episode", "switch", "replace"]),
    Spec::block(
        "block.playback.loop.toggle",
        "Loop",
        "Play the file again from the start at its end, or stop at its end.",
        |player, _, cx| player.turn_loop(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.playback.loop.on", "block.playback.loop.off"])
    .keywords(&["repeat"])
    .keys(&["l"])
    .state(|target, cx| target::read_block(target, cx, |player, _| json!(player.is_looping()))),
    Spec::block(
        "block.playback.loop.on",
        "Start Looping",
        "Play the file again from the start at its end, unless it loops already.",
        |player, _, cx| player.turn_loop(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.playback.loop.on"])
    .keywords(&["repeat", "loop"]),
    Spec::block(
        "block.playback.loop.off",
        "Stop Looping",
        "Stop the file at its end, unless it stops there already.",
        |player, _, cx| player.turn_loop(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.playback.loop.off"])
    .keywords(&["repeat", "loop", "once"]),
    Spec::block(
        "block.playback.faster",
        "Faster",
        "Play the block at the next higher speed, with its sound at the same pitch.",
        |player, _, cx| player.change_speed(true, cx),
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["speed", "fast", "rate", "tempo"])
    .keys(&["]"]),
    Spec::block(
        "block.playback.slower",
        "Slower",
        "Play the block at the next lower speed, with its sound at the same pitch.",
        |player, _, cx| player.change_speed(false, cx),
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["speed", "slow", "rate", "tempo"])
    .keys(&["["]),
    Spec::block(
        "block.playback.normal_speed",
        "Normal Speed",
        "Play the block at its own speed again.",
        |player, _, cx| player.set_speed(1.0, cx),
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["speed", "reset", "rate", "tempo"])
    .keys(&["backspace"]),
    Spec::block_with(
        "block.playback.set_speed",
        "Speed",
        "Play the block faster or slower, with its sound at the same pitch.",
        SPEED,
        |args, player, _, cx| {
            player.set_speed(speed(args)?, cx);
            done()
        },
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["fast", "slow", "rate", "tempo"])
    // How fast it plays: 1 at its own speed.
    .state(|target, cx| target::read_block(target, cx, |player, _| json!(player.speed()))),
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
    Spec::blocks(
        "window.playback.play_pause",
        "Play/Pause in Window",
        "If any of the files in the window plays, pause them all. If not, play them all.",
        |players, cx| players.play_pause(cx),
    )
    .tells(&["block.playback.playing", "block.playback.paused"])
    .keywords(&["every", "all", "play", "pause"])
    .every_window_keys(&["shift-space"]),
    Spec::blocks(
        "window.playback.play",
        "Play in Window",
        "Play every file in the window.",
        |players, cx| players.set_playing(true, cx),
    )
    .tells(&["block.playback.playing"])
    .keywords(&["every", "all", "resume"]),
    Spec::blocks(
        "window.playback.pause",
        "Pause in Window",
        "Pause every file in the window.",
        |players, cx| players.set_playing(false, cx),
    )
    .tells(&["block.playback.paused"])
    .keywords(&["every", "all", "stop"]),
    Spec::blocks_with(
        "window.playback.seek",
        "Seek To in Window",
        "Play every file in the window from a time in the file.",
        TIME,
        seek_each,
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.ended",
        "block.playback.chapter_changed",
    ])
    .keywords(&["every", "all", "jump", "position", "time"]),
    Spec::blocks_with(
        "window.playback.seek_to_percent",
        "Seek to Percent in Window",
        "Play every file in the window from a part of the way through it. A stream of no known \
         length shows a note and does not seek.",
        PERCENT,
        seek_each_to_percent,
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.ended",
        "block.playback.chapter_changed",
    ])
    .keywords(&["every", "all", "jump", "position", "percent", "part"]),
    Spec::blocks(
        "window.playback.seek_forward",
        "Seek Forward in Window",
        "Skip every file in the window ahead by the seek step.",
        |players, cx| {
            let step = seek_step(cx);
            players.each(cx, |player, cx| player.seek_by(step, cx));
        },
    )
    .tells(&[
        "block.playback.seeked",
        "block.playback.ended",
        "block.playback.chapter_changed",
    ])
    .keywords(&["every", "all", "skip", "jump"])
    .every_window_keys(&["shift-right"]),
    Spec::blocks(
        "window.playback.seek_backward",
        "Seek Backward in Window",
        "Skip every file in the window back by the seek step.",
        |players, cx| {
            let step = seek_step(cx);
            players.each(cx, |player, cx| player.seek_by(-step, cx));
        },
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["every", "all", "rewind", "jump"])
    .every_window_keys(&["shift-left"]),
    Spec::blocks(
        "window.playback.next_frame",
        "Next Frame in Window",
        "Pause every file in the window and show its next frame.",
        |players, cx| players.each(cx, |player, cx| player.step_frame(1.0, cx)),
    )
    .tells(&["block.playback.paused", "block.playback.seeked"])
    .keywords(&["every", "all", "step"])
    .every_window_keys(&["alt-shift-right"]),
    Spec::blocks(
        "window.playback.previous_frame",
        "Previous Frame in Window",
        "Pause every file in the window and show the frame before.",
        |players, cx| players.each(cx, |player, cx| player.step_frame(-1.0, cx)),
    )
    .tells(&["block.playback.paused", "block.playback.seeked"])
    .keywords(&["every", "all", "step", "back"])
    .every_window_keys(&["alt-shift-left"]),
    Spec::blocks(
        "window.playback.next_chapter",
        "Next Chapter in Window",
        "Play every file in the window from the start of its next chapter.",
        |players, cx| players.each(cx, Block::next_chapter),
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["every", "all", "skip"]),
    Spec::blocks(
        "window.playback.previous_chapter",
        "Previous Chapter in Window",
        "Play every file in the window from the start of its chapter. If a file is near the start \
         of its chapter, play it from the start of the chapter before.",
        |players, cx| players.each(cx, Block::previous_chapter),
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["every", "all", "back"]),
    Spec::blocks_with(
        "window.playback.go_to_chapter",
        "Go to Chapter in Window",
        "Play each file in the window that has the chapter, from the start of that chapter.",
        CHAPTER,
        go_to_chapter_in_each,
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["every", "all", "chapters", "jump"]),
    Spec::blocks(
        "window.playback.restart",
        "Restart in Window",
        "Play every file in the window from the start.",
        |players, cx| players.each(cx, Block::restart),
    )
    .tells(&["block.playback.seeked", "block.playback.chapter_changed"])
    .keywords(&["every", "all", "beginning", "rewind"])
    .every_window_keys(&["shift-home"]),
    Spec::blocks(
        "window.playback.go_live",
        "Go Live in Window",
        "Play every live stream in the window from where it is now.",
        |players, cx| players.each(cx, Block::go_live),
    )
    .keywords(&["every", "all", "live", "edge", "now", "stream"])
    .every_window_keys(&["shift-end"]),
    Spec::blocks(
        "window.playback.previous_file",
        "Previous File in Window",
        "For every file in the window, play the file before it in its playlist, or else in its \
         folder, instead. Each new file plays in the languages picked in the old file. It also \
         takes the delays of the old file, unless it has delays of its own.",
        |players, cx| players.each(cx, |player, cx| player.open_neighbor(-1, cx)),
    )
    .tells(&["block.playback.opened", "block.playback.playing"])
    .keywords(&["every", "all", "folder", "episode", "back"]),
    Spec::blocks(
        "window.playback.next_file",
        "Next File in Window",
        "For every file in the window, play the file after it in its playlist, or else in its \
         folder, instead. Each new file plays in the languages picked in the old file. It also \
         takes the delays of the old file, unless it has delays of its own.",
        |players, cx| players.each(cx, |player, cx| player.open_neighbor(1, cx)),
    )
    .tells(&["block.playback.opened", "block.playback.playing"])
    .keywords(&["every", "all", "folder", "episode", "skip"]),
    Spec::blocks_with(
        "window.playback.play_file",
        "Play File Instead in Window",
        "Play another file instead of every file in the window. In each block, the new file plays \
         at the volume of the old file, muted and looping as the old file is. It plays in the \
         languages picked in the old file, and with the delays of the old file, unless it has \
         delays of its own. If the old file plays, the new file plays too.",
        FILE,
        play_file_in_each,
    )
    .tells(&["block.playback.opened", "block.playback.playing"])
    .keywords(&["every", "all", "open", "switch", "replace"]),
    Spec::blocks(
        "window.playback.loop.toggle",
        "Loop in Window",
        "Play every file in the window again from the start at its end, unless all of them loop \
         already. If they do, stop them all at their end.",
        |players, cx| players.turn_loop(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.playback.loop.on", "block.playback.loop.off"])
    .keywords(&["every", "all", "repeat"]),
    Spec::blocks(
        "window.playback.loop.on",
        "Start Looping in Window",
        "Play every file in the window again from the start at its end.",
        |players, cx| players.turn_loop(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.playback.loop.on"])
    .keywords(&["every", "all", "repeat", "loop"]),
    Spec::blocks(
        "window.playback.loop.off",
        "Stop Looping in Window",
        "Stop every file in the window at its end.",
        |players, cx| players.turn_loop(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.playback.loop.off"])
    .keywords(&["every", "all", "repeat", "loop", "once"]),
    Spec::blocks(
        "window.playback.faster",
        "Faster in Window",
        "Play every file in the window at the next higher speed from its current one, with its \
         sound at the same pitch.",
        |players, cx| players.each(cx, |player, cx| player.change_speed(true, cx)),
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["every", "all", "speed", "fast", "rate"]),
    Spec::blocks(
        "window.playback.slower",
        "Slower in Window",
        "Play every file in the window at the next lower speed from its current one, with its \
         sound at the same pitch.",
        |players, cx| players.each(cx, |player, cx| player.change_speed(false, cx)),
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["every", "all", "speed", "slow", "rate"]),
    Spec::blocks(
        "window.playback.normal_speed",
        "Normal Speed in Window",
        "Play every file in the window at its own speed again.",
        |players, cx| players.each(cx, |player, cx| player.set_speed(1.0, cx)),
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["every", "all", "speed", "reset", "rate"]),
    Spec::blocks_with(
        "window.playback.set_speed",
        "Speed in Window",
        "Play every file in the window faster or slower, with its sound at the same pitch.",
        SPEED,
        set_speed_of_each,
    )
    .tells(&["block.playback.speed_changed"])
    .keywords(&["every", "all", "fast", "slow", "rate"]),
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

/// How files play: the blocks' events about them.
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
    .causes(&["the start of a cast, which plays at its own speed"]),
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
fn set_speed_of_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let speed = speed(args)?;
    players.each(cx, |player, cx| player.set_speed(speed, cx));
    done()
}

#[derive(Deserialize)]
struct Chapter {
    number: usize,
}

#[derive(Deserialize)]
struct Seek {
    time: f64,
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
/// URL, as one whose name isn't UTF-8 is named (`files::address`).
fn file(args: Args) -> Result<PathBuf, Error> {
    let PlayFile { path: given } = args.read()?;
    let path = files::addressed(&given);
    if !path.is_absolute() {
        let why = format!("{given}: give a file's full path");
        return Err(Error::bad_args(args.command, why));
    }
    Ok(path)
}

/// Play each from the time `args` say.
fn seek_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let Seek { time } = args.read()?;
    players.each(cx, |player, cx| player.seek_to(time, cx));
    done()
}

/// Play each from as far through its file as `args` say.
fn seek_each_to_percent(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let SeekPercent { percent } = args.read()?;
    players.each(cx, |player, cx| player.seek_to_percent(percent, cx));
    done()
}

/// Play each that has the chapter `args` number from its start.
fn go_to_chapter_in_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let Chapter { number } = args.read()?;
    if players.go_to_chapter(number - 1, cx) {
        done()
    } else {
        Err(Error::not_found("chapter", number.to_string()))
    }
}

/// Play the file `args` name instead of each.
fn play_file_in_each(args: Args, players: &Players, cx: &mut App) -> Outcome {
    let path = file(args)?;
    players.each(cx, |player, cx| player.play_instead(path.clone(), cx));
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
fn seek_step(cx: &App) -> f64 {
    f64::from(cx.global::<Settings>().seek_step_seconds)
}

/// Play the block in front at `speed`.
pub fn set_speed(speed: f64) -> Run {
    Run::with("block.playback.set_speed", json!({"speed": speed}))
}

/// Play the block in front from the start of chapter `number`, from 1.
pub fn go_to_chapter(number: usize) -> Run {
    Run::with("block.playback.go_to_chapter", json!({"number": number}))
}

/// Play the block in front from `percent` of the way through its file.
pub fn seek_to_percent(percent: usize) -> Run {
    Run::with(
        "block.playback.seek_to_percent",
        json!({"percent": percent}),
    )
}

#[cfg(test)]
#[path = "tests/playback.rs"]
mod tests;
