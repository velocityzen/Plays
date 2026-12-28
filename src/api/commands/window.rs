//! Commands and events for player windows (`window.`).
//!
//! They open, name, focus, number and close windows. They also control full
//! screen, the screen that a window is on, its panels, and whether it floats
//! on top.

use gpui::{AnyWindowHandle, App, Context, Window};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Switch, done, panels_told};
use crate::api::args::{Arg, Kind};
use crate::api::events::{BLOCK_PANELS, EventField, EventKind, WINDOW_PANELS};
use crate::api::registry::{Args, Outcome, Reach, Scope, Spec, on_mac};
use crate::api::target::{self, Target};
use crate::api::{Error, Invocation, Run, Source};
use crate::app::{back_window, move_window, player_windows, recent_window, step_window};
use crate::palette::{self, Listing};
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::recents;
use crate::settings::{FloatOnTop, OverVideo, Panel, Save, Settings};
use ui::theme::layout::WINDOW_SIZE;

/// The commands for player windows.
pub const COMMANDS: &[Spec] = &[
    Spec::query(
        "window.ls",
        "List Windows",
        "List the player windows, in the order that ⌥⌘1 to ⌥⌘9 number them.",
        Scope::App,
        "[{id, label, title, number, front, blocks}]: for each window, its id, its label (or \
         null), and its title as its title bar shows it. Then its number from 1, whether it is in \
         front, and how many blocks it has.",
        |_, _, cx| Ok(Value::from(summaries(cx)?)),
    )
    .keywords(&["list", "ls", "windows"]),
    Spec::query(
        "window.inspect",
        "Inspect Window",
        "Tell all about the window: where it is, how it shows, and its blocks.",
        Scope::Window,
        "{id, label, title, number, front, blocks: [as block.ls], arranged, floating: [{block, x, \
         y, width, height}], bounds: {x, y, width, height}, screen, full_screen, video_only, \
         on_top, visible}: the fields of window.ls, and its blocks as block.ls lists them. \
         `arranged` tells how you put the blocks beside each other. Each part is a block's id, \
         {row: [...]} of blocks side by side, {column: [...]} of blocks one over another, or null \
         for room left. It is none while the blocks are in rows, as Columns in Settings lays them \
         out. `floating` lists the blocks that float over the others, the lowest first: each by \
         its id, and where it floats, as block.ls tells it. Then where the window is in points, \
         and the id of the screen that it is on. Then whether it is full screen, shows video only \
         and floats on top. Last, the panels over the video that it shows in blocks opened in it, \
         from controls, top_bar, track_switcher and notes.",
        inspect,
    )
    .keywords(&["info", "details", "describe"]),
    Spec::app_with(
        "window.new",
        "New Window",
        "Open an empty player window in front. Its number comes after the numbers of the other \
         windows.",
        &[],
        new_window,
    )
    .tells(&["window.created", "window.active_changed"])
    .keywords(&["open", "empty", "another", "create"])
    .keys(&["secondary-n"])
    .returns("{window}: the new window's id."),
    Spec::window(
        "window.open_files",
        "Open…",
        "Choose files or folders to play in the window. If there is no window, they play in a new \
         one. If Settings say to open in a new window, they play in a new one unless the window is \
         empty.",
        |player_window, window, cx| {
            window.activate_window();
            player_window.prompt_open(cx);
        },
    )
    .opens_window()
    .keywords(&["file", "folder", "add", "play"])
    .keys(&["secondary-o"])
    // An empty window has no files for keys to need.
    .reach(Reach::Anywhere),
    Spec::window(
        "window.open_url",
        "Open URL…",
        "Type or paste what to play in the window: the URLs of streams, and the paths of files and \
         folders. Line breaks, commas and spaces separate them. If there is no window, they play \
         in a new one.",
        |player_window, window, cx| {
            window.activate_window();
            player_window.show_open_url(cx);
        },
    )
    .opens_window()
    .keywords(&["stream", "link", "network", "http", "rtsp", "path", "paste"])
    .keys(&["secondary-shift-o"])
    .reach(Reach::Anywhere),
    Spec::custom(
        palette::COMMAND,
        "Command Palette…",
        "List every command that can run in the window, to find one by name and run it. You pick \
         or type what it takes.",
        Scope::Window,
        show_palette,
    )
    .keywords(&["commands", "actions", "run", "search", "find"])
    .keys(&["secondary-shift-p"])
    // An empty window has commands to run too.
    .reach(Reach::Anywhere),
    Spec::custom(
        palette::GO_TO,
        "Go to…",
        "List the windows, their blocks, the files in the front block's folder and the files \
         played lately. Find one by name to go there: bring it to the front, play the file in the \
         block, or open it.",
        Scope::Window,
        show_go_to,
    )
    .keywords(&[
        "switch",
        "find",
        "files",
        "recent",
        "windows",
        "blocks",
        "quick open",
    ])
    .keys(&["secondary-p"])
    // An empty window has places to go to too.
    .reach(Reach::Anywhere),
    Spec::custom(
        "window.close",
        "Close Window",
        "Close the window and the files in it. If you name no window, close the window in front, \
         which can also be Settings, About, or a block's console or equalizer window.",
        Scope::AnyWindow,
        close,
    )
    .tells(&[
        "block.closed",
        "window.closed",
        "window.active_changed",
        "block.console.window.off",
        "block.audio.equalizer.window.off",
    ])
    // ⌘W closes the file in front, and this where there's none.
    .keys(&["secondary-alt-w", "secondary-w"]),
    Spec::custom(
        "window.close_others",
        "Close Other Windows",
        "Close every player window except this one, and the files in them.",
        Scope::Window,
        close_others,
    )
    .tells(&["block.closed", "window.closed"])
    .keywords(&["close all", "others", "keep"]),
    Spec::window_with(
        "window.rename",
        "Rename Window…",
        "Label the window. Its title shows the label, and you can name the window by it. A blank \
         label removes the label, and no label at all makes the window ask for one.",
        &[Arg::optional(
            "label",
            Kind::Text,
            "The label, which no other window can have.",
        )],
        |args, player_window, window, cx| {
            let Rename { label } = args.read()?;
            match label {
                Some(label) => player_window
                    .set_label(&label, window, cx)
                    .map_err(|why| Error::bad_args(args.command, why))?,
                None => {
                    window.activate_window();
                    player_window.ask_for_label(cx);
                }
            }
            done()
        },
    )
    .tells(&["window.label_changed"])
    .keywords(&["name", "label", "title"]),
    Spec::window(
        "window.focus",
        "Go to Window",
        "Bring the window to the front. ⌥⌘1 to ⌥⌘9 go to the first nine windows by their numbers.",
        |_, window, _| window.activate_window(),
    )
    .tells(&["window.active_changed"])
    .keywords(&["switch", "show", "raise"])
    // The window in front is in front already; ⌥⌘1 to ⌥⌘9 name theirs.
    .needs_target(),
    Spec::app(
        "window.next",
        "Next Window",
        "Bring the window after the one in front to the front. From the last window, the first one \
         comes to the front.",
        |cx| step_window(1, cx),
    )
    .tells(&["window.active_changed"])
    .keywords(&["switch", "cycle"])
    .keys(&["ctrl-tab"]),
    Spec::app(
        "window.previous",
        "Previous Window",
        "Bring the window before the one in front to the front. From the first window, the last \
         one comes to the front.",
        |cx| step_window(-1, cx),
    )
    .tells(&["window.active_changed"])
    .keywords(&["switch", "cycle"])
    .keys(&["ctrl-shift-tab"]),
    Spec::app(
        "window.back",
        "Go Back One Window",
        "Bring back the player window that was in front before this one. Run it again to bring \
         back the one before that, and so on, until you do something else.",
        back_window,
    )
    .tells(&["window.active_changed"])
    .keywords(&["history", "previous", "last", "return"]),
    Spec::app(
        "window.recent",
        "Go to Recent Window",
        "Bring back the last player window that was in front before this one. Run it again to \
         switch back.",
        recent_window,
    )
    .tells(&["window.active_changed"])
    .keywords(&["history", "last", "toggle", "alternate", "switch"])
    .keys(&["secondary-'"]),
    Spec::custom_with(
        "window.move",
        "Move Window To",
        "Give the window another number, from 1. ⌥⌘1 to ⌥⌘9 go to windows by these numbers, and \
         the windows between move up or down by one.",
        Scope::Window,
        &[Arg::required(
            "position",
            Kind::Integer { min: 1 },
            "The new number of the window.",
        )],
        move_to_number,
    )
    .keywords(&["reorder", "number", "renumber", "order"])
    .state(number),
    Spec::custom(
        "window.move.backward",
        "Move Window Backward",
        "Give the window the number before its own. The window with that number takes its old \
         number.",
        Scope::Window,
        |_, target, cx| step_number(target, -1, cx),
    )
    .keywords(&["reorder", "number", "earlier"]),
    Spec::custom(
        "window.move.forward",
        "Move Window Forward",
        "Give the window the number after its own. The window with that number takes its old \
         number.",
        Scope::Window,
        |_, target, cx| step_number(target, 1, cx),
    )
    .keywords(&["reorder", "number", "later"]),
    Spec::window(
        "window.full_screen.toggle",
        "Full Screen",
        "Show the window full screen, or show it as it was before.",
        |_, window, _| switch_full_screen(Switch::Toggle, window),
    )
    .tells(&["window.full_screen.on", "window.full_screen.off"])
    .keywords(&["enter", "exit", "maximize"])
    .keys(on_mac(&["ctrl-cmd-f", "\\"], &["f11", "\\"]))
    .state(|target, cx| {
        target::in_window(target, cx, |_, window, _| Ok(json!(window.is_fullscreen())))
    }),
    Spec::window(
        "window.full_screen.on",
        "Enter Full Screen",
        "Show the window full screen, unless it is already.",
        |_, window, _| switch_full_screen(Switch::On, window),
    )
    .tells(&["window.full_screen.on"])
    .keywords(&["maximize"]),
    Spec::window(
        "window.full_screen.off",
        "Exit Full Screen",
        "Show the window as it was before it was full screen.",
        |_, window, _| switch_full_screen(Switch::Off, window),
    )
    .tells(&["window.full_screen.off"])
    .keys(&["escape"]),
    Spec::window(
        "window.match_video_size",
        "Match Video Size",
        "Size the window so that its videos show at their own size, as far as the screen allows.",
        |player_window, window, cx| player_window.match_video_size(window, cx),
    )
    .keywords(&["fit", "resize", "actual size"])
    .keys(&["secondary-alt-0"]),
    Spec::app(
        "window.float_on_top.toggle",
        "Float on Top",
        "Keep player windows above other apps' windows, or stop.",
        |cx| switch_float_on_top(FloatOnTop::Always, Switch::Toggle, cx),
    )
    .tells(&[
        "app.settings.changed",
        "window.float_on_top.on",
        "window.float_on_top.off",
    ])
    .keywords(&["pin", "always on top", "above"])
    .state(|_, cx| Ok(json!(floats(FloatOnTop::Always, cx)))),
    Spec::app(
        "window.float_on_top.on",
        "Start Floating on Top",
        "Keep player windows above other apps' windows, unless they float on top already.",
        |cx| switch_float_on_top(FloatOnTop::Always, Switch::On, cx),
    )
    .tells(&["app.settings.changed", "window.float_on_top.on"])
    .keywords(&["pin", "always on top", "above"]),
    Spec::app(
        "window.float_on_top.off",
        "Stop Floating on Top",
        "Stop keeping player windows above other apps' windows, unless they float on top while a \
         file in them plays.",
        |cx| switch_float_on_top(FloatOnTop::Always, Switch::Off, cx),
    )
    .tells(&["app.settings.changed", "window.float_on_top.off"])
    .keywords(&["pin", "always on top", "above"]),
    Spec::app(
        "window.float_on_top_while_playing.toggle",
        "Float on Top While Playing",
        "Keep player windows above other apps' windows while a file in them plays, or stop.",
        |cx| switch_float_on_top(FloatOnTop::WhilePlaying, Switch::Toggle, cx),
    )
    .tells(&[
        "app.settings.changed",
        "window.float_on_top_while_playing.on",
        "window.float_on_top_while_playing.off",
    ])
    .keywords(&["pin", "always on top", "above"])
    .state(|_, cx| Ok(json!(floats(FloatOnTop::WhilePlaying, cx)))),
    Spec::app(
        "window.float_on_top_while_playing.on",
        "Start Floating on Top While Playing",
        "Keep player windows above other apps' windows while a file in them plays, unless they do \
         so already.",
        |cx| switch_float_on_top(FloatOnTop::WhilePlaying, Switch::On, cx),
    )
    .tells(&[
        "app.settings.changed",
        "window.float_on_top_while_playing.on",
    ])
    .keywords(&["pin", "always on top", "above"]),
    Spec::app(
        "window.float_on_top_while_playing.off",
        "Stop Floating on Top While Playing",
        "Stop keeping player windows above other apps' windows while a file in them plays, unless \
         they always float on top.",
        |cx| switch_float_on_top(FloatOnTop::WhilePlaying, Switch::Off, cx),
    )
    .tells(&[
        "app.settings.changed",
        "window.float_on_top_while_playing.off",
    ])
    .keywords(&["pin", "always on top", "above"]),
    Spec::window_with(
        "window.show_on_screen",
        "Show on Screen",
        "Show the window full screen on a screen. After it leaves full screen there, it comes back \
         to where it was.",
        &[Arg::required(
            "screen",
            Kind::Integer { min: 0 },
            "The screen's id.",
        )],
        |args, player_window, window, cx| {
            let OnScreen { screen } = args.read()?;
            player_window.show_on_screen(screen, window, cx);
            done()
        },
    )
    .tells(&["window.full_screen.on"])
    .keywords(&["screen", "monitor", "projector", "move"]),
    Spec::window(
        "window.video_only.toggle",
        "Video Only",
        "Show only the window's video, or show the rest again. This hides every panel over the \
         video, the window's own buttons whatever they are set to show, and any toolbar. If the \
         window is free to resize, it gets shorter by the height of the toolbar, and gets that \
         height back with the rest.",
        |player_window, window, cx| switch_video_only(Switch::Toggle, player_window, window, cx),
    )
    .tells(&["window.video_only.on", "window.video_only.off"])
    .keywords(VIDEO_ONLY_WORDS)
    .keys(&["h"])
    .state(|target, cx| {
        target::in_window(target, cx, |player_window, _, _| {
            Ok(json!(player_window.video_only()))
        })
    }),
    Spec::window(
        "window.video_only.on",
        "Show Video Only",
        "Show only the window's video, unless it does so already. This hides every panel over the \
         video, the window's own buttons whatever they are set to show, and any toolbar. If the \
         window is free to resize, it gets shorter by the height of the toolbar.",
        |player_window, window, cx| switch_video_only(Switch::On, player_window, window, cx),
    )
    .tells(&["window.video_only.on"])
    .keywords(VIDEO_ONLY_WORDS),
    Spec::window(
        "window.video_only.off",
        "Show More Than Video",
        "After Video Only, show the panels over the window's video, its own buttons as they are \
         set to show, and any toolbar again. The window gets back the height that the toolbar \
         took.",
        |player_window, window, cx| switch_video_only(Switch::Off, player_window, window, cx),
    )
    .tells(&["window.video_only.off"])
    .keywords(VIDEO_ONLY_WORDS),
    Spec::window(
        "window.ui.toggle",
        "Show/Hide All in Window",
        "If the window shows any panel over the video, hide every panel over the video in each of \
         its blocks. If not, show them all.",
        |player_window, _, cx| switch_panel(Switch::Toggle, None, player_window, cx),
    )
    .tells(&TELLS_ALL)
    .keywords(&["hide", "interface", "ui", "panels", "clean"]),
    Spec::window(
        "window.ui.on",
        "Show All in Window",
        "Show every panel over the video in each block in the window, and in blocks opened in it.",
        |player_window, _, cx| switch_panel(Switch::On, None, player_window, cx),
    )
    .tells(&TELLS_ALL_ON)
    .keywords(&["interface", "ui", "panels"]),
    Spec::window(
        "window.ui.off",
        "Hide All in Window",
        "Hide every panel over the video in each block in the window, and in blocks opened in it.",
        |player_window, _, cx| switch_panel(Switch::Off, None, player_window, cx),
    )
    .tells(&TELLS_ALL_OFF)
    .keywords(&["interface", "ui", "panels", "clean"]),
    Spec::window_with(
        "window.set_ui",
        "Show Panels in Window",
        "Show the named panels over the video in each block in the window, and in blocks opened in \
         it. Hide the other panels.",
        &[PANELS_SHOWN],
        |args, player_window, _, cx| {
            let ShowPanels { visible } = args.read()?;
            player_window.show_over_video(OverVideo::showing(&visible), cx);
            done()
        },
    )
    .tells(&TELLS_ALL_OFF)
    .keywords(&["hide", "interface", "ui", "panels", "clean", "show"])
    .state(|target, cx| {
        target::in_window(target, cx, |player_window, _, _| {
            Ok(json!(player_window.over_video().visible()))
        })
    }),
    Spec::window(
        "window.controls.toggle",
        "Show/Hide Controls in Window",
        "Show the seek bar and buttons at the bottom of each block in the window, and of blocks \
         opened in it, or hide them.",
        |player_window, _, cx| {
            switch_panel(Switch::Toggle, Some(Panel::Controls), player_window, cx)
        },
    )
    .tells(&[
        "window.controls.on",
        "window.controls.off",
        "block.controls.on",
        "block.controls.off",
    ])
    .keywords(&["hide", "player controls", "seek bar", "bottom bar"])
    .state(|target, cx| shown_in_window(target, cx, |shown| shown.controls)),
    Spec::window(
        "window.controls.on",
        "Show Controls in Window",
        "Show the seek bar and buttons at the bottom of each block in the window, and of blocks \
         opened in it.",
        |player_window, _, cx| switch_panel(Switch::On, Some(Panel::Controls), player_window, cx),
    )
    .tells(&["window.controls.on", "block.controls.on"])
    .keywords(&["player controls", "seek bar", "bottom bar"]),
    Spec::window(
        "window.controls.off",
        "Hide Controls in Window",
        "Hide the seek bar and buttons at the bottom of each block in the window, and of blocks \
         opened in it.",
        |player_window, _, cx| switch_panel(Switch::Off, Some(Panel::Controls), player_window, cx),
    )
    .tells(&["window.controls.off", "block.controls.off"])
    .keywords(&["player controls", "seek bar", "bottom bar"]),
    Spec::window(
        "window.top_bar.toggle",
        "Show/Hide Top Bar in Window",
        "Show the file's name and buttons at the top of each block in the window, and of blocks \
         opened in it, or hide them.",
        |player_window, _, cx| switch_panel(Switch::Toggle, Some(Panel::TopBar), player_window, cx),
    )
    .tells(&[
        "window.top_bar.on",
        "window.top_bar.off",
        "block.top_bar.on",
        "block.top_bar.off",
    ])
    .keywords(&["hide", "header", "title", "buttons"])
    .state(|target, cx| shown_in_window(target, cx, |shown| shown.top_bar)),
    Spec::window(
        "window.top_bar.on",
        "Show Top Bar in Window",
        "Show the file's name and buttons at the top of each block in the window, and of blocks \
         opened in it.",
        |player_window, _, cx| switch_panel(Switch::On, Some(Panel::TopBar), player_window, cx),
    )
    .tells(&["window.top_bar.on", "block.top_bar.on"])
    .keywords(&["header", "title", "buttons"]),
    Spec::window(
        "window.top_bar.off",
        "Hide Top Bar in Window",
        "Hide the file's name and buttons at the top of each block in the window, and of blocks \
         opened in it.",
        |player_window, _, cx| switch_panel(Switch::Off, Some(Panel::TopBar), player_window, cx),
    )
    .tells(&["window.top_bar.off", "block.top_bar.off"])
    .keywords(&["header", "title", "buttons"]),
    Spec::window(
        "window.track_switcher.toggle",
        "Show/Hide Switcher in Window",
        "Show the reel over each block in the window, and over blocks opened in it, or pick \
         without it. The reel rolls to the track, speed, aspect ratio, crop or tone mapping that a \
         shortcut picks.",
        |player_window, _, cx| {
            switch_panel(
                Switch::Toggle,
                Some(Panel::TrackSwitcher),
                player_window,
                cx,
            )
        },
    )
    .tells(&[
        "window.track_switcher.on",
        "window.track_switcher.off",
        "block.track_switcher.on",
        "block.track_switcher.off",
    ])
    .keywords(&["hide", "reel", "track switcher", "tracks", "speed", "crop"])
    .state(|target, cx| shown_in_window(target, cx, |shown| shown.track_switcher)),
    Spec::window(
        "window.track_switcher.on",
        "Show Switcher in Window",
        "Show the reel over each block in the window, and over blocks opened in it. The reel rolls \
         to the track, speed, aspect ratio, crop or tone mapping that a shortcut picks.",
        |player_window, _, cx| {
            switch_panel(Switch::On, Some(Panel::TrackSwitcher), player_window, cx)
        },
    )
    .tells(&["window.track_switcher.on", "block.track_switcher.on"])
    .keywords(&["reel", "track switcher", "tracks", "speed", "crop"]),
    Spec::window(
        "window.track_switcher.off",
        "Hide Switcher in Window",
        "Pick without the reel in each block in the window, and in blocks opened in it.",
        |player_window, _, cx| {
            switch_panel(Switch::Off, Some(Panel::TrackSwitcher), player_window, cx)
        },
    )
    .tells(&["window.track_switcher.off", "block.track_switcher.off"])
    .keywords(&["reel", "track switcher", "tracks", "speed", "crop"]),
    Spec::window(
        "window.notes.toggle",
        "Show/Hide Notes in Window",
        "Show notes on what a shortcut changed, such as the volume, over each block in the window \
         and blocks opened in it, or hide them. Notes on what is wrong still show.",
        |player_window, _, cx| switch_panel(Switch::Toggle, Some(Panel::Notes), player_window, cx),
    )
    .tells(&[
        "window.notes.on",
        "window.notes.off",
        "block.notes.on",
        "block.notes.off",
    ])
    .keywords(&["hide", "osd", "on-screen display", "volume", "messages"])
    .state(|target, cx| shown_in_window(target, cx, |shown| shown.notes)),
    Spec::window(
        "window.notes.on",
        "Show Notes in Window",
        "Show notes on what a shortcut changed, such as the volume, over each block in the window \
         and blocks opened in it.",
        |player_window, _, cx| switch_panel(Switch::On, Some(Panel::Notes), player_window, cx),
    )
    .tells(&["window.notes.on", "block.notes.on"])
    .keywords(&["osd", "on-screen display", "volume", "messages"]),
    Spec::window(
        "window.notes.off",
        "Hide Notes in Window",
        "Hide notes on what a shortcut changed over each block in the window and blocks opened in \
         it. Notes on what is wrong still show.",
        |player_window, _, cx| switch_panel(Switch::Off, Some(Panel::Notes), player_window, cx),
    )
    .tells(&["window.notes.off", "block.notes.off"])
    .keywords(&["osd", "on-screen display", "volume", "messages"]),
];

