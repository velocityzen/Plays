//! Commands and events of the app (`app.`).
//!
//! They open files and streams, open the windows of the app such as About,
//! show or hide panels in every window, and quit the app.

use std::path::Path;

use gpui::{App, ClipboardItem};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Switch, output, panels_told, settings, window};
use crate::api::args::{Arg, Kind};
use crate::api::events::{APP_PANELS, BLOCK_PANELS, EventField, EventKind, WINDOW_PANELS};
use crate::api::registry::{Args, Outcome, Scope, Spec};
use crate::api::target::{self, Target};
use crate::api::{self, Error};
use crate::app::about::{self, AboutView};
use crate::app::updates;
use crate::audio::AudioEngine;
use crate::player_window::{Opening, PlayerWindow, PlayerWindowHandle};
use crate::progress;
use crate::recents;
use crate::settings::{Panel, Save, Settings, SeveralFiles};
use crate::settings_window::{ABOUT, DEFAULT_PLAYER, SettingsView};
use media::Source;
use media::ffmpeg_version;
use media::source::contains_nul;
use ui::sentence::capitalized;
use ui::theme::layout::WINDOW_SIZE;

/// The commands of the app.
pub const COMMANDS: &[Spec] = &[
    Spec::query(
        "app.inspect",
        "Inspect Plays",
        "Get the version of Plays, its player windows, and where the sound goes.",
        Scope::App,
        "{version, windows: [as window.ls], output: as output.ls}.",
        |_, _, cx| {
            Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "windows": window::summaries(cx)?,
                "output": output::listing(cx),
            }))
        },
    )
    .keywords(&["info", "version", "about", "status"]),
    Spec::query(
        "app.formats",
        "List Formats",
        "List the video and audio formats that Plays can open.",
        Scope::App,
        "[{name, kind, extensions}]: for each format, its name, its kind (video or audio), and the \
         extensions of its files in lowercase.",
        |_, _, _| Ok(formats()),
    )
    .keywords(&["formats", "extensions", "file types", "video", "audio"]),
    Spec::custom_with(
        "app.open",
        "Open Paths or URLs",
        "Play files, the media files in folders, the files that playlist files list, and streams, \
         in the named window or the window in front. If no window is open, open a new one. If \
         Settings say to open in a new window, open a new one unless that window is empty. As \
         Settings say, each plays in its own block, all play one after another in one block, or \
         each plays in its own window. The files of a playlist file play one after another in one \
         block. The first one to open in a window is in front there, and keys go to it.",
        Scope::Window,
        &[
            Arg::required(
                "urls",
                Kind::Texts,
                "Each is the path of a file or folder, a file:// URL, or the URL of a stream.",
            )
            .path(),
            Arg::optional(
                "autoplay",
                Kind::Toggle,
                "Whether each one plays as it opens, or opens paused. If it is not given, \
                 Settings decide.",
            ),
            Arg::optional(
                "several_files",
                Kind::Choice(|| vec!["together", "playlist", "windows"]),
                "How to open several files, or the files of a folder: each in its own block \
                 (together), one after another in one block (playlist), or each in its own window \
                 (windows). If it is not given, Settings decide. More than 32 files always play \
                 one after another in one block.",
            ),
            Arg::optional(
                "new_window",
                Kind::Toggle,
                "Whether to open in a new window, unless the window it would open in is empty. If \
                 it is not given, Settings decide.",
            ),
            Arg::optional(
                "kind",
                Kind::Choice(|| vec!["video", "audio"]),
                "Open only the video files in folders, or only the sound files. If it is not \
                 given, open all their media files.",
            ),
        ],
        open,
    )
    .tells(&[
        "window.created",
        "window.active_changed",
        "block.created",
        "window.layout_changed",
        "block.active_changed",
        "block.playback.opened",
    ])
    .keywords(&["file", "folder", "stream", "url", "play", "add"])
    .returns(
        "{window, blocks}: the id of the window that they open in, and the ids of the blocks made \
         there, in order. If Plays found nothing to open, the list of blocks is empty. Plays sends \
         this answer after it makes the blocks.",
    ),
    Spec::app(
        "app.clear_recent_files",
        "Clear Recent Files",
        "Forget the recently played files and streams that File → Open Recent and Go to… list.",
        |cx| recents::FILES.clear(cx),
    )
    .keywords(&["recent", "history", "forget", "open recent"]),
    Spec::app_with(
        "app.clear_saved_file_settings",
        "Clear Saved File Settings",
        "Forget what Plays saved for each file: where you left it, its tracks, its delays, its \
         picture adjustments, and the files that you added to it. The files themselves do not \
         change. A file that is open keeps what it has, and Plays saves it again.",
        &[],
        |_, cx| Ok(json!(progress::forget_all(cx))),
    )
    .keywords(&[
        "forget", "resume", "position", "progress", "reset", "history",
    ])
    .returns("The number of files that Plays forgot."),
    Spec::app(
        "app.about",
        "About Plays",
        "Show the version of Plays and what it is made with.",
        AboutView::open_window,
    )
    .keywords(&["version", "credits", "licenses"]),
    Spec::app(
        "app.default_player",
        "Make Plays the Default Player…",
        "Open Settings at Default Player to pick the formats that Plays opens for files that you \
         open, for example from Finder or a file manager.",
        |cx| SettingsView::open_at(DEFAULT_PLAYER, cx),
    )
    .keywords(&[
        "default",
        "open with",
        "file types",
        "formats",
        "associations",
    ]),
    Spec::app(
        "app.check_for_updates",
        "Check for Updates…",
        "Open Settings at About and check for a newer version of Plays. If there is one, it \
         downloads in the background and installs when Plays restarts or quits.",
        |cx| {
            SettingsView::open_at(ABOUT, cx);
            updates::check(cx);
        },
    )
    .keywords(&["update", "upgrade", "new version", "download"]),
    Spec::app_with(
        "app.restart_to_update",
        "Restart to Update",
        "Install the downloaded update, and start Plays again to run it.",
        &[],
        |_, cx| {
            updates::restart(cx).map_err(|why| Error::failed(capitalized(&why)))?;
            Ok(Value::Null)
        },
    )
    .keywords(&["update", "upgrade", "install", "relaunch"]),
    Spec::app_with(
        "app.copy_version_info",
        "Copy Version Info",
        "Copy the version of Plays and the day it was built.",
        &[],
        |_, cx| Ok(json!(copy(version_info(), cx))),
    )
    .keywords(&["version", "about", "clipboard"])
    .returns("The text that it copied, for example Plays 0.1.0 (18 November 2026)."),
    Spec::app_with(
        "app.copy_debug_info",
        "Copy Debug Info",
        "Copy what a bug report needs: the version of Plays, the system, the version of FFmpeg, \
         where the sound goes, the windows and blocks, and the changed settings.",
        &[],
        |_, cx| {
            let info = debug_info(cx)?;
            Ok(json!(copy(info, cx)))
        },
    )
    .keywords(&["bug", "report", "diagnostics", "clipboard", "system"])
    .returns("The text that it copied, with one line for each item."),
    Spec::app(
        "app.sponsor",
        "Sponsor Plays",
        "Open the GitHub Sponsors page of Plays in the browser, to support its development.",
        |cx| cx.open_url(about::SPONSORS),
    )
    .keywords(&["sponsor", "donate", "support", "fund", "github"]),
    Spec::app(
        "app.open_repository",
        "Plays on GitHub",
        "Open the repository of Plays in the browser, with its code, issues and releases.",
        |cx| cx.open_url(about::REPOSITORY),
    )
    .keywords(&[
        "github",
        "repository",
        "source",
        "code",
        "issues",
        "website",
    ]),
    // Debug builds only, from the Developer menu.
    #[cfg(debug_assertions)]
    Spec::app(
        "app.show_components",
        "Component Gallery",
        "Show every component in each of its sizes and states, side by side.",
        show_components,
    )
    .keywords(&["developer", "debug", "components", "gallery", "sizes"])
    .developer(),
    // Debug builds only.
    #[cfg(debug_assertions)]
    Spec::app(
        "app.telemetry.toggle",
        "Show/Hide Telemetry",
        "Show the telemetry window, which tells the whole app's state at once: its memory, frame \
         caches, decoders, players, sound and casts, each number with its peak and last minute. If \
         it shows, close it.",
        |cx| crate::telemetry::turn_window(|open| Switch::Toggle.turn(open), cx),
    )
    .keys(&["ctrl-`"])
    .state(|_, cx| Ok(json!(crate::telemetry::is_open(cx))))
    .keywords(&[
        "developer",
        "debug",
        "telemetry",
        "memory",
        "decoders",
        "cache",
        "stats",
    ])
    .developer(),
    // Debug builds only.
    #[cfg(debug_assertions)]
    Spec::app(
        "app.caches.clear",
        "Clear Caches",
        "Empty every player's frame cache, and close the decoders the pool keeps for reuse. They \
         fill again as players pause, seek and open files.",
        |cx| crate::telemetry::clear_caches(cx).detach(),
    )
    .keywords(&[
        "developer",
        "debug",
        "cache",
        "frames",
        "decoders",
        "pool",
        "memory",
        "empty",
    ])
    .developer(),
    Spec::app(
        "app.ui.toggle",
        "Show/Hide All in Every Window",
        "If Settings show any panel over the video, hide every panel in every window. If not, show \
         them all.",
        |cx| switch_panel(Switch::Toggle, None, cx),
    )
    .tells(&TELLS_ALL)
    .keywords(&["hide", "interface", "ui", "panels", "clean"]),
    Spec::app(
        "app.ui.on",
        "Show All in Every Window",
        "Show every panel over the video in every window, and in windows that open later.",
        |cx| switch_panel(Switch::On, None, cx),
    )
    .tells(&TELLS_ALL_ON)
    .keywords(&["interface", "ui", "panels"]),
    Spec::app(
        "app.ui.off",
        "Hide All in Every Window",
        "Hide every panel over the video in every window, and in windows that open later.",
        |cx| switch_panel(Switch::Off, None, cx),
    )
    .tells(&TELLS_ALL_OFF)
    .keywords(&["interface", "ui", "panels", "clean"]),
    Spec::app(
        "app.controls.toggle",
        "Show/Hide Controls in Every Window",
        "Show or hide the seek bar and buttons at the bottom of every block in every window, and \
         of blocks that open later. Settings → Appearance does the same.",
        |cx| switch_panel(Switch::Toggle, Some(Panel::Controls), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.controls.on",
        "app.controls.off",
        "window.controls.on",
        "window.controls.off",
        "block.controls.on",
        "block.controls.off",
    ])
    .keywords(&["hide", "player controls", "seek bar", "bottom bar"])
    .state(|_, cx| Ok(json!(cx.global::<Settings>().over_video.controls))),
    Spec::app(
        "app.controls.on",
        "Show Controls in Every Window",
        "Show the seek bar and buttons at the bottom of every block in every window, and of blocks \
         that open later. Settings → Appearance does the same.",
        |cx| switch_panel(Switch::On, Some(Panel::Controls), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.controls.on",
        "window.controls.on",
        "block.controls.on",
    ])
    .keywords(&["player controls", "seek bar", "bottom bar"]),
    Spec::app(
        "app.controls.off",
        "Hide Controls in Every Window",
        "Hide the seek bar and buttons at the bottom of every block in every window, and of blocks \
         that open later. Settings → Appearance does the same.",
        |cx| switch_panel(Switch::Off, Some(Panel::Controls), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.controls.off",
        "window.controls.off",
        "block.controls.off",
    ])
    .keywords(&["player controls", "seek bar", "bottom bar"]),
    Spec::app(
        "app.top_bar.toggle",
        "Show/Hide Top Bar in Every Window",
        "Show or hide the file's name and buttons at the top of every block in every window, and \
         of blocks that open later. Settings → Appearance does the same.",
        |cx| switch_panel(Switch::Toggle, Some(Panel::TopBar), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.top_bar.on",
        "app.top_bar.off",
        "window.top_bar.on",
        "window.top_bar.off",
        "block.top_bar.on",
        "block.top_bar.off",
    ])
    .keywords(&["hide", "header", "title", "buttons"])
    .state(|_, cx| Ok(json!(cx.global::<Settings>().over_video.top_bar))),
    Spec::app(
        "app.top_bar.on",
        "Show Top Bar in Every Window",
        "Show the file's name and buttons at the top of every block in every window, and of blocks \
         that open later. Settings → Appearance does the same.",
        |cx| switch_panel(Switch::On, Some(Panel::TopBar), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.top_bar.on",
        "window.top_bar.on",
        "block.top_bar.on",
    ])
    .keywords(&["header", "title", "buttons"]),
    Spec::app(
        "app.top_bar.off",
        "Hide Top Bar in Every Window",
        "Hide the file's name and buttons at the top of every block in every window, and of blocks \
         that open later. Settings → Appearance does the same.",
        |cx| switch_panel(Switch::Off, Some(Panel::TopBar), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.top_bar.off",
        "window.top_bar.off",
        "block.top_bar.off",
    ])
    .keywords(&["header", "title", "buttons"]),
    Spec::app(
        "app.track_switcher.toggle",
        "Show/Hide Switcher in Every Window",
        "Show or hide the reel that rolls to the track, speed, aspect ratio, crop or tone mapping \
         that a shortcut picks. This applies to every block in every window, and to blocks that \
         open later. Settings → Appearance does the same.",
        |cx| switch_panel(Switch::Toggle, Some(Panel::TrackSwitcher), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.track_switcher.on",
        "app.track_switcher.off",
        "window.track_switcher.on",
        "window.track_switcher.off",
        "block.track_switcher.on",
        "block.track_switcher.off",
    ])
    .keywords(&["hide", "reel", "track switcher", "tracks", "speed", "crop"])
    .state(|_, cx| Ok(json!(cx.global::<Settings>().over_video.track_switcher))),
    Spec::app(
        "app.track_switcher.on",
        "Show Switcher in Every Window",
        "Show the reel that rolls to the track, speed, aspect ratio, crop or tone mapping that a \
         shortcut picks. This applies to every block in every window, and to blocks that open \
         later. Settings → Appearance does the same.",
        |cx| switch_panel(Switch::On, Some(Panel::TrackSwitcher), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.track_switcher.on",
        "window.track_switcher.on",
        "block.track_switcher.on",
    ])
    .keywords(&["reel", "track switcher", "tracks", "speed", "crop"]),
    Spec::app(
        "app.track_switcher.off",
        "Hide Switcher in Every Window",
        "Hide the reel, so that shortcuts pick without it. This applies to every block in every \
         window, and to blocks that open later. Settings → Appearance does the same.",
        |cx| switch_panel(Switch::Off, Some(Panel::TrackSwitcher), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.track_switcher.off",
        "window.track_switcher.off",
        "block.track_switcher.off",
    ])
    .keywords(&["reel", "track switcher", "tracks", "speed", "crop"]),
    Spec::app(
        "app.notes.toggle",
        "Show/Hide Notes in Every Window",
        "Show or hide notes on what a shortcut changed, such as the volume. This applies to every \
         block in every window, and to blocks that open later. Settings → Appearance does the \
         same. Notes on what is wrong still show.",
        |cx| switch_panel(Switch::Toggle, Some(Panel::Notes), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.notes.on",
        "app.notes.off",
        "window.notes.on",
        "window.notes.off",
        "block.notes.on",
        "block.notes.off",
    ])
    .keywords(&["hide", "osd", "on-screen display", "volume", "messages"])
    .state(|_, cx| Ok(json!(cx.global::<Settings>().over_video.notes))),
    Spec::app(
        "app.notes.on",
        "Show Notes in Every Window",
        "Show notes on what a shortcut changed, such as the volume. This applies to every block in \
         every window, and to blocks that open later. Settings → Appearance does the same.",
        |cx| switch_panel(Switch::On, Some(Panel::Notes), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.notes.on",
        "window.notes.on",
        "block.notes.on",
    ])
    .keywords(&["osd", "on-screen display", "volume", "messages"]),
    Spec::app(
        "app.notes.off",
        "Hide Notes in Every Window",
        "Hide notes on what a shortcut changed. This applies to every block in every window, and \
         to blocks that open later. Settings → Appearance does the same. Notes on what is wrong \
         still show.",
        |cx| switch_panel(Switch::Off, Some(Panel::Notes), cx),
    )
    .tells(&[
        "app.settings.changed",
        "app.notes.off",
        "window.notes.off",
        "block.notes.off",
    ])
    .keywords(&["osd", "on-screen display", "volume", "messages"]),
    Spec::app(
        "app.quit",
        "Quit Plays",
        "Quit Plays. It remembers how far each file played, and stops the devices that it \
         casts to.",
        |cx| cx.quit(),
    )
    .tells(&[
        "block.closed",
        "window.closed",
        "window.active_changed",
        "app.quit",
    ])
    .keywords(&["exit"])
    .keys(&["secondary-q"]),
];

