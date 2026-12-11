//! `block.playlist`: a block's playlist, what it plays one after another,
//! and its window: listing it, playing a file in it, moving files, adding
//! them and taking them out, and saving it as a playlist file.

use std::path::PathBuf;

use gpui::App;
use serde::Deserialize;
use serde_json::{Value, json};

use super::app::source;
use super::{Switch, done};
use crate::api::Error;
use crate::api::args::{Arg, Kind};
use crate::api::events::{EventField, EventKind};
use crate::api::registry::{Outcome, Scope, Spec};
use crate::api::target::{self, Target};
use crate::block::{Block, PlaylistRow};

/// What the playlist window is looked for by.
const WINDOW: &[&str] = &["playlist", "queue", "files", "list", "window"];

/// What `block.playlist.ls` hands back, and `block.playlist.changed` tells.
const LISTED: &str = "{items: [{number, title, file, url}], playing, next}: the files in \
     order, each by its place from 1, its name, and its path or its stream's URL (without \
     a user, password or query; the other null); the place of the one it plays, null if \
     it was taken out of it as it played; and the place of the one it plays next, null \
     at its end. Without a playlist, the one it plays.";

pub const COMMANDS: &[Spec] = &[
    Spec::query(
        "block.playlist.ls",
        "List Playlist",
        "List the files the block plays one after another: its playlist, or the one it \
         plays.",
        Scope::Block,
        LISTED,
        |_, target, cx| target::read_block(target, cx, |block, _| listed(block)),
    )
    .keywords(&["list", "ls", "queue", "files"]),
    Spec::custom(
        "block.playlist.window.toggle",
        "Show/Hide Playlist Window",
        "Show the files the block plays one after another in a window of its own, beside \
         the one it's in, to play one, move them, add files, take them out and save them; \
         or close it.",
        Scope::Block,
        |_, target, cx| turn_window(Switch::Toggle, target, cx),
    )
    .tells(&["block.playlist.window.on", "block.playlist.window.off"])
    .keywords(WINDOW)
    .keys(&["shift-p"])
    .state(|target, cx| {
        target::read_block(target, cx, |block, _| json!(block.shows_playlist_window()))
    }),
    Spec::custom(
        "block.playlist.window.on",
        "Show Playlist Window",
        "Show the files the block plays one after another in a window of its own, beside \
         the one it's in; one open comes to the front.",
        Scope::Block,
        |_, target, cx| turn_window(Switch::On, target, cx),
    )
    .tells(&["block.playlist.window.on"])
    .keywords(WINDOW),
    Spec::custom(
        "block.playlist.window.off",
        "Close Playlist Window",
        "Close the block's playlist window, unless it's closed already.",
        Scope::Block,
        |_, target, cx| turn_window(Switch::Off, target, cx),
    )
    .tells(&["block.playlist.window.off"])
    .keywords(WINDOW),
    Spec::block_with(
        "block.playlist.play",
        "Play from Playlist",
        "Play the file at a place in the block's playlist instead, playing if this one is: \
         in the languages picked in this one, and with its delays, unless it has its own. \
         Nothing, if it plays it already.",
        NUMBER,
        |args, block, _, cx| {
            let Number { number } = args.read()?;
            if !block.play_in_playlist(number, cx) {
                return Err(not_in_it(number));
            }
            done()
        },
    )
    .tells(&["block.playback.opened", "block.playlist.changed"])
    .keywords(&["pick", "jump", "file", "queue"]),
    Spec::block_with(
        "block.playlist.move",
        "Move in Playlist",
        "Move a file in the block's playlist to another place.",
        &[
            Arg::required("from", Kind::Integer { min: 1 }, "Its place, from 1."),
            Arg::required(
                "to",
                Kind::Integer { min: 1 },
                "The place it's to be in, from 1, once moved.",
            ),
        ],
        |args, block, _, cx| {
            let Move { from, to } = args.read()?;
            if !block.move_in_playlist(from, to, cx) {
                return Err(not_in_it(from.max(to)));
            }
            done()
        },
    )
    .tells(&["block.playlist.changed"])
    .keywords(&["order", "reorder", "drag", "queue"]),
    Spec::block_with(
        "block.playlist.add",
        "Add to Playlist…",
        "Add files to the block's playlist, the media files in folders and what playlist \
         files list, and streams; a block playing one file alone plays them after it. With \
         none, it asks for them.",
        &[
            Arg::optional(
                "paths",
                Kind::Texts,
                "Each a file's or folder's path, a file:// URL, or a stream's URL; none, to \
                 pick them in a dialog.",
            )
            .path(),
            Arg::optional(
                "at",
                Kind::Integer { min: 1 },
                "The place the first is to be in, from 1: after the rest if not given.",
            ),
        ],
        |args, block, _, cx| {
            let Add { paths, at } = args.read()?;
            let Some(paths) = paths else {
                block.ask_to_add_to_playlist(cx);
                return done();
            };
            let sources = (paths.iter())
                .map(|path| source(path).map_err(|why| Error::bad_args(args.command, why)))
                .collect::<Result<Vec<_>, _>>()?;
            block.add_to_playlist(sources, at, cx).detach();
            done()
        },
    )
    .tells(&["block.playlist.changed"])
    .keywords(&["append", "insert", "queue", "open", "file", "folder"]),
    Spec::block_with(
        "block.playlist.remove",
        "Take Out of Playlist",
        "Take a file out of the block's playlist. The one it plays plays on, out of it, and \
         the playlist goes on from where it was once it ends.",
        NUMBER,
        |args, block, _, cx| {
            let Number { number } = args.read()?;
            if !block.remove_from_playlist(number, cx) {
                return Err(not_in_it(number));
            }
            done()
        },
    )
    .tells(&["block.playlist.changed"])
    .keywords(&["delete", "remove", "drop", "queue"]),
    Spec::block_with(
        "block.playlist.save",
        "Save Playlist…",
        "Save the block's playlist, or the one it plays, as an M3U playlist file, to open \
         later: each file by its path from the playlist's folder, where it's on the same \
         disk, each stream by its URL. With no path, it asks where.",
        &[Arg::optional(
            "path",
            Kind::Text,
            "Where to save it, a `.m3u8` file's path; none, to pick it in a dialog.",
        )
        .path()],
        |args, block, _, cx| {
            let Save { path } = args.read()?;
            match path {
                Some(path) if !path.is_absolute() => {
                    let why = format!("{}: give a file's full path", path.display());
                    Err(Error::bad_args(args.command, why))
                }
                Some(path) => {
                    block.save_playlist(path, cx).detach();
                    done()
                }
                None => {
                    block.ask_to_save_playlist(cx);
                    done()
                }
            }
        },
    )
    .keywords(&["export", "m3u", "m3u8", "write", "keep"]),
];