/// What Video Only is found by in the command palette.
const VIDEO_ONLY_WORDS: &[&str] = &[
    "hide",
    "everything",
    "clean",
    "interface",
    "ui",
    "panels",
    "traffic lights",
    "title bar",
    "window buttons",
    "see-through",
];

/// What every panel over the video in a window showing or hiding tells.
const TELLS_ALL: [&str; 20] = panels_told(&[], &[&WINDOW_PANELS, &BLOCK_PANELS], Switch::Toggle);

/// What every panel over the video in a window showing tells.
const TELLS_ALL_ON: [&str; 10] = panels_told(&[], &[&WINDOW_PANELS, &BLOCK_PANELS], Switch::On);

/// What every panel over the video in a window hiding tells.
const TELLS_ALL_OFF: [&str; 10] = panels_told(&[], &[&WINDOW_PANELS, &BLOCK_PANELS], Switch::Off);

/// The argument of `window.set_ui` and `block.set_ui`: the panels to show over
/// the video.
pub const PANELS_SHOWN: Arg = Arg::required(
    "visible",
    Kind::Choices(|| Panel::ALL.map(Panel::key).to_vec()),
    "The panels to show. The panels that you do not name hide.",
);

/// The arguments of `window.set_ui` and `block.set_ui`, as [`PANELS_SHOWN`]
/// describes them.
#[derive(Deserialize)]
pub struct ShowPanels {
    #[serde(deserialize_with = "crate::api::args::words")]
    pub visible: Vec<String>,
}