/// What any panel over the video in every window showing or hiding tells
/// first: Settings changing.
const SETTINGS_CHANGED: &[&str] = &["app.settings.changed"];

/// What every panel over the video in every window showing or hiding
/// tells.
const TELLS_ALL: [&str; 31] = panels_told(
    SETTINGS_CHANGED,
    &[&APP_PANELS, &WINDOW_PANELS, &BLOCK_PANELS],
    Switch::Toggle,
);

/// What every panel over the video in every window showing tells.
const TELLS_ALL_ON: [&str; 16] = panels_told(
    SETTINGS_CHANGED,
    &[&APP_PANELS, &WINDOW_PANELS, &BLOCK_PANELS],
    Switch::On,
);

/// What every panel over the video in every window hiding tells.
const TELLS_ALL_OFF: [&str; 16] = panels_told(
    SETTINGS_CHANGED,
    &[&APP_PANELS, &WINDOW_PANELS, &BLOCK_PANELS],
    Switch::Off,
);

/// The events of the app.
pub const EVENTS: &[EventKind] = &[
    EventKind::app(
        "app.command_run",
        "A command is about to run. Plays sends this event before the command changes anything.",
        &[
            EventField::new("command", "The id of the command."),
            EventField::new(
                "source",
                "Where the command was run from: action (a key, a menu item, or a control that \
                 sends an action), ui (a control that runs the command itself), palette, cli, \
                 applescript, shortcuts (an action in Shortcuts, in Spotlight or by Siri), \
                 speaker (an AirPlay speaker, by its buttons, its touch, Siri, or a remote), or \
                 system (the media keys, the buttons of headphones, or the media controls of the \
                 system).",
            ),
            EventField::optional(
                "args",
                "The arguments that the command got. Without arguments, this field is not there.",
            ),
            EventField::optional(
                "target",
                "The window and the block that the command was aimed at, by name. Without a window \
                 or a block, this field is not there.",
            ),
        ],
    )
    .causes(&["every command as it runs"]),
    EventKind::app(
        "app.client_connected",
        "A client, such as the command line, connected to the socket.",
        &[EventField::new(
            "client_id",
            "A number for the client. Its `app.client_left` event has the same number.",
        )],
    )
    .causes(&["a client connecting"]),
    EventKind::app(
        "app.client_left",
        "A client disconnected from the socket.",
        &[EventField::new(
            "client_id",
            "The same number that its `app.client_connected` event had.",
        )],
    )
    .causes(&[
        "a client leaving, or Plays cutting it off, for example because you turned off control \
         from the command line",
    ]),
    EventKind::app(
        "app.ui.on",
        "A panel over the video showed in every window, as Settings set it. Before, no panel \
         showed.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::app(
        "app.ui.off",
        "Every panel over the video in every window hid, as Settings set them.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::app(
        "app.controls.on",
        "The seek bar and buttons at the bottom of every block showed, as Settings set them.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::app(
        "app.controls.off",
        "The seek bar and buttons at the bottom of every block hid, as Settings set them.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::app(
        "app.top_bar.on",
        "The file's name and buttons at the top of every block showed, as Settings set them.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::app(
        "app.top_bar.off",
        "The file's name and buttons at the top of every block hid, as Settings set them.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::app(
        "app.track_switcher.on",
        "Every block now shows the reel that rolls to what a shortcut picks, as Settings set it.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::app(
        "app.track_switcher.off",
        "Shortcuts in every block now pick without the reel, as Settings set it.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::app(
        "app.notes.on",
        "Every block now shows notes on what a shortcut changed, as Settings set it.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::app(
        "app.notes.off",
        "Every block now shows no notes on what a shortcut changed, as Settings set it.",
        &[],
    )
    .causes(&[super::PANELS_SET]),
    EventKind::to_everyone(
        "app.quit",
        "Plays is quitting. This event comes last, after the closing event of each window that is \
         still open.",
        &[],
    )
    .causes(&["Plays quitting from the Dock or with the system"]),
    EventKind::app(
        "app.equalizer.presets_changed",
        "The presets of the equalizer changed.",
        &[EventField::new(
            "presets",
            "The names of all presets, in the order of the alphabet.",
        )],
    )
    .causes(&["a change that Plays finds in the folder of the presets"]),
];