pub const EVENTS: &[EventKind] = &[
    EventKind::block(
        "block.playlist.changed",
        "A block's playlist changed: a file in it played, or one moved, added or taken out.",
        &[
            EventField::new("items", "Its files, as block.playlist.ls lists them."),
            EventField::new("playing", "The place of the one it plays, from 1, or null."),
            EventField::new("next", "The place of the one it plays next, or null."),
        ],
    )
    .causes(&[
        "a file in it playing on from the one before, or picked in its window",
        "a file playing as Previous File or Next File, or Play File Instead",
    ]),
    EventKind::block(
        "block.playlist.window.on",
        "A block's playlist window opened.",
        &[],
    ),
    EventKind::block(
        "block.playlist.window.off",
        "A block's playlist window closed, while the block stays.",
        &[],
    )
    .causes(&["the window's own close button"]),
];

/// A place in a playlist.
const NUMBER: &[Arg] = &[Arg::required(
    "number",
    Kind::Integer { min: 1 },
    "Its place, from 1.",
)];

#[derive(Deserialize)]
struct Number {
    number: usize,
}

#[derive(Deserialize)]
struct Move {
    from: usize,
    to: usize,
}

#[derive(Deserialize)]
struct Add {
    paths: Option<Vec<String>>,
    at: Option<usize>,
}

#[derive(Deserialize)]
struct Save {
    path: Option<PathBuf>,
}

fn not_in_it(number: usize) -> Error {
    Error::not_found("file in its playlist", number.to_string())
}

/// Open the playlist window of the block named, or the one keys go to, or
/// close it, as `switch` says.
fn turn_window(switch: Switch, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    crate::block::turn_playlist_window(&block, window.into(), |open| switch.turn(open), cx);
    done()
}

/// `block`'s playlist as `block.playlist.ls` lists it (`LISTED`).
pub fn listed(block: &Block) -> Value {
    let rows = block.playlist_rows();
    let items: Vec<Value> = rows.iter().filter_map(item).collect();
    let current = rows.iter().position(|row| row.current);
    let playing = current.and_then(|at| rows[at].number);
    let next = current.and_then(|at| rows[at + 1..].iter().find_map(|row| row.number));
    json!({"items": items, "playing": playing, "next": next})
}

/// A file in a playlist, as `LISTED` says it; none for the one playing
/// taken out of it.
fn item(row: &PlaylistRow) -> Option<Value> {
    let number = row.number?;
    let (file, url) = match &row.source {
        crate::media::Source::File(path) => (Some(path.display().to_string()), None),
        crate::media::Source::Url(_) => (None, Some(row.source.to_string())),
    };
    Some(json!({
        "number": number,
        "title": row.source.name(),
        "file": file,
        "url": url,
    }))
}

#[cfg(test)]
#[path = "tests/playlist.rs"]
mod tests;