/// The events for player windows.
pub const EVENTS: &[EventKind] = &[
    EventKind::of_window(
        "window.created",
        "A player window opened.",
        &[EventField::new(
            "label",
            "Its label, or none for a window without one.",
        )],
    ),
    EventKind::of_window(
        "window.closed",
        "A player window closed. Plays tells this after it tells that each of its blocks closed.",
        &[],
    )
    .causes(&["Plays quitting"]),
    EventKind::of_window(
        "window.label_changed",
        "A window got a label, or lost its label.",
        &[EventField::new(
            "label",
            "Its label, or none after the window loses its label.",
        )],
    ),
    EventKind::of_window(
        "window.active_changed",
        "Another player window came to the front, or no window is in front. If no window is in \
         front, its `window_id` and `window_title` are none.",
        &[],
    )
    .causes(&["a click on another window"]),
    EventKind::window(
        "window.video_only.on",
        "A window began to show only its video, with no panel over it and without its own buttons.",
        &[],
    ),
    EventKind::window(
        "window.video_only.off",
        "A window showed its panels and its own buttons again, as they are set to show, after it \
         showed only its video.",
        &[],
    ),
    EventKind::window("window.full_screen.on", "A window went full screen.", &[])
        .causes(&["the window's own full screen button"]),
    EventKind::window(
        "window.full_screen.off",
        "A window came back from full screen.",
        &[],
    )
    .causes(&["the window's own full screen button"]),
    EventKind::app(
        "window.float_on_top.on",
        "Player windows began to float above other apps' windows.",
        &[],
    )
    .causes(&[FLOAT_SET]),
    EventKind::app(
        "window.float_on_top.off",
        "Player windows stopped floating above other apps' windows.",
        &[],
    )
    .causes(&[FLOAT_SET]),
    EventKind::app(
        "window.float_on_top_while_playing.on",
        "Player windows began to float above other apps' windows while a file in them plays.",
        &[],
    )
    .causes(&[FLOAT_SET]),
    EventKind::app(
        "window.float_on_top_while_playing.off",
        "Player windows stopped floating above other apps' windows while a file in them plays.",
        &[],
    )
    .causes(&[FLOAT_SET]),
    EventKind::window(
        "window.ui.on",
        "A panel showed over the video in a window's blocks and blocks opened in it, which showed \
         no panel before.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::window(
        "window.ui.off",
        "Every panel over the video in a window's blocks, and in blocks opened in it, hid.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::window(
        "window.controls.on",
        "The seek bar and buttons at the bottom of a window's blocks, and of blocks opened in it, \
         showed.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::window(
        "window.controls.off",
        "The seek bar and buttons at the bottom of a window's blocks, and of blocks opened in it, \
         hid.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::window(
        "window.top_bar.on",
        "The file's name and buttons at the top of a window's blocks, and of blocks opened in it, \
         showed.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::window(
        "window.top_bar.off",
        "The file's name and buttons at the top of a window's blocks, and of blocks opened in it, \
         hid.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::window(
        "window.track_switcher.on",
        "A window's blocks, and blocks opened in it, show the reel, which rolls to what a shortcut \
         picks.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::window(
        "window.track_switcher.off",
        "A window's blocks, and blocks opened in it, pick without the reel.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::window(
        "window.notes.on",
        "A window's blocks, and blocks opened in it, show notes on what a shortcut changed.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::window(
        "window.notes.off",
        "A window's blocks, and blocks opened in it, show no notes on what a shortcut changed.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::window(
        "window.layout_changed",
        "Blocks came into a window, left it, changed places or moved beside each other. Or a block \
         that floats over the others moved or changed size. Or one block filled the window or \
         stopped filling it.",
        &[
            EventField::new(
                "blocks",
                "The ids of its blocks, in the order that its grid shows them.",
            ),
            EventField::new(
                "arranged",
                "How you put the blocks beside each other, as window.inspect tells it, or none \
                 while they are in rows.",
            ),
            EventField::new(
                "floating",
                "The blocks that float over the others, the lowest first, as window.inspect tells \
                 them.",
            ),
            EventField::new("maximized", "The id of the block that fills it, or none."),
        ],
    )
    .causes(&[
        super::DROPPED,
        "a click on a floating block, which comes over the others that float",
        "dragging a floating block, or one of its edges",
    ]),
];