/// Put `text` on the clipboard, handing it back.
fn copy(text: String, cx: &mut App) -> String {
    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    text
}

/// The component gallery, opened on the screen in use, floating as the
/// player windows do.
#[cfg(debug_assertions)]
fn show_components(cx: &mut App) {
    let screen = crate::screens::in_use(cx);
    if ui::gallery::GalleryView::open_window(screen, cx) {
        crate::player_window::float_with_players(cx);
    }
}

/// "Plays 0.1.0 (18 November 2026)".
fn version_info() -> String {
    format!(
        "Plays {} ({})",
        env!("CARGO_PKG_VERSION"),
        about::release_date()
    )
}

/// The version, the system, FFmpeg's version, where the sound goes, how
/// many windows and blocks there are, and each setting changed.
fn debug_info(cx: &App) -> Result<String, Error> {
    let windows = window::summaries(cx)?;
    let blocks: u64 = windows
        .iter()
        .filter_map(|window| window["blocks"].as_u64())
        .sum();
    let mut lines = vec![
        version_info(),
        format!(
            "System: {} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        format!("FFmpeg: {}", ffmpeg_version()),
        format!("Sound: {}", AudioEngine::device_description(cx)),
        format!("Windows: {}, blocks: {blocks}", windows.len()),
    ];
    let changed = settings::changed(cx);
    if changed.is_empty() {
        lines.push("Settings: as Plays starts them out".to_owned());
    } else {
        lines.push("Settings changed:".to_owned());
        lines.extend(
            changed
                .iter()
                .map(|(key, value)| format!("  {key}: {value}")),
        );
    }
    Ok(lines.join("\n"))
}

/// The formats Plays opens, as `app.formats` hands them back.
fn formats() -> Value {
    file_types::FORMATS
        .iter()
        .map(|format| {
            json!({
                "name": format.name,
                "kind": format.kind.name(),
                "extensions": format.extensions,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct Open {
    urls: Vec<String>,
    autoplay: Option<bool>,
    several_files: Option<SeveralFiles>,
    new_window: Option<bool>,
    kind: Option<MediaKind>,
}

/// Video or sound, as `app.open`'s `kind` says it.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum MediaKind {
    Video,
    Audio,
}

impl From<MediaKind> for file_types::Kind {
    fn from(kind: MediaKind) -> Self {
        match kind {
            MediaKind::Video => Self::Video,
            MediaKind::Audio => Self::Audio,
        }
    }
}

/// Open what `args` list in the window `target` names, or the one in
/// front, bringing it to the front, or in a new window with none open.
/// Hands back the window's id; over the socket, once they're made, the
/// blocks' too.
fn open(args: Args, target: &Target, cx: &mut App) -> Outcome {
    let Open {
        urls,
        autoplay,
        several_files,
        new_window,
        kind,
    } = args.read()?;
    let sources = urls
        .iter()
        .map(|url| source(url).map_err(|why| Error::bad_args(args.command, why)))
        .collect::<Result<Vec<_>, _>>()?;
    let window = match target::window(target, cx) {
        Ok(window) => window,
        Err(_) if target.window.is_none() => PlayerWindow::open_window(WINDOW_SIZE, cx)
            .map_err(|err| Error::failed(format!("can't open a window: {err:#}")))?,
        Err(err) => return Err(err),
    };
    let window = PlayerWindow::to_open_in(window, new_window, cx)
        .map_err(|err| Error::failed(format!("can't open a window: {err:#}")))?;
    let made = window
        .update(cx, |player_window, window, cx| {
            window.activate_window();
            let opening = Opening {
                autoplay,
                several_files,
                kind: kind.map(Into::into),
                ..Opening::default()
            };
            player_window.open_as(sources, opening, cx)
        })
        .map_err(|_| Error::failed("the window has closed"))?;
    let id = target::read(window, cx)?.id().to_string();
    let opened = json!({"window": id});
    let answer = cx.spawn(async move |_| {
        let blocks = made
            .await
            .map_err(|_| Error::failed("the window closed before what it opened was"))?;
        let blocks: Vec<String> = blocks.iter().map(ToString::to_string).collect();
        Ok(json!({"window": id, "blocks": blocks}))
    });
    api::answer_later(answer, cx);
    Ok(opened)
}

/// What `url` opens: a file or folder by its full path or file:// URL, or
/// a stream; or why it's neither.
pub(super) fn source(url: &str) -> Result<Source, String> {
    let path = Path::new(url);
    if path.is_absolute() && !contains_nul(path) {
        return Ok(Source::File(path.into()));
    }
    if let Some(source) = Source::from_open_url(url) {
        return Ok(source);
    }
    let why = match Source::parse_url(url) {
        Err(why) if url.contains("://") => why,
        _ => "give a file's full path, or a URL".to_owned(),
    };
    Err(format!("{url}: {why}"))
}

/// Show the panel `panel` picks over the video in Settings, and so in
/// every window and block, or hide it, as `switch` says, and keep it so;
/// with none, every panel.
fn switch_panel(switch: Switch, panel: Option<Panel>, cx: &mut App) {
    Settings::update(cx, Save::Now, |settings| {
        settings.over_video = settings.over_video.switched(panel, |on| switch.turn(on));
    });
    // In every window and block, whatever each showed: Settings changing
    // reach only those showing what Settings did.
    let shown = cx.global::<Settings>().over_video;
    for window in cx.windows().into_iter().filter_map(PlayerWindowHandle::of) {
        window
            .update(cx, |player_window, _, cx| {
                player_window.show_panel(panel, shown, cx)
            })
            .ok();
    }
}

#[cfg(test)]
#[path = "tests/app.rs"]
mod tests;
