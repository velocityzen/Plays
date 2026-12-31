//! Commands and events for the blocks in a window (`block.`).
//!
//! They close, focus, move, zoom and float blocks. They also show or hide the
//! panels, the console and Picture in Picture of a block.

use gpui::{App, Context, Entity};
use serde::Deserialize;
use serde_json::{Value, json};

use super::window::{PANELS_SHOWN, ShowPanels};
use super::{Switch, done, panels_told, video};
use crate::api::args::{Arg, Kind};
use crate::api::events::{BLOCK_PANELS, EventField, EventKind};
use crate::api::registry::{Args, Outcome, Reach, Scope, Spec, on_mac};
use crate::api::target::{self, Target};
use crate::api::{Error, Run};
use crate::block::Block;
use crate::player_window::{
    Frame, PlayerWindowHandle, Side, Toward, block_label_taken, parse_label,
};
use crate::settings::{OverVideo, Panel};

/// The commands for the blocks in a window.
pub const COMMANDS: &[Spec] = &[
    Spec::query(
        "block.ls",
        "List Blocks",
        "List the blocks in the window, in the order of the grid. Those that float come last.",
        Scope::Window,
        "[{id, label, title, file, url, playing, opened, error, number, read, front, floating: {x, \
         y, width, height} or null}]: for each block, its id, its label (or null) and the name of \
         its file. Then the path of the file or the URL of the stream, and null for the other. The \
         URL has no user, password or query. Then whether the block plays and whether its file \
         opened. Then why it did not open or why it stopped playing, or null. If this is null and \
         the file did not open yet, the file is still opening. Then its place from 1, its place \
         from 1 as the blocks are read (as block.focus.number counts them), and whether keys go to \
         it. Last, where it floats over the other blocks, or null. `x` and `y` are as \
         block.float.set_position takes them, and `width` and `height` as block.float.set_size \
         takes them. `height` is null for a block as tall as its picture.",
        |_, target, cx| {
            let window = target::window(target, cx)?;
            Ok(Value::from(target::read(window, cx)?.blocks_listed(cx)))
        },
    )
    .keywords(&["list", "ls", "blocks", "files"]),
    Spec::query(
        "block.inspect",
        "Inspect Block",
        "Tell all about the block: what it plays, where it is, and how it is set to play.",
        Scope::Block,
        "{as block.ls, window, window_title, position, duration, frame_rate, ended, buffering, \
         volume, muted, speed, behind_live, looping, ab_loop: {a, b, on} or null, \
         tracks: {video, audio, subtitles: [{number, label, language, title, codec, format, \
         default, forced, hearing_impaired, file}]}, picked: {video, audio, subtitles}, forced_subtitles, delays: {audio, subtitles}, \
         subtitle_speed: {from, to} or null, effects: {night_mode, dialogue_boost, same_loudness, \
         equalizer: {on, bands}, skip_silence}, picture: {turns, mirrored, aspect_ratio, crop, fit, \
         zoom, center: {x, y}, projection, color_format, \
         facing: {yaw, pitch}, upscaling, deinterlace, deblocking, debanding, tone_mapping}, \
         chapter, chapters: [{number, name, start, end}], casting: {id, kind, name} or null, \
         output: {id, name} or null, visible, skip: {label, to} or {label, countdown} or null, \
         stays, saving_clip}: the fields of block.ls, and the id and title of its window. Times are in seconds, \
         and the duration is null for a live stream. The frame rate is in frames a second, or null \
         for sound alone. `buffering` tells whether the block waits for data to play from. It does \
         so just after it opens or seeks, or after a stream runs out of data. The volume is in \
         percent, from 0 to 200. The speed is 1 at the file's own speed, as block.playback.set_speed takes it. \
         `behind_live` is how many seconds a live stream plays behind its live edge, and null for \
         a file. `ab_loop` gives the points of the A-B loop, each null if it is not set, and \
         whether the loop is on. Without points, it is null. Tracks and chapters have numbers from 1. `picked` and `chapter` give the picked \
         tracks and the chapter by number, or null. `forced_subtitles` tells whether the subtitles \
         on screen show only their forced events. Delays are in seconds. `subtitle_speed` gives \
         the frame rate that the subtitles were timed for, and the frame rate of the video. It is \
         null for subtitles that play as timed. `effects` tells which sound effects are on \
         (block.audio.night_mode.on, block.audio.dialogue_boost.on, block.audio.same_loudness.on, \
         block.audio.equalizer.on, block.audio.skip_silence.on), and gives the gain of each band of the equalizer in decibels, \
         also while it is off. `turns` counts quarter turns clockwise. `fit` is \
         fit or fill, as block.fit takes it. `zoom` is in percent, as block.video.set_zoom takes it, \
         and `center` is the point of the picture in the middle of the block, in percent of the \
         picture. `projection` is as block.video.set_projection takes it, from the file if the user \
         set none. `color_format` is as block.video.set_color_format takes it, or null if the block \
         uses the label of the file. `facing` is where the view of 360° video looks, in degrees to the right and up \
         from the front. `upscaling` is as block.video.set_upscaling takes it. \
         `deinterlace` tells whether the block deinterlaces its video (block.video.deinterlace.on), \
         `deblocking` is as block.video.set_deblocking takes it, `debanding` is as \
         block.video.set_debanding takes it, and `tone_mapping` is as \
         block.video.set_tone_mapping takes its curve. `output` is the \
         output of its own that the block plays through. `visible` lists the panels over its video \
         that it shows, from controls, top_bar, track_switcher and notes. `skip` gives Skip as its \
         button shows it and as block.playback.skip does it. Its label is Skip Intro or Skip \
         Credits, which skip to `to`. The label can also be Next Episode, with the seconds left in \
         the countdown to it. `countdown` is null while it does not count down. `stays` \
         tells whether going on to the next file is canceled (block.playback.stay). `saving_clip` \
         is how much of a clip came from its stream, or then how much is saved, from 0 to 1, or \
         null if neither goes on (block.playback.save_clip).",
        |_, target, cx| {
            let (window, block) = target::block(target, cx)?;
            target::read(window, cx)?
                .inspect_block(&block, cx)
                .ok_or_else(closed)
        },
    )
    .keywords(&["info", "details", "describe", "tracks", "position"]),
    Spec::custom(
        "block.focus",
        "Go to Block",
        "Put the block in front so that keys go to it, and bring its window to the front.",
        Scope::Block,
        focus,
    )
    .tells(&["window.active_changed", "block.active_changed"])
    .keywords(&["switch", "select", "show", "activate"])
    // The block in front is in front already.
    .needs_target(),
    Spec::custom(
        "block.close",
        "Close Block",
        "Close the block's file. The window stays open, and it is empty after its last file \
         closes. If Settings let Plays keep running with no window open, the window closes with \
         its last file. If the block is in front, the block that was in front or opened most \
         recently before it comes in front.",
        Scope::Block,
        close,
    )
    .tells(&[
        "block.closed",
        "window.layout_changed",
        "block.float.off",
        "block.active_changed",
    ])
    .keywords(&["remove", "stop"])
    .keys(&["secondary-w"])
    // Typing a URL over the blocks too, but where a key that works anywhere
    // is this one's as well, as Close Window's ⌘W is, that one wins.
    .reach(Reach::Files),
    Spec::custom(
        "block.close_all",
        "Close All Files",
        "Close every file in the window. The window stays open and empty. If Settings let Plays \
         keep running with no window open, the window closes too.",
        Scope::Blocks,
        |_, target, cx| {
            target::in_window(target, cx, |player_window, _, cx| {
                player_window.close_all(cx);
                done()
            })
        },
    )
    .tells(&[
        "block.closed",
        "window.layout_changed",
        "block.active_changed",
    ])
    .keywords(&["clear", "remove", "stop"])
    .keys(&["secondary-shift-w"])
    .reach(Reach::Files),
    Spec::custom(
        "block.close_others",
        "Close Other Files",
        "Close every file in the window except the block's file.",
        Scope::Block,
        close_others,
    )
    .tells(&[
        "block.closed",
        "window.layout_changed",
        "block.float.off",
        "block.active_changed",
    ])
    .keywords(&["close all", "others", "keep", "remove"]),
    Spec::window(
        "block.focus.left",
        "Focus Block to the Left",
        "Send keys to the block to the left of the one that they go to now.",
        |player_window, _, cx| player_window.focus_block(Toward::Left, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-alt-left"]),
    Spec::window(
        "block.focus.right",
        "Focus Block to the Right",
        "Send keys to the block to the right of the one that they go to now.",
        |player_window, _, cx| player_window.focus_block(Toward::Right, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-alt-right"]),
    Spec::window(
        "block.focus.up",
        "Focus Block Above",
        "Send keys to the block above the one that they go to now.",
        |player_window, _, cx| player_window.focus_block(Toward::Up, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-alt-up"]),
    Spec::window(
        "block.focus.down",
        "Focus Block Below",
        "Send keys to the block below the one that they go to now.",
        |player_window, _, cx| player_window.focus_block(Toward::Down, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-alt-down"]),
    Spec::window(
        "block.focus.previous",
        "Focus Previous Block",
        "Send keys to the block before the one that they go to now. From the first block, keys go \
         to the last one.",
        |player_window, _, cx| player_window.focus_block(Toward::Previous, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-["]),
    Spec::window(
        "block.focus.next",
        "Focus Next Block",
        "Send keys to the block after the one that they go to now. From the last block, keys go to \
         the first one.",
        |player_window, _, cx| player_window.focus_block(Toward::Next, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-]"]),
    Spec::window_with(
        "block.focus.number",
        "Focus Block by Number",
        "Send keys to the block of a number, counted from 1 as the blocks are read: row by row \
         from the top, each row from the left. ⌘1 to ⌘9 go to the first nine blocks.",
        &[Arg::required(
            "number",
            Kind::Integer { min: 1 },
            "The number of the block, from 1.",
        )],
        |args, player_window, _, cx| {
            let Numbered { number } = args.read()?;
            if !player_window.focus_block_number(number, cx) {
                return Err(Error::not_found("block", number.to_string()));
            }
            done()
        },
    )
    .tells(&["block.active_changed"])
    .keywords(&["switch", "select", "go to", "number"]),
    Spec::window(
        "block.back",
        "Go Back One Block",
        "Send keys to the block that you clicked or went to before the one that they go to now. \
         Run it again to go to the one before that, and so on, until you do something else.",
        |player_window, _, cx| player_window.back_block(cx),
    )
    .tells(&["block.active_changed"])
    .keywords(&["history", "previous", "last", "return", "focus"]),
    Spec::window(
        "block.recent",
        "Go to Recent Block",
        "Send keys to the last block that you clicked or went to before the one that they go to \
         now. Run it again to switch back.",
        |player_window, _, cx| player_window.recent_block(cx),
    )
    .tells(&["block.active_changed"])
    .keywords(&["history", "last", "toggle", "alternate", "switch", "focus"]),
    Spec::window(
        "block.move.left",
        "Move Block Left",
        "Swap the block that keys go to with the one to its left. If it floats, move it to the \
         middle of the window, or from there to the left edge.",
        |player_window, _, cx| player_window.move_front_block(Toward::Left, cx),
    )
    .tells(&["window.layout_changed"])
    .keys(&["secondary-alt-shift-left"]),
    Spec::window(
        "block.move.right",
        "Move Block Right",
        "Swap the block that keys go to with the one to its right. If it floats, move it to the \
         middle of the window, or from there to the right edge.",
        |player_window, _, cx| player_window.move_front_block(Toward::Right, cx),
    )
    .tells(&["window.layout_changed"])
    .keys(&["secondary-alt-shift-right"]),
    Spec::window(
        "block.move.up",
        "Move Block Up",
        "Swap the block that keys go to with the one above it. If it floats, move it to the middle \
         of the window, or from there to the top edge.",
        |player_window, _, cx| player_window.move_front_block(Toward::Up, cx),
    )
    .tells(&["window.layout_changed"])
    .keys(&["secondary-alt-shift-up"]),
    Spec::window(
        "block.move.down",
        "Move Block Down",
        "Swap the block that keys go to with the one below it. If it floats, move it to the middle \
         of the window, or from there to the bottom edge.",
        |player_window, _, cx| player_window.move_front_block(Toward::Down, cx),
    )
    .tells(&["window.layout_changed"])
    .keys(&["secondary-alt-shift-down"]),
    Spec::custom(
        "block.zoom",
        "Maximize Block",
        "Fill the window with the block, or show every block again. If the block is the only one \
         in its window, it fills the screen instead.",
        Scope::Block,
        zoom,
    )
    .tells(&["window.full_screen.on", "window.layout_changed"])
    .keywords(&["expand", "enlarge", "full", "restore"])
    .keys(&["secondary-shift-enter"]),
    Spec::custom_with(
        "block.rename",
        "Rename Block…",
        "Label the block. Its header shows the label in place of the file's name, and you can name \
         the block by it. A blank label removes the label, and no label at all makes the window \
         ask for one.",
        Scope::Block,
        &[Arg::optional(
            "label",
            Kind::Text,
            "The label, which no other block in any window can have.",
        )],
        rename,
    )
    .tells(&["block.label_changed"])
    .keywords(&["name", "label", "title"]),
    Spec::custom_with(
        "block.move",
        "Move Block To",
        "Put the block in another place in its window's grid. The blocks between move over. A block \
         that floats then floats no longer.",
        Scope::Block,
        &[Arg::required(
            "position",
            Kind::Integer { min: 1 },
            "The place to put it, where 1 is the place of the first block.",
        )],
        put,
    )
    .tells(&[
        "window.layout_changed",
        "block.float.off",
        "block.active_changed",
    ])
    .keywords(&["reorder", "place"])
    .state(position),
    Spec::custom_with(
        "block.place",
        "Put Block Beside",
        "Put the block on one side of another block, in its window or another window. This splits \
         the cell of that block, as dragging the block near an edge of that block does. From then \
         on, the window keeps this arrangement: a file that opens in the window splits the cell of \
         the last block along its longer side. After a block leaves, the other blocks take its \
         room. Each block has a cell at least as big as every other block's cell, however often \
         the blocks move. A block that floats then floats no longer, and none goes beside one that \
         floats. If the block was the last in its window, that window closes.",
        Scope::Block,
        &[
            Arg::required(
                "beside",
                Kind::Text,
                "The block, by its id or label in any window, or by its place from 1 in the window \
                 in front.",
            ),
            Arg::required(
                "side",
                Kind::Choice(|| Side::NAMED.iter().map(|&(_, name)| name).collect()),
                "The side of that block.",
            ),
        ],
        place,
    )
    .tells(&[
        "window.layout_changed",
        "block.float.off",
        "block.moved",
        "block.active_changed",
        "window.closed",
        "window.active_changed",
    ])
    .keywords(&["arrange", "split", "side", "drag", "layout"]),
    Spec::custom_with(
        "block.swap",
        "Swap Block With",
        "Put the block in the place of another block, and that block in its place, in its window \
         or another window. If one of them floats, the other one floats in its place. Dragging the \
         block onto the middle of the other block does the same.",
        Scope::Block,
        &[Arg::required(
            "with",
            Kind::Text,
            "The other block, by its id or label in any window, or by its place from 1 in the \
             window in front.",
        )],
        swap,
    )
    .tells(&[
        "window.layout_changed",
        "block.float.on",
        "block.float.off",
        "block.moved",
        "block.active_changed",
    ])
    .keywords(&["exchange", "trade places", "drag", "reorder"]),
    Spec::custom(
        "block.float.toggle",
        "Float Block",
        "Float the block over the other blocks in its window, or put it back among them. It starts \
         in the bottom right corner, or in the next free corner. The other blocks take its room. \
         If no block is left under the floating ones, the lowest of them fills the window.",
        Scope::Block,
        |args, target, cx| turn_float(Switch::Toggle, args, target, cx),
    )
    .tells(&["block.float.on", "block.float.off", "window.layout_changed"])
    .keywords(FLOAT)
    .keys(&["secondary-alt-f"])
    .state(|target, cx| Ok(json!(frame(target, cx)?.is_some()))),
    Spec::custom(
        "block.float.on",
        "Start Floating Block",
        "Float the block over the other blocks in its window, unless it floats already. It starts \
         in the bottom right corner, or in the next free corner. The other blocks take its room. \
         If no block is left under the floating ones, the lowest of them fills the window.",
        Scope::Block,
        |args, target, cx| turn_float(Switch::On, args, target, cx),
    )
    .tells(&["block.float.on", "block.float.off", "window.layout_changed"])
    .keywords(FLOAT),
    Spec::custom(
        "block.float.off",
        "Stop Floating Block",
        "Put the block back among the other blocks in its window, unless it is there already. It \
         goes to the place it had if they did not move since.",
        Scope::Block,
        |args, target, cx| turn_float(Switch::Off, args, target, cx),
    )
    .tells(&["block.float.off", "window.layout_changed"])
    .keywords(FLOAT),
    Spec::custom_with(
        "block.float.set_size",
        "Set Floating Block Size",
        "Set how big the block floats, in percent of its window. A block that does not float starts \
         to. It is at least 160 points wide and 90 points high.",
        Scope::Block,
        &[
            Arg::required(
                "width",
                PERCENT,
                "How wide, in percent of the window's width.",
            ),
            Arg::optional(
                "height",
                PERCENT,
                "How high, in percent of the window's height. Without it, the block is as high as \
                 its picture is at that width.",
            ),
        ],
        float_size,
    )
    .tells(&["block.float.on", "block.float.off", "window.layout_changed"])
    .keywords(FLOAT)
    .state(|target, cx| {
        let frame = frame(target, cx)?;
        Ok(json!(frame.map(|frame| json!({"width": frame.width, "height": frame.height}))))
    }),
    Spec::custom_with(
        "block.float.set_position",
        "Set Floating Block Position",
        "Set where the block floats in its window. A block that does not float starts to. A block \
         in a corner stays in the corner as the window changes size.",
        Scope::Block,
        &[
            Arg::required(
                "x",
                PERCENT,
                "How far across: 0 is the left edge, 50 the middle and 100 the right edge.",
            ),
            Arg::required(
                "y",
                PERCENT,
                "How far down: 0 is the top edge, 50 the middle and 100 the bottom edge.",
            ),
        ],
        float_position,
    )
    .tells(&["block.float.on", "block.float.off", "window.layout_changed"])
    .keywords(FLOAT)
    .state(|target, cx| {
        let frame = frame(target, cx)?;
        Ok(json!(frame.map(|frame| json!({"x": frame.x, "y": frame.y}))))
    }),
    Spec::custom_with(
        "block.move_to_window",
        "Move Block to Window",
        "Move the block to the last place in another window, where it continues to play. If the \
         block was the last in its window, that window closes.",
        Scope::Block,
        &[Arg::required(
            "window",
            Kind::Text,
            "The id or label of the window, or its number from 1.",
        )],
        send_to_window,
    )
    .tells(&[
        "block.moved",
        "block.float.off",
        "window.layout_changed",
        "block.active_changed",
        "window.closed",
        "window.active_changed",
    ])
    .keywords(&["send", "other window"]),
    Spec::custom(
        "block.move_to_new_window",
        "Move Block to New Window",
        "Move the block to a window of its own beside this one, where it continues to play. If \
         the block was the last in its window, that window closes.",
        Scope::Block,
        move_to_new_window,
    )
    .tells(&[
        "window.created",
        "block.moved",
        "block.float.off",
        "window.layout_changed",
        "block.active_changed",
        "window.closed",
        "window.active_changed",
    ])
    .keywords(&["pop out", "detach", "separate", "own window"])
    .returns("{window}: the new window's id."),
    Spec::block_with(
        "block.copy_path",
        "Copy File Path",
        "Copy the path of the block's file, or the URL of its stream, and return it.",
        &[],
        |_, block, _, cx| Ok(json!(block.copy_path(cx))),
    )
    .keywords(&["clipboard", "url", "location", "address"])
    .returns("The copied path or URL.")
    .keys(&["secondary-alt-c"]),
    Spec::block_with(
        "block.copy_time",
        "Copy Current Time",
        "Copy the time of the block's file as its bar shows it, such as 1:23:45, and return it.",
        &[],
        |_, block, _, cx| Ok(json!(block.copy_time(cx))),
    )
    .keywords(&["clipboard", "position", "timestamp"])
    .returns("The copied time, such as 1:23:45."),
    Spec::block(
        "block.picture_in_picture.toggle",
        "Picture in Picture",
        "Play the block in a small window that floats above the windows of every app, or in its \
         block again.",
        |block, _, cx| {
            block.turn_picture_in_picture(|on| Switch::Toggle.turn(on), cx);
        },
    )
    .tells(&[
        "block.picture_in_picture.on",
        "block.picture_in_picture.off",
    ])
    .keywords(&["pip", "float", "mini player"])
    .keys(on_mac(&["ctrl-cmd-p"], &[]))
    .only_if(crate::pip::supported),
    Spec::block(
        "block.picture_in_picture.on",
        "Enter Picture in Picture",
        "Play the block in a small window that floats above the windows of every app, unless it \
         plays there already.",
        |block, _, cx| block.turn_picture_in_picture(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.picture_in_picture.on"])
    .keywords(&["pip", "float", "mini player"])
    .only_if(crate::pip::supported),
    Spec::block(
        "block.picture_in_picture.off",
        "Exit Picture in Picture",
        "Play the block in its block again, unless it plays there already.",
        |block, _, cx| {
            block.turn_picture_in_picture(|on| Switch::Off.turn(on), cx);
        },
    )
    .tells(&["block.picture_in_picture.off"])
    .keywords(&["pip", "float", "mini player", "close"])
    .only_if(crate::pip::supported),
    Spec::block(
        "block.ui.toggle",
        "Show/Hide All",
        "If any panel shows over the block's video, hide every panel. If not, show every panel.",
        |block, _, cx| switch_panel(Switch::Toggle, None, block, cx),
    )
    .tells(&TELLS_ALL)
    .keywords(&["hide", "interface", "ui", "panels", "clean"]),
    Spec::block(
        "block.ui.on",
        "Show All",
        "Show every panel over the block's video.",
        |block, _, cx| switch_panel(Switch::On, None, block, cx),
    )
    .tells(&TELLS_ALL_ON)
    .keywords(&["interface", "ui", "panels"]),
    Spec::block(
        "block.ui.off",
        "Hide All",
        "Hide every panel over the block's video.",
        |block, _, cx| switch_panel(Switch::Off, None, block, cx),
    )
    .tells(&TELLS_ALL_OFF)
    .keywords(&["interface", "ui", "panels", "clean"]),
    Spec::block_with(
        "block.set_ui",
        "Show Panels",
        "Show the named panels over the block's video, and hide the other panels.",
        &[PANELS_SHOWN],
        |args, block, _, cx| {
            let ShowPanels { visible } = args.read()?;
            block.set_over_video(OverVideo::showing(&visible), cx);
            done()
        },
    )
    .tells(&[
        "block.controls.off",
        "block.top_bar.off",
        "block.track_switcher.off",
    ])
    .keywords(&["hide", "interface", "ui", "panels", "clean", "show"])
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.over_video().visible()))
    }),
    Spec::block(
        "block.controls.toggle",
        "Show/Hide Controls",
        "Show the seek bar and buttons at the bottom of the block, or hide them.",
        |block, _, cx| switch_panel(Switch::Toggle, Some(Panel::Controls), block, cx),
    )
    .tells(&["block.controls.on", "block.controls.off"])
    .keywords(&["hide", "player controls", "seek bar", "bottom bar"])
    .state(|target, cx| shown_in_block(target, cx, |shown| shown.controls)),
    Spec::block(
        "block.controls.on",
        "Show Controls",
        "Show the seek bar and buttons at the bottom of the block, unless they show already.",
        |block, _, cx| switch_panel(Switch::On, Some(Panel::Controls), block, cx),
    )
    .tells(&["block.controls.on"])
    .keywords(&["player controls", "seek bar", "bottom bar"]),
    Spec::block(
        "block.controls.off",
        "Hide Controls",
        "Hide the seek bar and buttons at the bottom of the block, unless they are hidden already.",
        |block, _, cx| switch_panel(Switch::Off, Some(Panel::Controls), block, cx),
    )
    .tells(&["block.controls.off"])
    .keywords(&["player controls", "seek bar", "bottom bar"]),
    Spec::block(
        "block.top_bar.toggle",
        "Show/Hide Top Bar",
        "Show the file's name and buttons at the top of the block, or hide them.",
        |block, _, cx| switch_panel(Switch::Toggle, Some(Panel::TopBar), block, cx),
    )
    .tells(&["block.top_bar.on", "block.top_bar.off"])
    .keywords(&["hide", "header", "title", "buttons"])
    .state(|target, cx| shown_in_block(target, cx, |shown| shown.top_bar)),
    Spec::block(
        "block.top_bar.on",
        "Show Top Bar",
        "Show the file's name and buttons at the top of the block, unless they show already.",
        |block, _, cx| switch_panel(Switch::On, Some(Panel::TopBar), block, cx),
    )
    .tells(&["block.top_bar.on"])
    .keywords(&["header", "title", "buttons"]),
    Spec::block(
        "block.top_bar.off",
        "Hide Top Bar",
        "Hide the file's name and buttons at the top of the block, unless they are hidden already.",
        |block, _, cx| switch_panel(Switch::Off, Some(Panel::TopBar), block, cx),
    )
    .tells(&["block.top_bar.off"])
    .keywords(&["header", "title", "buttons"]),
    Spec::block(
        "block.track_switcher.toggle",
        "Show/Hide Switcher",
        "Show the reel over the block, or pick without it. The reel rolls to the track, speed, \
         aspect ratio, crop or tone mapping that a shortcut picks.",
        |block, _, cx| switch_panel(Switch::Toggle, Some(Panel::TrackSwitcher), block, cx),
    )
    .tells(&["block.track_switcher.on", "block.track_switcher.off"])
    .keywords(&["hide", "reel", "track switcher", "tracks", "speed", "crop"])
    .state(|target, cx| shown_in_block(target, cx, |shown| shown.track_switcher)),
    Spec::block(
        "block.track_switcher.on",
        "Show Switcher",
        "Show the reel over the block, unless it shows already. The reel rolls to the track, \
         speed, aspect ratio, crop or tone mapping that a shortcut picks.",
        |block, _, cx| switch_panel(Switch::On, Some(Panel::TrackSwitcher), block, cx),
    )
    .tells(&["block.track_switcher.on"])
    .keywords(&["reel", "track switcher", "tracks", "speed", "crop"]),
    Spec::block(
        "block.track_switcher.off",
        "Hide Switcher",
        "Pick without the reel over the block, unless it is hidden already.",
        |block, _, cx| switch_panel(Switch::Off, Some(Panel::TrackSwitcher), block, cx),
    )
    .tells(&["block.track_switcher.off"])
    .keywords(&["reel", "track switcher", "tracks", "speed", "crop"]),
    Spec::block(
        "block.notes.toggle",
        "Show/Hide Notes",
        "Show notes on what a shortcut changed, such as the volume, over the block, or hide them. \
         Notes on what is wrong still show.",
        |block, _, cx| switch_panel(Switch::Toggle, Some(Panel::Notes), block, cx),
    )
    .tells(&["block.notes.on", "block.notes.off"])
    .keywords(&["hide", "osd", "on-screen display", "volume", "messages"])
    .state(|target, cx| shown_in_block(target, cx, |shown| shown.notes)),
    Spec::block(
        "block.notes.on",
        "Show Notes",
        "Show notes on what a shortcut changed, such as the volume, over the block, unless they \
         show already.",
        |block, _, cx| switch_panel(Switch::On, Some(Panel::Notes), block, cx),
    )
    .tells(&["block.notes.on"])
    .keywords(&["osd", "on-screen display", "volume", "messages"]),
    Spec::block(
        "block.notes.off",
        "Hide Notes",
        "Hide notes on what a shortcut changed over the block, unless they are hidden already. \
         Notes on what is wrong still show.",
        |block, _, cx| switch_panel(Switch::Off, Some(Panel::Notes), block, cx),
    )
    .tells(&["block.notes.off"])
    .keywords(&["osd", "on-screen display", "volume", "messages"]),
    Spec::block(
        "block.console.toggle",
        "Show/Hide Console",
        "Show the console over the block's picture, or hide it. The console tells what the file is \
         and how it plays.",
        |block, _, cx| block.turn_console(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.console.on", "block.console.off"])
    .keywords(&["info", "stats", "codec", "debug"])
    .keys(&["~", "`"])
    .state(|target, cx| target::read_block(target, cx, |block, _| json!(block.shows_console()))),
    Spec::block(
        "block.console.on",
        "Show Console",
        "Show the console over the block's picture, unless it shows already. The console tells \
         what the file is and how it plays.",
        |block, _, cx| block.turn_console(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.console.on"])
    .keywords(&["info", "stats", "codec", "debug"]),
    Spec::block(
        "block.console.off",
        "Hide Console",
        "Hide the console, which tells what the block's file is and how it plays, unless it is \
         hidden already.",
        |block, _, cx| block.turn_console(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.console.off"])
    .keywords(&["info", "stats", "codec", "debug"]),
    Spec::custom(
        "block.console.window.toggle",
        "Show/Hide Console Window",
        "Show the block's console window beside the window that the block is in, or close it. It \
         tells what the file or stream is and how it plays. There you can play, pause and skip \
         it, and change its tracks, picture and delays.",
        Scope::Block,
        |_, target, cx| turn_console_window(Switch::Toggle, target, cx),
    )
    .tells(&["block.console.window.on", "block.console.window.off"])
    .keywords(CONSOLE_WINDOW)
    .keys(&["alt-~", "alt-`"])
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.shows_console_window()))
    }),
    Spec::custom(
        "block.console.window.on",
        "Show Console Window",
        "Show the block's console window beside the window that the block is in. It tells what the \
         file or stream is and how it plays. There you can play, pause and skip it, and change its \
         tracks, picture and delays. If it is open already, it comes to the front.",
        Scope::Block,
        |_, target, cx| turn_console_window(Switch::On, target, cx),
    )
    .tells(&["block.console.window.on"])
    .keywords(CONSOLE_WINDOW),
    Spec::custom(
        "block.console.window.off",
        "Close Console Window",
        "Close the block's console window, unless it is closed already.",
        Scope::Block,
        |_, target, cx| turn_console_window(Switch::Off, target, cx),
    )
    .tells(&["block.console.window.off"])
    .keywords(CONSOLE_WINDOW),
    video::BLOCK_FIT,
    video::BLOCK_FIT_TOGGLE,
];

/// What the commands that float a block are looked for by.
const FLOAT: &[&str] = &[
    "overlay",
    "over",
    "corner",
    "pip",
    "picture in picture",
    "on top",
];

/// Of a window, or of the room beside a block in it.
const PERCENT: Kind = Kind::Number {
    min: 0.,
    max: Some(100.),
};

/// The events for the blocks in a window.
pub const EVENTS: &[EventKind] = &[
    EventKind::block(
        "block.created",
        "A block came into a window, for a file to play in.",
        &[EventField::new(
            "label",
            "Its label, or none for a block without one.",
        )],
    )
    .causes(&[super::DROPPED]),
    EventKind::block(
        "block.moved",
        "A block moved to another window. Those who listen to the window that it left also hear \
         this event.",
        &[
            EventField::new("from_window_id", "The id of the window that it left."),
            EventField::new("from_window_title", "The title of that window."),
        ],
    ),
    EventKind::block(
        "block.closed",
        "A block closed, and the file in it closed too.",
        &[],
    )
    .causes(&["Plays quitting"]),
    EventKind::block(
        "block.label_changed",
        "A block got a label, or lost its label.",
        &[EventField::new(
            "label",
            "Its label, or none after the block loses its label.",
        )],
    ),
    EventKind::window(
        "block.active_changed",
        "Keys now go to another block in a window, or to no block.",
        &[
            EventField::new("block_id", "The id of the block that keys go to, or none."),
            EventField::new(
                "block_title",
                "Its title, as its header shows it, or none without a block.",
            ),
        ],
    )
    .causes(&["a click on a block, or the mouse moving onto a block"]),
    EventKind::block(
        "block.float.on",
        "A block began to float over the other blocks in its window.",
        &[],
    )
    .causes(&["a block that you drop onto the middle of a floating block"]),
    EventKind::block(
        "block.float.off",
        "A block floats no longer. It is among the other blocks in its window, or in another \
         window.",
        &[],
    )
    .causes(&[
        "a floating block that you drop beside another one with ⌥ held, or outside its window",
    ]),
    EventKind::block(
        "block.picture_in_picture.on",
        "A block began to play in a small window that floats above the windows of every app.",
        &[],
    )
    .only_if(crate::pip::supported),
    EventKind::block(
        "block.picture_in_picture.off",
        "A block plays in its block again, not in the small window.",
        &[],
    )
    .causes(&["the small window's own buttons"])
    .only_if(crate::pip::supported),
    EventKind::block(
        "block.console.on",
        "A block's console showed over its picture. The console tells what its file is and how it \
         plays.",
        &[],
    ),
    EventKind::block(
        "block.console.off",
        "A block's console hid. The console tells what its file is and how it plays.",
        &[],
    ),
    EventKind::block(
        "block.console.window.on",
        "A block's console window opened.",
        &[],
    ),
    EventKind::block(
        "block.console.window.off",
        "A block's console window closed, but the block did not close.",
        &[],
    )
    .causes(&["the window's own close button"]),
    EventKind::block(
        "block.ui.on",
        "A panel showed over a block's video, which showed no panel before.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::block("block.ui.off", "Every panel over a block's video hid.", &[])
        .causes(&[super::PANELS_SET]),
    EventKind::block(
        "block.controls.on",
        "The seek bar and buttons at the bottom of a block showed.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::block(
        "block.controls.off",
        "The seek bar and buttons at the bottom of a block hid.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::block(
        "block.top_bar.on",
        "The file's name and buttons at the top of a block showed.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::block(
        "block.top_bar.off",
        "The file's name and buttons at the top of a block hid.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::block(
        "block.track_switcher.on",
        "A block shows the reel, which rolls to what a shortcut picks.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::block(
        "block.track_switcher.off",
        "A block picks without the reel.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::block(
        "block.notes.on",
        "A block shows notes on what a shortcut changed.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::block(
        "block.notes.off",
        "A block shows no notes on what a shortcut changed. Notes on what is wrong still show.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
];

/// Close the block named, or the one keys go to.
/// What the console window is looked for by.
const CONSOLE_WINDOW: &[&str] = &[
    "info",
    "stats",
    "codec",
    "inspector",
    "tracks",
    "delay",
    "aspect ratio",
    "crop",
];

/// Open the console window of the block named, or the one keys go to, or
/// close it, as `switch` says.
fn turn_console_window(switch: Switch, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    crate::block::turn_console_window(&block, window.into(), |open| switch.turn(open), cx);
    done()
}

fn close(_: Args, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let id = Entity::entity_id(&block);
    window
        .update(cx, |player_window, _, cx| player_window.close(id, cx))
        .map_err(|_| closed())?;
    done()
}

/// Close every block in the window of the block named, or the one keys go
/// to, but that one.
fn close_others(_: Args, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let id = Entity::entity_id(&block);
    window
        .update(cx, |player_window, _, cx| {
            player_window.close_others(id, cx)
        })
        .map_err(|_| closed())?;
    done()
}

#[derive(Deserialize)]
struct Rename {
    #[serde(default)]
    label: Option<String>,
}

/// Label the block named, or the one keys go to, with the label `args`
/// give, trimmed; with none, ask for one.
fn rename(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let Rename { label } = args.read()?;
    let (window, block) = target::block(target, cx)?;
    let id = Entity::entity_id(&block);
    let Some(label) = label else {
        window
            .update(cx, |player_window, window, cx| {
                window.activate_window();
                player_window.ask_for_block_label(id, cx);
            })
            .map_err(|_| closed())?;
        return done();
    };
    let label = parse_label(&label).map_err(|why| Error::bad_args(args.command, why))?;
    if block_label_taken(label, id, cx) {
        let message = format!("another block is called {label}");
        return Err(Error::bad_args(args.command, message));
    }
    let label = (!label.is_empty()).then(|| label.to_owned());
    block.update(cx, |block, cx| block.set_label(label, cx));
    done()
}

/// Where the block named, or the one keys go to, is in its window's grid,
/// from 1; null if it floats.
fn position(target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let player_window = target::read(window, cx)?;
    let at = player_window
        .all_blocks()
        .iter()
        .position(|other| *other == block)
        .ok_or_else(closed)?;
    let floats = player_window.floats(Entity::entity_id(&block));
    Ok(json!((!floats).then_some(at + 1)))
}

/// Fill the window with the block named, or the one keys go to, or show
/// every block again.
fn zoom(_: Args, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let id = Entity::entity_id(&block);
    window
        .update(cx, |player_window, window, cx| {
            player_window.zoom(id, window, cx)
        })
        .map_err(|_| closed())?;
    done()
}

/// Put the block in front, from the keyboard, its window too.
fn focus(_: Args, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let id = Entity::entity_id(&block);
    window
        .update(cx, |player_window, window, cx| {
            player_window.bring_block(id, cx);
            window.activate_window();
        })
        .map_err(|_| closed())?;
    done()
}

#[derive(Deserialize)]
struct Place {
    position: usize,
}

#[derive(Deserialize)]
struct Numbered {
    number: usize,
}

/// Put the block at the place `args` give, from 1.
fn put(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let Place { position } = args.read()?;
    let (window, block) = target::block(target, cx)?;
    let id = Entity::entity_id(&block);
    let count = target::read(window, cx)?.places_for(id);
    if position > count {
        let message = format!("position is at most {count}, as many as the grid has blocks");
        return Err(Error::bad_args(args.command, message));
    }
    window
        .update(cx, |player_window, _, cx| {
            player_window.move_block_to(id, position - 1, cx)
        })
        .map_err(|_| closed())?;
    done()
}

/// The block `name` names: by id or label in whichever window, by place
/// in the window in front; and its window.
fn named_block(name: String, cx: &App) -> Result<(PlayerWindowHandle, Entity<Block>), Error> {
    let named = Target {
        window: None,
        block: Some(name),
    };
    target::block(&named, cx)
}

#[derive(Deserialize)]
struct Beside {
    beside: String,
    side: String,
}

/// Put the block on the side `args` give of the block they name, in its
/// window or another.
fn place(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let Beside { beside, side } = args.read()?;
    let side = Side::named(&side)
        .ok_or_else(|| Error::bad_args(args.command, format!("no side {side}")))?;
    let (from, block) = target::block(target, cx)?;
    let (to, other) = named_block(beside, cx)?;
    if block == other {
        return Err(Error::bad_args(
            args.command,
            "a block can't go beside itself",
        ));
    }
    let (id, beside) = (Entity::entity_id(&block), Entity::entity_id(&other));
    if target::read(to, cx)?.floats(beside) {
        let message = "a block can't go beside one that floats";
        return Err(Error::bad_args(args.command, message));
    }
    if from == to {
        return from
            .update(cx, |player_window, _, cx| {
                player_window.place_block(id, beside, side, cx)
            })
            .map_err(|_| closed())
            .and_then(|()| done());
    }
    let released = from
        .update(cx, |player_window, _, cx| {
            player_window.release_block(id, cx)
        })
        .map_err(|_| closed())?;
    if let Some(block) = released {
        to.update(cx, |player_window, _, cx| {
            player_window.take_block_beside(block, beside, side, cx)
        })
        .map_err(|_| closed())?;
    }
    done()
}

#[derive(Deserialize)]
struct With {
    with: String,
}

/// Swap the block with the one `args` name, in its window or another.
fn swap(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let With { with } = args.read()?;
    let (from, block) = target::block(target, cx)?;
    let (to, other) = named_block(with, cx)?;
    let (id, other_id) = (Entity::entity_id(&block), Entity::entity_id(&other));
    if from == to {
        return from
            .update(cx, |player_window, _, cx| {
                player_window.swap_blocks(id, other_id, cx)
            })
            .map_err(|_| closed())
            .and_then(|()| done());
    }
    // Keys go to it in the other window; to the other here, if they went
    // to it.
    let out = to
        .update(cx, |player_window, _, cx| {
            player_window.exchange_block(other_id, block, true, cx)
        })
        .map_err(|_| closed())?;
    if let Some(out) = out {
        from.update(cx, |player_window, _, cx| {
            player_window.exchange_block(id, out, false, cx)
        })
        .map_err(|_| closed())?;
    }
    done()
}

/// Where the block named, or the one keys go to, floats, if it does.
fn frame(target: &Target, cx: &mut App) -> Result<Option<Frame>, Error> {
    let (window, block) = target::block(target, cx)?;
    Ok(target::read(window, cx)?.float_frame(Entity::entity_id(&block)))
}

/// Float the block named, or the one keys go to, or put it back in the
/// grid, as `switch` says.
fn turn_float(switch: Switch, args: Args, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let id = Entity::entity_id(&block);
    let floats = target::read(window, cx)?.floats(id);
    match (floats, switch.turn(floats)) {
        (false, true) => float(args, target, |_| {}, cx),
        (true, false) => {
            window
                .update(cx, |player_window, _, cx| player_window.dock_block(id, cx))
                .map_err(|_| closed())?;
            done()
        }
        _ => done(),
    }
}

/// Float the block named, or the one keys go to, where `set` puts it.
fn float(args: Args, target: &Target, set: impl FnOnce(&mut Frame), cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let id = Entity::entity_id(&block);
    let floats = window
        .update(cx, |player_window, _, cx| {
            player_window.float_block(id, set, cx)
        })
        .map_err(|_| closed())?;
    if floats {
        done()
    } else {
        let message = "the only block in a window has no other to float over";
        Err(Error::bad_args(args.command, message))
    }
}

#[derive(Deserialize)]
struct FloatSize {
    width: f64,
    #[serde(default)]
    height: Option<f64>,
}

/// Float the block as big as `args` say.
fn float_size(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let FloatSize { width, height } = args.read()?;
    float(
        args,
        target,
        |frame| (frame.width, frame.height) = (width, height),
        cx,
    )
}

#[derive(Deserialize)]
struct FloatPosition {
    x: f64,
    y: f64,
}

/// Float the block where `args` say.
fn float_position(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let FloatPosition { x, y } = args.read()?;
    float(args, target, |frame| (frame.x, frame.y) = (x, y), cx)
}

#[derive(Deserialize)]
struct ToWindow {
    window: String,
}

/// Move the block to the window `args` name; it's there already if it's
/// its own.
fn send_to_window(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let ToWindow { window: name } = args.read()?;
    let (from, block) = target::block(target, cx)?;
    let named = Target {
        window: Some(name),
        block: None,
    };
    let to = target::window(&named, cx)?;
    if to == from {
        return done();
    }
    let id = Entity::entity_id(&block);
    let released = from
        .update(cx, |player_window, _, cx| {
            player_window.release_block(id, cx)
        })
        .map_err(|_| closed())?;
    if let Some(view) = released {
        to.update(cx, |player_window, _, cx| {
            player_window.take_block(view, cx)
        })
        .map_err(|_| closed())?;
    }
    done()
}

/// Move the block to a window of its own, handing back the window's id.
fn move_to_new_window(_: Args, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let id = Entity::entity_id(&block);
    let opened = window
        .update(cx, |player_window, window, cx| {
            player_window.move_to_new_window(id, window, cx)
        })
        .map_err(|_| closed())?
        .map_err(|err| Error::failed(format!("can't open a window: {err:#}")))?;
    match opened {
        Some(opened) => Ok(json!({"window": target::read(opened, cx)?.id().to_string()})),
        None => done(),
    }
}

/// Returns the action that focuses the block with this number in the window in
/// front. The first block is 1.
pub fn focus_number(number: usize) -> Run {
    Run::with("block.focus.number", json!({"number": number}))
}

/// Returns the action that moves the active block to this position in the grid
/// of its window. The first position is 1.
pub fn move_to(position: usize) -> Run {
    Run::with("block.move", json!({"position": position}))
}

/// Returns the action that moves the active block to another window.
///
/// `name` is the id, the label or the number of that window.
pub fn move_to_window(name: &str) -> Run {
    Run::with("block.move_to_window", json!({"window": name}))
}

/// Why a window couldn't be updated.
fn closed() -> Error {
    Error::failed("the window has closed")
}

/// The events of a command that shows or hides every panel over the video of a
/// block.
pub const TELLS_ALL: [&str; 10] = panels_told(&[], &[&BLOCK_PANELS], Switch::Toggle);

/// The events of a command that shows every panel over the video of a block.
pub const TELLS_ALL_ON: [&str; 5] = panels_told(&[], &[&BLOCK_PANELS], Switch::On);

/// The events of a command that hides every panel over the video of a block.
pub const TELLS_ALL_OFF: [&str; 5] = panels_told(&[], &[&BLOCK_PANELS], Switch::Off);

/// Show the panel `panel` picks over `block`'s video, or hide it, as
/// `switch` says; with none, every panel.
fn switch_panel(switch: Switch, panel: Option<Panel>, block: &mut Block, cx: &mut Context<Block>) {
    let shown = block.over_video().switched(panel, |on| switch.turn(on));
    block.set_over_video(shown, cx);
}

/// Whether the block `target` names, or the one keys go to, shows the panel
/// `panel` reads.
fn shown_in_block(target: &Target, cx: &mut App, panel: fn(OverVideo) -> bool) -> Outcome {
    target::read_block(target, cx, |block, _| json!(panel(block.over_video())))
}

#[cfg(test)]
#[path = "tests/block.rs"]
mod tests;