/// Show the command palette over the window, listing the commands that
/// can run there as they are now, and run lately.
fn show_palette(_: Args, target: &Target, cx: &mut App) -> Outcome {
    let here = here(target, cx)?;
    let listing = Listing::Commands {
        entries: palette::entries(&here, cx),
        recents: recents::COMMANDS.list(cx),
    };
    show(listing, &here, cx)
}

/// Show Go to… over the window, listing the windows, the blocks, the files
/// in the front block's folder and those played lately.
fn show_go_to(_: Args, target: &Target, cx: &mut App) -> Outcome {
    let here = here(target, cx)?;
    let listing = Listing::Places(palette::places(&here, cx));
    show(listing, &here, cx)
}

/// The target naming the window `target` names, or the one in front.
fn here(target: &Target, cx: &App) -> Result<Target, Error> {
    let window = target::window(target, cx)?;
    Ok(Target {
        window: Some(target::read(window, cx)?.id().to_string()),
        block: None,
    })
}

/// Show the palette listing `listing` over the window `here` names, and
/// bring it to the front.
fn show(listing: Listing, here: &Target, cx: &mut App) -> Outcome {
    target::in_window(here, cx, |player_window, window, cx| {
        window.activate_window();
        player_window.show_palette(listing, cx);
        done()
    })
}

