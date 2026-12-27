//! The places of "Go to…".
//!
//! One list has the windows, their blocks, the media files in the folder of
//! the focused block, and the recent files and streams. Each place has a
//! command that goes there:
//!
//! - A window or a block comes to the front.
//! - A file in the folder plays in the focused block, in place of the current
//!   file.
//! - A recent file or stream opens in the window.
//!
//! With ⌘, a file or stream is added to the window in a new block.

use serde_json::{Value, json};

use super::invocation;
use super::lookup::Lookup;
use super::palette::Row;
use super::search::{self, Haystack};
use crate::api::{Invocation, Target};
use crate::{files, recents};

/// The kind of a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Window,
    Block,
    /// A media file in the folder of the focused block.
    InFolder,
    /// A recent file or stream.
    Recent,
}

impl Kind {
    /// Returns the name of the kind, which each row shows and the search also
    /// covers.
    pub fn name(self) -> &'static str {
        match self {
            Self::Window => "Window",
            Self::Block => "Block",
            Self::InFolder => "In Folder",
            Self::Recent => "Recent",
        }
    }

    /// Returns the heading over the places of this kind.
    pub fn heading(self) -> &'static str {
        match self {
            Self::Window => "Windows",
            Self::Block => "Blocks",
            Self::InFolder => "In Folder",
            Self::Recent => "Recent",
        }
    }
}

/// A place, and the command that goes there.
#[derive(Clone, Debug)]
pub struct Place {
    pub kind: Kind,
    pub label: String,
    /// More information about the place.
    ///
    /// For a window, this is the number of its files. For a block, it is the
    /// window. For a recent file it is the folder, and for a recent stream the
    /// URL.
    pub detail: Option<String>,
    pub run: Invocation,
    /// Whether the user is already there. This is the current window, its
    /// focused block, or the file that this block plays.
    pub current: bool,
    /// The command for a pick with ⌘, for a file or a recent stream.
    ///
    /// It adds the file to this window, whatever the setting for several files
    /// says. `None` if ⌘ has no different effect.
    pub added: Option<Invocation>,
}

impl Place {
    fn new(kind: Kind, label: impl Into<String>, run: Invocation) -> Self {
        Self {
            kind,
            label: label.into(),
            detail: None,
            run,
            current: false,
            added: None,
        }
    }

    fn detail(mut self, detail: Option<String>) -> Self {
        self.detail = detail;
        self
    }

    fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    fn added(mut self, added: Invocation) -> Self {
        self.added = Some(added);
        self
    }
}

/// Returns all places that the user can go to from `window`.
///
/// The windows come first, then the blocks of each window, and then the files
/// in the folder of the focused block. The recent files are last, starting
/// with the latest. The files in the folder are missing until the app has read
/// the folder. `window` must name a window.
pub fn places(window: &Target, lookup: &mut dyn Lookup) -> Vec<Place> {
    let windows = lookup.query("window.ls", &Target::default());
    let windows = windows.as_array().map_or(&[][..], Vec::as_slice);
    let mut places = Vec::new();
    for listed in windows {
        let Some(id) = listed["id"].as_str() else {
            continue;
        };
        let here = window.window.as_deref() == Some(id);
        let blocks = listed["blocks"].as_u64().unwrap_or_default();
        let files = match blocks {
            0 => "Empty".to_owned(),
            1 => "1 file".to_owned(),
            n => format!("{n} files"),
        };
        places.push(
            Place::new(
                Kind::Window,
                window_name(listed),
                invocation("window.focus", Value::Null, named(id, None)),
            )
            .detail(Some(files))
            .current(here),
        );
    }
    for listed in windows {
        let Some(id) = listed["id"].as_str() else {
            continue;
        };
        let here = window.window.as_deref() == Some(id);
        // Which window a block is in, if there's more than one.
        let within = (windows.len() > 1).then(|| window_name(listed));
        let blocks = lookup.query("block.ls", &named(id, None));
        for block in blocks.as_array().into_iter().flatten() {
            let Some(block_id) = block["id"].as_str() else {
                continue;
            };
            let label = text(&block["label"])
                .or_else(|| text(&block["title"]))
                .unwrap_or("Untitled");
            places.push(
                Place::new(
                    Kind::Block,
                    label.to_owned(),
                    invocation("block.focus", Value::Null, named(id, Some(block_id))),
                )
                .detail(within.clone())
                .current(here && block["front"] == true),
            );
        }
    }
    places.extend(in_folder(window, lookup));
    places.extend(recent(window, lookup));
    places
}

