//! The commands and the events, in one file for each namespace.

mod app;
mod audio;
pub mod block;
pub mod cast;
mod cli;
pub mod equalizer;
pub mod output;
pub mod playback;
pub mod playlist;
mod screen;
pub mod settings;
mod subtitles;
pub mod video;
pub mod window;

use std::path::{Path, PathBuf};

use gpui::{App, Context};
use serde::Deserialize;
use serde_json::{Value, json};

use super::args::{Arg, Kind};
use super::events::{EventKind, PanelEvents};
use super::registry::{Args, Outcome, Spec};
use super::{Error, Run};
use crate::block::Block;
use crate::player_window::all::Blocks;
use media::tracks::TrackKind;

/// The commands of every namespace, in the order in which lists show them.
pub const ALL: [&[Spec]; 14] = [
    app::COMMANDS,
    window::COMMANDS,
    block::COMMANDS,
    playback::COMMANDS,
    playlist::COMMANDS,
    audio::COMMANDS,
    equalizer::COMMANDS,
    subtitles::COMMANDS,
    video::COMMANDS,
    cast::COMMANDS,
    output::COMMANDS,
    screen::COMMANDS,
    settings::COMMANDS,
    cli::COMMANDS,
];

/// The events of each namespace that has events, in the order of [`ALL`].
pub const EVENTS: [(&str, &[EventKind]); 11] = [
    ("app", app::EVENTS),
    ("window", window::EVENTS),
    ("block", block::EVENTS),
    ("block.playback", playback::EVENTS),
    ("block.playlist", playlist::EVENTS),
    ("block.audio", audio::EVENTS),
    ("block.subtitles", subtitles::EVENTS),
    ("block.video", video::EVENTS),
    ("cast", cast::EVENTS),
    ("output", output::EVENTS),
    ("app.settings", settings::EVENTS),
];

/// What opens files in a window, other than a command: events' cause.
const DROPPED: &str = "files that you drop on a window or pick after `window.open_files` or \
     `window.open_url` asks for them";

/// The namespaces with their titles, in the order of Settings → Shortcuts.
pub const NAMESPACES: [(&str, &str); 20] = [
    ("block.playback", "Playback"),
    ("window.playback", "Playback in a window"),
    ("app.playback", "Playback in every window"),
    ("block.playlist", "Playlist"),
    ("block.audio", "Audio"),
    ("window.audio", "Audio in a window"),
    ("app.audio", "Audio in every window"),
    ("block.subtitles", "Subtitles"),
    ("window.subtitles", "Subtitles in a window"),
    ("app.subtitles", "Subtitles in every window"),
    ("block.video", "Video"),
    ("window.video", "Video in a window"),
    ("app.video", "Video in every window"),
    ("window", "Windows"),
    ("block", "Blocks in a window"),
    ("cast", "Casting"),
    ("output", "Audio Output"),
    ("app.settings", "Settings"),
    ("app", "Plays"),
    ("cli", "Command line"),
];

/// What shows or hides a panel over the video, other than a command:
/// events' cause.
const PANELS_SET: &str = "an action in Settings that turns a panel over the video on or off, \
     imports a settings file or resets every setting";

/// A change to a feature that can be on or off.
///
/// Such a feature has three commands, whose ids end in `.toggle`, `.on` and
/// `.off`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// Turns the feature on if it is off, and off if it is on.
    Toggle,
    /// Turns the feature on, or leaves it on.
    On,
    /// Turns the feature off, or leaves it off.
    Off,
}

impl Switch {
    /// Returns whether the feature must be on after the change. `on` is
    /// whether it is on now.
    pub fn turn(self, on: bool) -> bool {
        match self {
            Self::Toggle => !on,
            Self::On => true,
            Self::Off => false,
        }
    }
}

/// What switching every panel over the video in each of `scopes` tells,
/// after `first`: each panel's showing, its hiding, or for a toggle either.
const fn panels_told<const N: usize>(
    first: &[&'static str],
    scopes: &[&PanelEvents],
    switch: Switch,
) -> [&'static str; N] {
    let (from, to) = match switch {
        Switch::Toggle => (0, 2),
        Switch::On => (0, 1),
        Switch::Off => (1, 2),
    };
    let mut told = [""; N];
    let mut at = 0;
    while at < first.len() {
        told[at] = first[at];
        at += 1;
    }
    let mut scope = 0;
    while scope < scopes.len() {
        let mut panel = 0;
        while panel < scopes[scope].len() {
            let mut switched = from;
            while switched < to {
                told[at] = scopes[scope][panel][switched];
                at += 1;
                switched += 1;
            }
            panel += 1;
        }
        scope += 1;
    }
    assert!(at == N, "as many events as told");
    told
}

/// Done, with nothing to hand back.
fn done() -> Outcome {
    Ok(Value::Null)
}

/// A track's number, from 1 as the tracks menu lists them; none for no
/// subtitles.
#[derive(Deserialize)]
struct Track {
    number: Option<usize>,
}

/// Returns the id of the command that selects a track of the kind `kind`.
pub fn pick_command(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "block.video.select_track",
        TrackKind::Audio => "block.audio.select_track",
        TrackKind::Subtitle => "block.subtitles.select_track",
    }
}

/// Returns the action that selects a track of the active block.
///
/// `number` counts the tracks of this kind from 1, as the menu of tracks does.
/// For subtitles, `None` turns them off.
pub fn pick_track(kind: TrackKind, number: Option<usize>) -> Run {
    Run::with(pick_command(kind), json!({"number": number}))
}

/// That a file has no track numbered `number`.
fn no_track(number: Option<usize>) -> Error {
    let number = number.map_or_else(|| "off".to_owned(), |number| number.to_string());
    Error::not_found("track", number)
}

/// Play the track of `kind` numbered in `args`, from 1 as the tracks menu
/// lists them; with none, no subtitles.
fn select_track(
    args: Args,
    kind: TrackKind,
    block: &mut Block,
    cx: &mut Context<Block>,
) -> Outcome {
    let Track { number } = args.read()?;
    if block.select_track_number(kind, number, cx) {
        done()
    } else {
        Err(no_track(number))
    }
}

/// A file to add to what plays, by its full path; none, to ask for one.
#[derive(Deserialize)]
struct AddFile {
    path: Option<PathBuf>,
}

/// What the commands adding a file take.
const ADD_FILE: &[Arg] = &[Arg::optional(
    "path",
    Kind::Text,
    "The path of the file. With none, you pick the file in a dialog.",
)
.path()];

/// The error of a `path` that `command` can't tell the folder of.
fn no_full_path(command: &'static str, path: &Path) -> Error {
    let why = format!("{}: give a file's full path", path.display());
    Error::bad_args(command, why)
}

/// Add the `kind` of tracks of the file `args` name, or of one asked for,
/// and play the first, as `Block::add_file` does.
fn add_file(args: Args, kind: TrackKind, block: &mut Block, cx: &mut Context<Block>) -> Outcome {
    let AddFile { path } = args.read()?;
    match path {
        Some(path) if !path.is_absolute() => Err(no_full_path(args.command, &path)),
        Some(path) => {
            block.add_file(path, kind, cx);
            done()
        }
        None => {
            block.ask_to_add_file(kind, cx);
            done()
        }
    }
}

/// `select_track` in each block that has the track.
fn select_tracks(args: Args, kind: TrackKind, blocks: &Blocks, cx: &mut App) -> Outcome {
    let Track { number } = args.read()?;
    if blocks.select_track_number(kind, number, cx) {
        done()
    } else {
        Err(no_track(number))
    }
}

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