#[derive(Deserialize)]
struct OnScreen {
    screen: u32,
}

#[derive(Deserialize)]
struct Rename {
    #[serde(default)]
    label: Option<String>,
}

#[derive(Deserialize)]
struct Position {
    position: usize,
}

/// Returns the items of `window.ls`, one for each player window in the order
/// of their numbers.
pub fn summaries(cx: &App) -> Result<Vec<Value>, Error> {
    let front = target::front_window(cx);
    target::windows(cx)
        .into_iter()
        .enumerate()
        .map(|(at, window)| {
            let summary = target::read(window, cx)?.summary(at + 1, front == Some(window), cx);
            Ok(Value::Object(summary))
        })
        .collect()
}

/// All about the window named, or the one in front.
fn inspect(_: Args, target: &Target, cx: &mut App) -> Outcome {
    let (window, at, _) = place(target, cx)?;
    let front =
        target::front_window(cx).is_some_and(|front| AnyWindowHandle::from(front) == window);
    target::in_window(target, cx, |player_window, window, cx| {
        Ok(Value::Object(player_window.inspect(
            at + 1,
            front,
            window,
            cx,
        )))
    })
}

/// Open an empty player window, in front.
fn new_window(_: Args, cx: &mut App) -> Outcome {
    let window = opened(cx)?;
    let id = window.read(cx).map_err(|_| target::closed())?.id();
    Ok(json!({"window": id.to_string()}))
}