/// The media files in `window`'s front block's folder, the one it plays
/// picked: each to play there instead, or, with ⌘, to add to `window`.
fn in_folder(window: &Target, lookup: &dyn Lookup) -> Vec<Place> {
    let (files, playing) = lookup.folder_files(window);
    files
        .into_iter()
        .map(|file| {
            let current = playing.as_ref() == Some(&file);
            let added = adding(&media::source::address(&file), window);
            Place::new(
                Kind::InFolder,
                files::name(&file),
                invocation(
                    "block.playback.play_file",
                    json!({"path": media::source::address(&file)}),
                    window.clone(),
                ),
            )
            .current(current)
            .added(added)
        })
        .collect()
}

/// The files and streams played lately, the latest first, each with where
/// it is (`recents::shown`), to open in `window`, or, with ⌘, to add to it.
fn recent(window: &Target, lookup: &mut dyn Lookup) -> Vec<Place> {
    let open = |args| invocation("app.open", args, window.clone());
    lookup
        .recent_files()
        .into_iter()
        .map(|file| {
            let (name, place) = recents::shown(&file);
            Place::new(Kind::Recent, name, open(json!({"urls": [file]})))
                .detail(place)
                .added(adding(&file, window))
        })
        .collect()
}

/// Opening the file `address` names in `window`, in a block of its own
/// beside those there, whatever Settings say opening several does and of
/// opening in a new window.
fn adding(address: &str, window: &Target) -> Invocation {
    invocation(
        "app.open",
        json!({"urls": [address], "several_files": "together", "new_window": false}),
        window.clone(),
    )
}

/// Returns the places that match `query`, starting with the best match.
///
/// The search covers the name, the kind and the detail of a place. An empty
/// query returns all places in their order.
pub fn order(query: &str, places: &[Place]) -> Vec<Row> {
    let mut found: Vec<(i32, Row)> = places
        .iter()
        .enumerate()
        .filter_map(|(index, place)| {
            let detail = place.detail.as_deref();
            let keywords: Vec<&str> = detail.into_iter().collect();
            let haystack = Haystack {
                title: &place.label,
                group: place.kind.name(),
                keywords: &keywords,
            };
            let found = search::rank(query, &haystack)?;
            Some((
                found.score,
                Row {
                    index,
                    offsets: found.offsets,
                },
            ))
        })
        .collect();
    if !query.trim().is_empty() {
        found.sort_by_key(|(score, row)| (std::cmp::Reverse(*score), row.index));
    }
    found.into_iter().map(|(_, row)| row).collect()
}

/// The target naming the window `window`, and its block `block`.
fn named(window: &str, block: Option<&str>) -> Target {
    Target {
        window: Some(window.to_owned()),
        block: block.map(str::to_owned),
    }
}

/// Returns the name of a window from its API description: its label, or else
/// "Window" and its number.
pub fn window_name(window: &Value) -> String {
    text(&window["label"]).map_or_else(
        || format!("Window {}", window["number"].as_u64().unwrap_or_default()),
        str::to_owned,
    )
}

/// Returns the string in `value`, or `None` if it is empty or not a string.
pub fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

#[cfg(test)]
#[path = "tests/places.rs"]
mod tests;
