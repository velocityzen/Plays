//! Commands and events for the playlist of a block (`block.playlist.`), which
//! holds the files that it plays one after another.
//!
//! They list, play, add, move and remove files, save the playlist as a file,
//! and open its window.

use std::path::PathBuf;

use gpui::{App, ClipboardItem};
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
use media::Source;

/// What the playlist window is looked for by.
const WINDOW: &[&str] = &["playlist", "queue", "files", "list", "window"];

/// What `block.playlist.ls` hands back, and `block.playlist.changed` tells.
const LISTED: &str = "{items: [{number, title, file, url}], playing, next}: the files in order. \
     Each item has its place from 1, its name, and its path or the URL of its stream, with null \
     for the other. A URL has no user, password or query. The playing field is the place of the \
     file that plays now. If that file was taken out of the playlist as it played, it is null. The \
     next field is the place of the file that plays next, and it is null at the end. Without a \
     playlist, items has only the file that plays.";

/// The commands for the playlist of a block.
pub const COMMANDS: &[Spec] = &[
    Spec::query(
        "block.playlist.ls",
        "List Playlist",
        "List the files that the block plays one after another. This is its playlist, or the one \
         file that it plays.",
        Scope::Block,
        LISTED,
        |_, target, cx| {
            target::read_block(target, cx, |block, _| {
                Value::clone(&block.playlist_listed())
            })
        },
    )
    .keywords(&["list", "ls", "queue", "files"]),
    Spec::custom(
        "block.playlist.window.toggle",
        "Show/Hide Playlist Window",
        "Show the files that the block plays one after another in a separate window beside its own \
         window, or close that window. There, you can play a file, move files, add files, take \
         them out and save them.",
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
        "Show the files that the block plays one after another in a separate window beside its own \
         window. If that window is open already, bring it to the front.",
        Scope::Block,
        |_, target, cx| turn_window(Switch::On, target, cx),
    )
    .tells(&["block.playlist.window.on"])
    .keywords(WINDOW),
    Spec::custom(
        "block.playlist.window.off",
        "Close Playlist Window",
        "Close the block's playlist window, unless it is closed already.",
        Scope::Block,
        |_, target, cx| turn_window(Switch::Off, target, cx),
    )
    .tells(&["block.playlist.window.off"])
    .keywords(WINDOW),
    Spec::block_with(
        "block.playlist.play",
        "Play from Playlist",
        "Play the file at a place in the block's playlist instead of this one. If this one plays, \
         the new one plays too. It gets the languages picked in this one and the delays of this \
         one, unless it has its own. If the block plays it already, nothing happens.",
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
        "Move files in the block's playlist to another place. They go together and keep their \
         order.",
        &[
            Arg::required(
                "from",
                Kind::Integers { min: 1 },
                "The places of the files, from 1.",
            ),
            Arg::required(
                "to",
                Kind::Integer { min: 1 },
                "The place of the first of them after the move, from 1.",
            ),
        ],
        |args, block, _, cx| {
            let Move { from, to } = args.read()?;
            if !block.move_in_playlist(&from, to, cx) {
                let last = to + distinct(&from) - 1;
                return Err(not_in_it(from.into_iter().fold(last, usize::max)));
            }
            done()
        },
    )
    .tells(&["block.playlist.changed"])
    .keywords(&["order", "reorder", "drag", "queue"]),
    Spec::block_with(
        "block.playlist.add",
        "Add to Playlist…",
        "Add files, the media files in folders, the files that playlist files list, and streams to \
         the block's playlist. A block that plays one file alone plays them after it. With no \
         paths, Plays asks for them.",
        &[
            Arg::optional(
                "paths",
                Kind::Texts,
                "Each is the path of a file or folder, a file:// URL, or the URL of a stream. With \
                 none, you pick them in a dialog.",
            )
            .path(),
            Arg::optional(
                "at",
                Kind::Integer { min: 1 },
                "The place of the first one, from 1. If it is not given, they go after the other \
                 files.",
            ),
        ],
        |args, block, _, cx| {
            let Add { paths, at } = args.read()?;
            let Some(paths) = paths else {
                block.ask_to_add_to_playlist(at, cx);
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
    Spec::custom(
        "block.playlist.add_urls",
        "Add URLs to Playlist…",
        "Type or paste what to add to the block's playlist, in a sheet over its playlist window: \
         the URLs of streams, and the paths of files and folders. Line breaks, commas and spaces \
         separate them. The window opens if it is closed. To add them without the sheet, give \
         them to block.playlist.add.",
        Scope::Block,
        |_, target, cx| {
            let (window, block) = target::block(target, cx)?;
            crate::block::ask_for_playlist_urls(&block, window.into(), cx);
            done()
        },
    )
    .tells(&["block.playlist.window.on"])
    .keywords(&["stream", "link", "url", "http", "paste", "queue"]),
    Spec::block_with(
        "block.playlist.remove",
        "Take Out of Playlist",
        "Take files out of the block's playlist. If one is the file that plays, it plays on \
         outside the playlist. Once it ends, the playlist goes on from its first file.",
        NUMBERS,
        |args, block, _, cx| {
            let Numbers { numbers } = args.read()?;
            if !block.remove_from_playlist(&numbers, cx) {
                return Err(first_not_in_it(block, &numbers));
            }
            done()
        },
    )
    .tells(&["block.playlist.changed"])
    .keywords(&["delete", "remove", "drop", "queue"]),
    Spec::block_with(
        "block.playlist.reveal",
        "Show Playlist Files",
        "Show files of the block's playlist in the file manager of the system. Streams have no \
         file to show.",
        NUMBERS,
        |args, block, _, cx| {
            let Numbers { numbers } = args.read()?;
            let Some(sources) = block.playlist_files(&numbers) else {
                return Err(first_not_in_it(block, &numbers));
            };
            let paths: Vec<_> = (sources.into_iter())
                .filter_map(|source| match source {
                    Source::File(path) => Some(path),
                    Source::Url(_) => None,
                })
                .collect();
            if paths.is_empty() {
                return Err(Error::failed("streams have no file to show"));
            }
            // gpui's test platform can't.
            #[cfg(not(test))]
            for path in &paths {
                cx.reveal_path(path);
            }
            #[cfg(test)]
            let _ = cx;
            Ok(json!(paths))
        },
    )
    .keywords(&["finder", "folder", "reveal", "file", "queue"])
    .returns("The paths of the files that it showed."),
    Spec::block_with(
        "block.playlist.copy",
        "Copy Playlist Paths and URLs",
        "Copy the path of each file and the URL of each stream in the block's playlist, one a \
         line.",
        &[Arg::optional(
            "numbers",
            Kind::Integers { min: 1 },
            "The places of the files, from 1. If it is not given, all of them are copied.",
        )],
        |args, block, _, cx| {
            let Picked { numbers } = args.read()?;
            let numbers = numbers.unwrap_or_else(|| (1..=block.playlist_len()).collect());
            let Some(sources) = block.playlist_files(&numbers) else {
                return Err(first_not_in_it(block, &numbers));
            };
            let lines: Vec<String> = sources.iter().map(Source::address).collect();
            let text = lines.join("\n");
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            Ok(json!(text))
        },
    )
    .keywords(&["clipboard", "path", "url", "link", "queue"])
    .returns("The text that it copied."),
    Spec::block_with(
        "block.playlist.save",
        "Save Playlist…",
        "Save the block's playlist, or the one file that it plays, as an M3U playlist file to open \
         later. A file on the same disk is kept by its path from the folder of the playlist file. \
         A stream is kept by its URL. With no path, Plays asks where to save it.",
        &[Arg::optional(
            "path",
            Kind::Text,
            "Where to save it, as the path of a `.m3u8` file. With none, you pick it in a dialog.",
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

/// The events for the playlist of a block.
pub const EVENTS: &[EventKind] = &[
    EventKind::block(
        "block.playlist.changed",
        "A block's playlist changed. A file in it played, or a file was moved, added or taken \
         out.",
        &[
            EventField::new(
                "items",
                "The files in the playlist, as block.playlist.ls lists them.",
            ),
            EventField::new(
                "playing",
                "The place of the file that plays now, from 1, or null.",
            ),
            EventField::new("next", "The place of the file that plays next, or null."),
        ],
    )
    .causes(&[
        "a file in it that plays on from the file before, or that is picked in the playlist \
         window",
        "a file that plays by Previous File or Next File, or by Play File Instead",
    ]),
    EventKind::block(
        "block.playlist.window.on",
        "A block's playlist window opened.",
        &[],
    ),
    EventKind::block(
        "block.playlist.window.off",
        "A block's playlist window closed, and the block stays open.",
        &[],
    )
    .causes(&["the window's own close button"]),
];

/// A place in a playlist.
const NUMBER: &[Arg] = &[Arg::required(
    "number",
    Kind::Integer { min: 1 },
    "The place of the file, from 1.",
)];

#[derive(Deserialize)]
struct Number {
    number: usize,
}

/// Places in a playlist.
const NUMBERS: &[Arg] = &[Arg::required(
    "numbers",
    Kind::Integers { min: 1 },
    "The places of the files, from 1.",
)];

#[derive(Deserialize)]
struct Numbers {
    numbers: Vec<usize>,
}

#[derive(Deserialize)]
struct Picked {
    numbers: Option<Vec<usize>>,
}

#[derive(Deserialize)]
struct Move {
    from: Vec<usize>,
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

/// The first of `numbers` not in `block`'s playlist as not found.
fn first_not_in_it(block: &Block, numbers: &[usize]) -> Error {
    let len = block.playlist_len();
    let outside = numbers.iter().find(|&&number| number == 0 || number > len);
    not_in_it(outside.copied().unwrap_or(len + 1))
}

/// How many of `numbers` are different.
fn distinct(numbers: &[usize]) -> usize {
    let mut numbers = numbers.to_vec();
    numbers.sort_unstable();
    numbers.dedup();
    numbers.len()
}

/// Open the playlist window of the block named, or the one keys go to, or
/// close it, as `switch` says.
fn turn_window(switch: Switch, target: &Target, cx: &mut App) -> Outcome {
    let (window, block) = target::block(target, cx)?;
    crate::block::turn_playlist_window(&block, window.into(), |open| switch.turn(open), cx);
    done()
}

/// Returns the playlist `rows` in the form that `block.playlist.ls` returns.
pub fn listed(rows: &[PlaylistRow]) -> Value {
    let items: Vec<Value> = rows.iter().map(item).collect();
    let playing = rows.iter().find(|row| row.current).map(|row| row.number);
    // After one taken out of it, its first.
    let next = playing.map_or(1, |number| number + 1);
    let next = (next <= rows.len()).then_some(next);
    json!({"items": items, "playing": playing, "next": next})
}

/// A file in a playlist, as `LISTED` says it.
fn item(row: &PlaylistRow) -> Value {
    let (file, url) = match &row.source {
        media::Source::File(path) => (Some(media::source::address(path)), None),
        media::Source::Url(_) => (None, Some(row.source.to_string())),
    };
    json!({
        "number": row.number,
        "title": row.source.name(),
        "file": file,
        "url": url,
    })
}

#[cfg(test)]
#[path = "tests/playlist.rs"]
mod tests;