/// A new empty player window, in front.
pub(crate) fn opened(cx: &mut App) -> Result<PlayerWindowHandle, Error> {
    let window = PlayerWindow::open_window(WINDOW_SIZE, cx)
        .map_err(|err| Error::failed(format!("can't open a window: {err:#}")))?;
    window
        .update(cx, |_, window, _| window.activate_window())
        .map_err(|_| target::closed())?;
    Ok(window)
}

/// Close the player windows but the one named, or the one in front.
fn close_others(_: Args, target: &Target, cx: &mut App) -> Outcome {
    let keep = target::window(target, cx)?;
    for window in target::windows(cx) {
        if window != keep {
            // One closing as it's asked to closes anyway.
            window
                .update(cx, |_, window, _| window.remove_window())
                .ok();
        }
    }
    done()
}

/// Where the window named, or in front, is among the player windows, from
/// 0, and how many there are.
fn place(target: &Target, cx: &App) -> Result<(AnyWindowHandle, usize, usize), Error> {
    let window: AnyWindowHandle = target::window(target, cx)?.into();
    let windows = player_windows(cx);
    let at = windows
        .iter()
        .position(|&open| open == window)
        .ok_or_else(|| Error::failed("the window has closed"))?;
    Ok((window, at, windows.len()))
}

