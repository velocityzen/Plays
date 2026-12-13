//! The commands, a file for each namespace, in the order they're listed.

mod app;
mod audio;
pub mod block;
pub mod cast;
mod cli;
pub mod output;
pub mod playback;
pub mod playlist;
mod screen;
pub mod settings;
mod subtitles;
pub mod video;
pub mod window;

use std::path::PathBuf;

use gpui::{App, Context};
use serde::Deserialize;
use serde_json::{Value, json};

use super::args::{Arg, Kind};
use super::events::{EventKind, PanelEvents};
use super::registry::{Args, Outcome, Spec};
use super::{Error, Run};
use crate::block::Block;
use crate::media::tracks::TrackKind;
use crate::player_window::all::Players;

/// Every namespace's commands.
pub const ALL: [&[Spec]; 13] = [
    app::COMMANDS,
    window::COMMANDS,
    block::COMMANDS,
    playback::COMMANDS,
    playlist::COMMANDS,
    audio::COMMANDS,
    subtitles::COMMANDS,
    video::COMMANDS,
    cast::COMMANDS,
    output::COMMANDS,
    screen::COMMANDS,
    settings::COMMANDS,
    cli::COMMANDS,
];

/// The events of each namespace that has any, in the order of `ALL`.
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

/// The namespaces, in the order Settings → Hotkeys lists their commands,
/// each with its title there.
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

/// What a feature's commands do with it: `<feature>.toggle`, `.on` and
/// `.off`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// On if it's off, else off.
    Toggle,
    /// On, unless it is already.
    On,
    /// Off, unless it is already.
    Off,
}

impl Switch {
    /// Whether it's to be on, given whether it is.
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

/// The command picking one of a block's tracks of `kind`.
pub fn pick_command(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "block.video.select_track",
        TrackKind::Audio => "block.audio.select_track",
        TrackKind::Subtitle => "block.subtitles.select_track",
    }
}

/// Play the block in front's track of `kind` numbered `number`, from 1
/// as the tracks menu lists them; none, for no subtitles.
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
    player: &mut Block,
    cx: &mut Context<Block>,
) -> Outcome {
    let Track { number } = args.read()?;
    if player.select_track_number(kind, number, cx) {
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

/// Add the `kind` of tracks of the file `args` name, or of one asked for,
/// and play the first, as `Block::add_file` does.
fn add_file(args: Args, kind: TrackKind, player: &mut Block, cx: &mut Context<Block>) -> Outcome {
    let AddFile { path } = args.read()?;
    match path {
        Some(path) if !path.is_absolute() => {
            let why = format!("{}: give a file's full path", path.display());
            Err(Error::bad_args(args.command, why))
        }
        Some(path) => {
            player.add_file(path, kind, cx);
            done()
        }
        None => {
            player.ask_to_add_file(kind, cx);
            done()
        }
    }
}

/// `select_track` in each block that has the track.
fn select_tracks(args: Args, kind: TrackKind, players: &Players, cx: &mut App) -> Outcome {
    let Track { number } = args.read()?;
    if players.select_track_number(kind, number, cx) {
        done()
    } else {
        Err(no_track(number))
    }
}

#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;
