//! `block`: the blocks in a window: closing them, going from one to another,
//! moving them about the grid, putting one beside another, and what shows
//! over or apart from one.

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
use crate::player_window::{PlayerWindowHandle, Side, Toward, block_label_taken};
use crate::settings::{OverVideo, Panel};

pub const COMMANDS: &[Spec] = &[
    Spec::query(
        "block.ls",
        "List Blocks",
        "List the blocks in the window, in the grid's order.",
        Scope::Window,
        "[{id, label, title, file, url, playing, opened, error, number, front}]: each \
         block's id and label (or null), its file's name, the file's path or the stream's \
         URL (without a user, password or query; the other null), whether it plays, \
         whether its file has opened, why it couldn't open or play on (or null: still \
         opening, if it hasn't opened), its place from 1, and whether keys go to it.",
        |_, target, cx| {
            let window = target::window(target, cx)?;
            Ok(Value::from(target::read(window, cx)?.blocks_listed(cx)))
        },
    )
    .keywords(&["list", "ls", "blocks", "files"]),
    Spec::query(
        "block.inspect",
        "Inspect Block",
        "Say all about the block: what it plays, where it is, and how it's set to play.",
        Scope::Block,
        "{as block.ls, window, window_title, position, duration, frame_rate, ended, \
         buffering, volume, muted, looping, tracks: {video, audio, subtitles: [{number, label, \
         language, title, codec, format, default, forced, hearing_impaired, file}]}, \
         picked: {video, audio, subtitles}, forced_subtitles, delays: {audio, subtitles}, \
         subtitle_speed: {from, to} or null, picture: {turns, mirrored, aspect_ratio, crop, fit, upscaling, tone_mapping}, chapter, chapters: [{number, name, start, end}], \
         casting: {id, kind, name} or null, output: {id, name} or null, visible, \
         skip: {label, to} or {label, countdown} or null, stays}: its window's id and \
         title, times in seconds (duration null for a live stream), frames \
         a second (null for sound alone), whether it waits for data to play from (just \
         opened or sought, or a stream run dry), volume from 0 to 100, tracks and chapters \
         numbered from 1, the tracks picked and the chapter by number or null, whether the \
         subtitles showing show their forced events alone, delays in seconds, the subtitles' \
         speed by the frame rates they were timed for and the video's, null as they're timed, \
         quarter turns clockwise, fit or fill as block.fit takes it, the upscaling as \
         block.video.set_upscaling takes it, the tone mapping as \
         block.video.set_tone_mapping takes its curve, the output it plays through of its own, \
         the panels over its video it shows, of controls, top_bar, track_switcher and \
         notes; Skip, as its button shows it and block.playback.skip does it: Skip Intro \
         or Skip Credits, to play on from `to`, or Next Episode, with the seconds left of \
         the countdown to it, or null while it doesn't count down; and whether going on \
         to the next file is called off (block.playback.stay).",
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
        "Put the block in front, keys going to it, and bring its window to the front.",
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
        "Close the block's file. The window stays, empty after the last, unless Plays \
         runs on with no window, as Settings say: then it closes with the last.",
        Scope::Block,
        close,
    )
    .tells(&[
        "block.closed",
        "window.layout_changed",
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
        "Close every file in the window. The window stays, empty, unless Plays runs on \
         with no window, as Settings say: then it closes too.",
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
        "Close every file in the window but the block's.",
        Scope::Block,
        close_others,
    )
    .tells(&["block.closed", "window.layout_changed"])
    .keywords(&["close all", "others", "keep", "remove"]),
    Spec::window(
        "block.focus.left",
        "Focus Block to the Left",
        "Send keys to the block left of the one they go to.",
        |player_window, _, cx| player_window.focus_block(Toward::Left, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-alt-left"]),
    Spec::window(
        "block.focus.right",
        "Focus Block to the Right",
        "Send keys to the block right of the one they go to.",
        |player_window, _, cx| player_window.focus_block(Toward::Right, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-alt-right"]),
    Spec::window(
        "block.focus.up",
        "Focus Block Above",
        "Send keys to the block above the one they go to.",
        |player_window, _, cx| player_window.focus_block(Toward::Up, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-alt-up"]),
    Spec::window(
        "block.focus.down",
        "Focus Block Below",
        "Send keys to the block below the one they go to.",
        |player_window, _, cx| player_window.focus_block(Toward::Down, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-alt-down"]),
    Spec::window(
        "block.focus.previous",
        "Focus Previous Block",
        "Send keys to the block before the one they go to, the last before the first.",
        |player_window, _, cx| player_window.focus_block(Toward::Previous, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-["]),
    Spec::window(
        "block.focus.next",
        "Focus Next Block",
        "Send keys to the block after the one they go to, the first after the last.",
        |player_window, _, cx| player_window.focus_block(Toward::Next, cx),
    )
    .tells(&["block.active_changed"])
    .keys(&["secondary-]"]),
    Spec::window(
        "block.back",
        "Go Back One Block",
        "Send keys to the block clicked or gone to before the one they go to; again, the \
         one before that, and so on, until something else is done.",
        |player_window, _, cx| player_window.back_block(cx),
    )
    .tells(&["block.active_changed"])
    .keywords(&["history", "previous", "last", "return", "focus"]),
    Spec::window(
        "block.recent",
        "Go to Recent Block",
        "Send keys to the block clicked or gone to last but the one they go to; again, \
         back to that one.",
        |player_window, _, cx| player_window.recent_block(cx),
    )
    .tells(&["block.active_changed"])
    .keywords(&["history", "last", "toggle", "alternate", "switch", "focus"]),
    Spec::window(
        "block.move.left",
        "Move Block Left",
        "Swap the block keys go to with the one to its left.",
        |player_window, _, cx| player_window.move_front_block(Toward::Left, cx),
    )
    .tells(&["window.layout_changed"])
    .keys(&["secondary-alt-shift-left"]),
    Spec::window(
        "block.move.right",
        "Move Block Right",
        "Swap the block keys go to with the one to its right.",
        |player_window, _, cx| player_window.move_front_block(Toward::Right, cx),
    )
    .tells(&["window.layout_changed"])
    .keys(&["secondary-alt-shift-right"]),
    Spec::window(
        "block.move.up",
        "Move Block Up",
        "Swap the block keys go to with the one above it.",
        |player_window, _, cx| player_window.move_front_block(Toward::Up, cx),
    )
    .tells(&["window.layout_changed"])
    .keys(&["secondary-alt-shift-up"]),
    Spec::window(
        "block.move.down",
        "Move Block Down",
        "Swap the block keys go to with the one below it.",
        |player_window, _, cx| player_window.move_front_block(Toward::Down, cx),
    )
    .tells(&["window.layout_changed"])
    .keys(&["secondary-alt-shift-down"]),
    Spec::custom(
        "block.zoom",
        "Maximize Block",
        "Fill the window with the block, or show every block again; a window's only \
         block fills the screen instead.",
        Scope::Block,
        zoom,
    )
    .tells(&["window.full_screen.on", "window.layout_changed"])
    .keywords(&["expand", "enlarge", "full", "restore"])
    .keys(&["secondary-shift-enter"]),
    Spec::custom_with(
        "block.rename",
        "Rename Block…",
        "Label the block: its header shows the label in place of the file's name, and it \
         can be named by it. A blank one takes the label away; with none given, the \
         window asks for one.",
        Scope::Block,
        &[Arg::optional(
            "label",
            Kind::Text,
            "What to call it; no two blocks are called the same, in whichever windows.",
        )],
        rename,
    )
    .tells(&["block.label_changed"])
    .keywords(&["name", "label", "title"]),
    Spec::custom_with(
        "block.move",
        "Move Block To",
        "Put the block in another place in its window's grid, the blocks between moving \
         over.",
        Scope::Block,
        &[Arg::required(
            "position",
            Kind::Integer { min: 1 },
            "Where, from 1, the first block's place.",
        )],
        put,
    )
    .tells(&["window.layout_changed"])
    .keywords(&["reorder", "place"])
    .state(position),
    Spec::custom_with(
        "block.place",
        "Put Block Beside",
        "Put the block on a side of another, in its window or another, splitting that \
         one's cell, as dragging it near that one's edge does. The blocks are arranged so \
         from then on: a file opened in the window splits the last block's cell along its \
         longer side, and the rest take a block's room once it's gone. Each block has a \
         cell as big as every other's, at least, however often they're moved.",
        Scope::Block,
        &[
            Arg::required(
                "beside",
                Kind::Text,
                "The block: its id or label, in whichever window, or its place, from 1, in \
                 the window in front.",
            ),
            Arg::required(
                "side",
                Kind::Choice(|| Side::NAMED.iter().map(|&(_, name)| name).collect()),
                "Which side of it.",
            ),
        ],
        place,
    )
    .tells(&[
        "window.layout_changed",
        "block.moved",
        "block.active_changed",
    ])
    .keywords(&["arrange", "split", "side", "drag", "layout"]),
    Spec::custom_with(
        "block.swap",
        "Swap Block With",
        "Put the block in another's place, and that one in its, in its window or another, \
         as dragging it onto the middle of that one does.",
        Scope::Block,
        &[Arg::required(
            "with",
            Kind::Text,
            "The other block: its id or label, in whichever window, or its place, from 1, \
             in the window in front.",
        )],
        swap,
    )
    .tells(&[
        "window.layout_changed",
        "block.moved",
        "block.active_changed",
    ])
    .keywords(&["exchange", "trade places", "drag", "reorder"]),
    Spec::custom_with(
        "block.move_to_window",
        "Move Block to Window",
        "Move the block to another window, last there, where it plays on.",
        Scope::Block,
        &[Arg::required(
            "window",
            Kind::Text,
            "The window's id, its label, or its number, from 1.",
        )],
        send_to_window,
    )
    .tells(&[
        "block.moved",
        "window.layout_changed",
        "block.active_changed",
    ])
    .keywords(&["send", "other window"]),
    Spec::custom(
        "block.move_to_new_window",
        "Move Block to New Window",
        "Move the block to a window of its own beside this one, where it plays on.",
        Scope::Block,
        move_to_new_window,
    )
    .tells(&[
        "window.created",
        "block.moved",
        "window.layout_changed",
        "block.active_changed",
    ])
    .keywords(&["pop out", "detach", "separate", "own window"])
    .returns("{window}: the new window's id."),
    Spec::block_with(
        "block.copy_path",
        "Copy File Path",
        "Copy the path of the block's file, or the URL of its stream; hands back what was \
         copied.",
        &[],
        |_, player, _, cx| Ok(json!(player.copy_path(cx))),
    )
    .keywords(&["clipboard", "url", "location", "address"])
    .returns("The path or URL copied.")
    .keys(&["secondary-alt-c"]),
    Spec::block_with(
        "block.copy_time",
        "Copy Current Time",
        "Copy where the block's file is, as its bar shows it, such as 1:23:45; hands back \
         what was copied.",
        &[],
        |_, player, _, cx| Ok(json!(player.copy_time(cx))),
    )
    .keywords(&["clipboard", "position", "timestamp"])
    .returns("The time copied, such as 1:23:45."),
    Spec::block(
        "block.picture_in_picture.toggle",
        "Picture in Picture",
        "Play the block in a small window floating above every app's, or in its block again.",
        |player, _, cx| {
            player.turn_picture_in_picture(|on| Switch::Toggle.turn(on), cx);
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
        "Play the block in a small window floating above every app's, unless it does already.",
        |player, _, cx| player.turn_picture_in_picture(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.picture_in_picture.on"])
    .keywords(&["pip", "float", "mini player"])
    .only_if(crate::pip::supported),
    Spec::block(
        "block.picture_in_picture.off",
        "Exit Picture in Picture",
        "Play the block in its block again, unless it does already.",
        |player, _, cx| {
            player.turn_picture_in_picture(|on| Switch::Off.turn(on), cx);
        },
    )
    .tells(&["block.picture_in_picture.off"])
    .keywords(&["pip", "float", "mini player", "close"])
    .only_if(crate::pip::supported),
    Spec::block(
        "block.ui.toggle",
        "Show/Hide All",
        "Hide every panel over the block's video while any shows, else show them all.",
        |player, _, cx| switch_panel(Switch::Toggle, None, player, cx),
    )
    .tells(&TELLS_ALL)
    .keywords(&["hide", "interface", "ui", "panels", "clean"]),
    Spec::block(
        "block.ui.on",
        "Show All",
        "Show every panel over the block's video.",
        |player, _, cx| switch_panel(Switch::On, None, player, cx),
    )
    .tells(&TELLS_ALL_ON)
    .keywords(&["interface", "ui", "panels"]),
    Spec::block(
        "block.ui.off",
        "Hide All",
        "Hide every panel over the block's video.",
        |player, _, cx| switch_panel(Switch::Off, None, player, cx),
    )
    .tells(&TELLS_ALL_OFF)
    .keywords(&["interface", "ui", "panels", "clean"]),
    Spec::block_with(
        "block.set_ui",
        "Show Panels",
        "Show the panels named over the block's video, and hide the rest.",
        &[PANELS_SHOWN],
        |args, player, _, cx| {
            let ShowPanels { visible } = args.read()?;
            player.set_over_video(OverVideo::showing(&visible), cx);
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
        target::read_block(target, cx, |player, _| json!(player.over_video().visible()))
    }),
    Spec::block(
        "block.controls.toggle",
        "Show/Hide Controls",
        "Show the seek bar and buttons at the bottom of the block, or hide them.",
        |player, _, cx| switch_panel(Switch::Toggle, Some(Panel::Controls), player, cx),
    )
    .tells(&["block.controls.on", "block.controls.off"])
    .keywords(&["hide", "player controls", "seek bar", "bottom bar"])
    .state(|target, cx| shown_in_block(target, cx, |shown| shown.controls)),
    Spec::block(
        "block.controls.on",
        "Show Controls",
        "Show the seek bar and buttons at the bottom of the block, unless they show already.",
        |player, _, cx| switch_panel(Switch::On, Some(Panel::Controls), player, cx),
    )
    .tells(&["block.controls.on"])
    .keywords(&["player controls", "seek bar", "bottom bar"]),
    Spec::block(
        "block.controls.off",
        "Hide Controls",
        "Hide the seek bar and buttons at the bottom of the block, unless they're hidden \
         already.",
        |player, _, cx| switch_panel(Switch::Off, Some(Panel::Controls), player, cx),
    )
    .tells(&["block.controls.off"])
    .keywords(&["player controls", "seek bar", "bottom bar"]),
    Spec::block(
        "block.top_bar.toggle",
        "Show/Hide Top Bar",
        "Show the file's name and buttons at the top of the block, or hide them.",
        |player, _, cx| switch_panel(Switch::Toggle, Some(Panel::TopBar), player, cx),
    )
    .tells(&["block.top_bar.on", "block.top_bar.off"])
    .keywords(&["hide", "header", "title", "buttons"])
    .state(|target, cx| shown_in_block(target, cx, |shown| shown.top_bar)),
    Spec::block(
        "block.top_bar.on",
        "Show Top Bar",
        "Show the file's name and buttons at the top of the block, unless they show already.",
        |player, _, cx| switch_panel(Switch::On, Some(Panel::TopBar), player, cx),
    )
    .tells(&["block.top_bar.on"])
    .keywords(&["header", "title", "buttons"]),
    Spec::block(
        "block.top_bar.off",
        "Hide Top Bar",
        "Hide the file's name and buttons at the top of the block, unless they're hidden \
         already.",
        |player, _, cx| switch_panel(Switch::Off, Some(Panel::TopBar), player, cx),
    )
    .tells(&["block.top_bar.off"])
    .keywords(&["header", "title", "buttons"]),
    Spec::block(
        "block.track_switcher.toggle",
        "Show/Hide Switcher",
        "Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone \
         mapping picked, over the block, or pick without it.",
        |player, _, cx| switch_panel(Switch::Toggle, Some(Panel::TrackSwitcher), player, cx),
    )
    .tells(&["block.track_switcher.on", "block.track_switcher.off"])
    .keywords(&["hide", "reel", "track switcher", "tracks", "speed", "crop"])
    .state(|target, cx| shown_in_block(target, cx, |shown| shown.track_switcher)),
    Spec::block(
        "block.track_switcher.on",
        "Show Switcher",
        "Show the reel a shortcut rolls to the track, speed, aspect ratio, crop or tone \
         mapping picked, over the block, unless it shows already.",
        |player, _, cx| switch_panel(Switch::On, Some(Panel::TrackSwitcher), player, cx),
    )
    .tells(&["block.track_switcher.on"])
    .keywords(&["reel", "track switcher", "tracks", "speed", "crop"]),
    Spec::block(
        "block.track_switcher.off",
        "Hide Switcher",
        "Pick without the reel over the block, unless it's hidden already.",
        |player, _, cx| switch_panel(Switch::Off, Some(Panel::TrackSwitcher), player, cx),
    )
    .tells(&["block.track_switcher.off"])
    .keywords(&["reel", "track switcher", "tracks", "speed", "crop"]),
    Spec::block(
        "block.notes.toggle",
        "Show/Hide Notes",
        "Show notes on what a shortcut changed, like the volume, over the block, or \
         not. Notes on what's wrong still show.",
        |player, _, cx| switch_panel(Switch::Toggle, Some(Panel::Notes), player, cx),
    )
    .tells(&["block.notes.on", "block.notes.off"])
    .keywords(&["hide", "osd", "on-screen display", "volume", "messages"])
    .state(|target, cx| shown_in_block(target, cx, |shown| shown.notes)),
    Spec::block(
        "block.notes.on",
        "Show Notes",
        "Show notes on what a shortcut changed, like the volume, over the block, unless \
         they show already.",
        |player, _, cx| switch_panel(Switch::On, Some(Panel::Notes), player, cx),
    )
    .tells(&["block.notes.on"])
    .keywords(&["osd", "on-screen display", "volume", "messages"]),
    Spec::block(
        "block.notes.off",
        "Hide Notes",
        "Hide notes on what a shortcut changed over the block, unless they're hidden \
         already. Notes on what's wrong still show.",
        |player, _, cx| switch_panel(Switch::Off, Some(Panel::Notes), player, cx),
    )
    .tells(&["block.notes.off"])
    .keywords(&["osd", "on-screen display", "volume", "messages"]),
    Spec::block(
        "block.console.toggle",
        "Show/Hide Console",
        "Show what the block's file is and how it plays, over its picture, or hide it.",
        |player, _, cx| player.turn_console(|on| Switch::Toggle.turn(on), cx),
    )
    .tells(&["block.console.on", "block.console.off"])
    .keywords(&["info", "stats", "codec", "debug"])
    .keys(&["~", "`"])
    .state(|target, cx| target::read_block(target, cx, |player, _| json!(player.shows_console()))),
    Spec::block(
        "block.console.on",
        "Show Console",
        "Show what the block's file is and how it plays, over its picture, unless it \
         shows already.",
        |player, _, cx| player.turn_console(|on| Switch::On.turn(on), cx),
    )
    .tells(&["block.console.on"])
    .keywords(&["info", "stats", "codec", "debug"]),
    Spec::block(
        "block.console.off",
        "Hide Console",
        "Hide what the block's file is and how it plays, unless it's hidden already.",
        |player, _, cx| player.turn_console(|on| Switch::Off.turn(on), cx),
    )
    .tells(&["block.console.off"])
    .keywords(&["info", "stats", "codec", "debug"]),
    Spec::custom(
        "block.console.window.toggle",
        "Show/Hide Console Window",
        "Show what the block's file is and how it plays in a window of its own, beside the \
         one it's in, where its tracks, picture and delays change too; or close it.",
        Scope::Block,
        |_, target, cx| turn_console_window(Switch::Toggle, target, cx),
    )
    .tells(&["block.console.window.on", "block.console.window.off"])
    .keywords(CONSOLE_WINDOW)
    .keys(&["alt-~", "alt-`"])
    .state(|target, cx| {
        target::read_block(target, cx, |player, _| json!(player.shows_console_window()))
    }),
    Spec::custom(
        "block.console.window.on",
        "Show Console Window",
        "Show what the block's file is and how it plays in a window of its own, beside the \
         one it's in, where its tracks, picture and delays change too; one open comes to the \
         front.",
        Scope::Block,
        |_, target, cx| turn_console_window(Switch::On, target, cx),
    )
    .tells(&["block.console.window.on"])
    .keywords(CONSOLE_WINDOW),
    Spec::custom(
        "block.console.window.off",
        "Close Console Window",
        "Close the block's console window, unless it's closed already.",
        Scope::Block,
        |_, target, cx| turn_console_window(Switch::Off, target, cx),
    )
    .tells(&["block.console.window.off"])
    .keywords(CONSOLE_WINDOW),
    video::BLOCK_FIT,
    video::BLOCK_FIT_TOGGLE,
];

/// The blocks' events.
pub const EVENTS: &[EventKind] = &[
    EventKind::block(
        "block.created",
        "A block came into a window, for a file to play in.",
        &[EventField::new("label", "Its label; none without one.")],
    )
    .causes(&[super::DROPPED]),
    EventKind::block(
        "block.moved",
        "A block moved to another window: those listening to the window it left hear it too.",
        &[
            EventField::new("from_window_id", "The id of the window it left."),
            EventField::new("from_window_title", "That window's title."),
        ],
    ),
    EventKind::block("block.closed", "A block closed, and the file in it.", &[])
        .causes(&["Plays quitting"]),
    EventKind::block(
        "block.label_changed",
        "A block was labeled, or its label taken away.",
        &[EventField::new(
            "label",
            "Its label; none once it's taken away.",
        )],
    ),
    EventKind::window(
        "block.active_changed",
        "Keys go to another block in a window, or to none.",
        &[
            EventField::new("block_id", "The block's id; none if keys go to none."),
            EventField::new(
                "block_title",
                "Its title, as its header shows it; none without a block.",
            ),
        ],
    )
    .causes(&["a click on a block or the mouse going to one"]),
    EventKind::block(
        "block.picture_in_picture.on",
        "A block began playing in a small window floating above every app's.",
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
        "What a block's file is and how it plays showed over its picture.",
        &[],
    ),
    EventKind::block(
        "block.console.off",
        "What a block's file is and how it plays hid.",
        &[],
    ),
    EventKind::block(
        "block.console.window.on",
        "A block's console window opened.",
        &[],
    ),
    EventKind::block(
        "block.console.window.off",
        "A block's console window closed, while the block stays.",
        &[],
    )
    .causes(&["the window's own close button"]),
    EventKind::block(
        "block.ui.on",
        "A panel showed over a block's video, where none did.",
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
        "A block shows the reel as a shortcut rolls to what it picks.",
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
        "A block shows no notes on what a shortcut changed; notes on what's wrong still show.",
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
    let label = label.trim();
    if block_label_taken(label, id, cx) {
        let message = format!("another block is called {label}");
        return Err(Error::bad_args(args.command, message));
    }
    let label = (!label.is_empty()).then(|| label.to_owned());
    block.update(cx, |player, cx| player.set_label(label, cx));
    done()
}

/// Where the block named, or the one keys go to, is in its window's grid,
/// from 1.
fn position(target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    let at = target::read(window, cx)?
        .players()
        .iter()
        .position(|other| *other == block)
        .ok_or_else(closed)?;
    Ok(json!(at + 1))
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

/// Put the block at the place `args` give, from 1.
fn put(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let Place { position } = args.read()?;
    let (window, block) = target::block(target, cx)?;
    let count = target::read(window, cx)?.block_count();
    if position > count {
        let message = format!("position is at most {count}, as many as the window has blocks");
        return Err(Error::bad_args(args.command, message));
    }
    let id = Entity::entity_id(&block);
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

/// Put the block in front at place `position` in its window's grid, from 1.
pub fn move_to(position: usize) -> Run {
    Run::with("block.move", json!({"position": position}))
}

/// Move the block in front to the window `name` names.
pub fn move_to_window(name: &str) -> Run {
    Run::with("block.move_to_window", json!({"window": name}))
}

/// Why a window couldn't be updated.
fn closed() -> Error {
    Error::failed("the window has closed")
}

/// What every panel over a block's video showing or hiding tells.
pub const TELLS_ALL: [&str; 10] = panels_told(&[], &[&BLOCK_PANELS], Switch::Toggle);

/// What every panel over a block's video showing tells.
pub const TELLS_ALL_ON: [&str; 5] = panels_told(&[], &[&BLOCK_PANELS], Switch::On);

/// What every panel over a block's video hiding tells.
pub const TELLS_ALL_OFF: [&str; 5] = panels_told(&[], &[&BLOCK_PANELS], Switch::Off);

/// Show the panel `panel` picks over `player`'s video, or hide it, as
/// `switch` says; with none, every panel.
fn switch_panel(switch: Switch, panel: Option<Panel>, player: &mut Block, cx: &mut Context<Block>) {
    let shown = player.over_video().switched(panel, |on| switch.turn(on));
    player.set_over_video(shown, cx);
}

/// Whether the block `target` names, or the one keys go to, shows the panel
/// `panel` reads.
fn shown_in_block(target: &Target, cx: &mut App, panel: fn(OverVideo) -> bool) -> Outcome {
    target::read_block(target, cx, |player, _| json!(panel(player.over_video())))
}