/// The number of the window named, or in front, from 1.
fn number(target: &Target, cx: &mut App) -> Outcome {
    let (_, at, _) = place(target, cx)?;
    Ok(json!(at + 1))
}

fn move_to_number(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let Position { position } = args.read()?;
    let (window, _, count) = place(target, cx)?;
    if position > count {
        return Err(Error::bad_args(
            args.command,
            format!("position is at most {count}, as many as there are windows"),
        ));
    }
    move_window(window, position - 1, cx);
    done()
}

/// Move the window named, or in front, `step` places in the numbering, if
/// that's a place: the first stays first, the last last.
fn step_number(target: &Target, step: isize, cx: &mut App) -> Outcome {
    let (window, at, _) = place(target, cx)?;
    if let Some(to) = at.checked_add_signed(step) {
        move_window(window, to, cx);
    }
    done()
}

/// Close the player window named, else the window in front, whatever it
/// is, else the player window in front.
fn close(_: Args, target: &Target, cx: &mut App) -> Outcome {
    let window: AnyWindowHandle = match target.window {
        Some(_) => target::window(target, cx)?.into(),
        None => cx
            .active_window()
            .or_else(|| target::front_window(cx).map(Into::into))
            .ok_or_else(|| Error::not_found("window", "in front"))?,
    };
    window
        .update(cx, |_, window, _| window.remove_window())
        .map_err(|_| Error::failed("the window has closed"))?;
    done()
}

