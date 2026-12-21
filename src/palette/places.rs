//! Go to…: the places the palette goes to, one list of the windows, the
//! blocks in them, the media files in the front block's folder and the files
//! played lately. Each runs a command: Go to Window or Go to Block, Play
//! File Instead in the front block, or Open Paths or URLs in the window; a
//! file, with ⌘, Open Paths or URLs adding it to the window.

use serde_json::{Value, json};

use super::invocation;
use super::lookup::Lookup;
use super::palette::Row;
use super::search::{self, Haystack};
use crate::api::{Invocation, Target};
use crate::files;

/// What a place is, which its row says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Window,
    Block,
    /// A media file in the front block's folder.
    InFolder,
    /// A file played lately.
    Recent,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Window => "Window",
            Self::Block => "Block",
            Self::InFolder => "In Folder",
            Self::Recent => "Recent",
        }
    }

    /// What the heading over those of its kind says.
    pub fn heading(self) -> &'static str {
        match self {
            Self::Window => "Windows",
            Self::Block => "Blocks",
            Self::InFolder => "In Folder",
            Self::Recent => "Recent",
        }
    }
}

/// A place to go to, and the command that goes there.
#[derive(Clone, Debug)]
pub struct Place {
    pub kind: Kind,
    pub label: String,
    /// Where it is: a block's window, a recent file's folder.
    pub detail: Option<String>,
    pub run: Invocation,
    /// Where it is already: this window, its block in front, the file it
    /// plays.
    pub current: bool,
    /// What ⌘ runs instead, picking it with Return or a click: a file, in
    /// the folder or played lately, added to this window, whatever Settings
    /// say opening several does.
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

/// Everywhere to go from `window` (a target naming one): the windows, in
/// their order, the blocks in each, the media files in its front block's
/// folder, once it has been looked through, and the files played lately,
/// the latest first.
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

/// The files played lately, the latest first, each with its folder, to
/// open in `window`, or, with ⌘, to add to it.
fn recent(window: &Target, lookup: &mut dyn Lookup) -> Vec<Place> {
    let open = |args| invocation("app.open", args, window.clone());
    lookup
        .recent_files()
        .into_iter()
        .map(|file| {
            let path = media::source::addressed(&file);
            let path = path.as_path();
            let folder = path.parent().map(files::shown);
            Place::new(
                Kind::Recent,
                files::name(path),
                open(json!({"urls": [file]})),
            )
            .detail(folder)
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

/// The places `query` finds, by their names, kinds or where they are,
/// best first; with nothing typed, all of them, in their order.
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
                    at: found.at,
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

/// What a window is called: its label, or its number.
pub fn window_name(window: &Value) -> String {
    text(&window["label"]).map_or_else(
        || format!("Window {}", window["number"].as_u64().unwrap_or_default()),
        str::to_owned,
    )
}

pub fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

#[cfg(test)]
#[path = "tests/places.rs"]
mod tests;