/// What floats player windows on top, or stops them, other than a
/// command: events' cause.
const FLOAT_SET: &str = "a change to floating on top in Settings → Windows, importing a \
                         settings file, or resetting every setting";

/// Show `player_window`'s video only, or what it's set to show again, as
/// `switch` says.
fn switch_video_only(
    switch: Switch,
    player_window: &mut PlayerWindow,
    window: &mut Window,
    cx: &mut Context<PlayerWindow>,
) {
    let on = switch.turn(player_window.video_only());
    player_window.set_video_only(on, window, cx);
}

/// Show `window` full screen, or as it was, as `switch` says.
fn switch_full_screen(switch: Switch, window: &mut Window) {
    let full = window.is_fullscreen();
    if switch.turn(full) != full {
        window.toggle_fullscreen();
    }
}

/// Float player windows on top as `mode` does, or stop, as `switch` says,
/// and keep it so.
fn switch_float_on_top(mode: FloatOnTop, switch: Switch, cx: &mut App) {
    Settings::update(cx, Save::Now, |s| {
        s.float_on_top = s.float_on_top.switched(mode, |on| switch.turn(on));
    });
}

fn floats(mode: FloatOnTop, cx: &App) -> bool {
    cx.global::<Settings>().float_on_top == mode
}

/// Returns the action that brings the player window with this number to the
/// front. The first window is 1.
///
/// It uses only the number, and never a label or an id that has the same
/// digits. If no window has the number, the command does nothing.
pub fn focus(number: usize) -> Run {
    Run(Invocation::new("window.focus")
        .in_window(format!("#{number}"))
        .from(Source::Action))
}

/// Returns the action that gives this number to the window in front. The first
/// window is 1.
pub fn move_to(number: usize) -> Run {
    Run::with("window.move", json!({"position": number}))
}

/// Returns the action that shows the window in front in full screen on a
/// screen. `id` is the id from `screen.ls`.
pub fn show_on_screen(id: u32) -> Run {
    Run::with("window.show_on_screen", json!({"screen": id}))
}

/// Show the panel `panel` picks over the video in `player_window`, and so in
/// its blocks, or hide it, as `switch` says; with none, every panel.
fn switch_panel(
    switch: Switch,
    panel: Option<Panel>,
    player_window: &mut PlayerWindow,
    cx: &mut Context<PlayerWindow>,
) {
    let shown = player_window
        .over_video()
        .switched(panel, |on| switch.turn(on));
    player_window.show_panel(panel, shown, cx);
}

/// Whether the window `target` names, or the one in front, shows the panel
/// `panel` reads.
fn shown_in_window(target: &Target, cx: &mut App, panel: fn(OverVideo) -> bool) -> Outcome {
    target::in_window(target, cx, |player_window, _, _| {
        Ok(json!(panel(player_window.over_video())))
    })
}
