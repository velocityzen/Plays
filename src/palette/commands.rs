//! The commands the palette lists: each that can run on its window, as it
//! is now, with its keys; and those typing finds, best first, those run
//! lately going before others found as well.

use std::cmp::Reverse;

use serde_json::Value;

use super::COMMAND;
use super::lookup::Lookup;
use super::palette::Row;
use super::search::{self, Haystack};
use crate::api::commands::NAMESPACES;
use crate::api::{self, Spec, Target};
use crate::hotkeys;

/// What a command run lately counts for more, the latest most, as it
/// goes before others found as well.
const RECENT: i32 = 16;
const RECENT_STEP: i32 = 2;

/// A command it lists, as it was when the palette opened.
#[derive(Clone)]
pub struct Entry {
    pub spec: &'static Spec,
    /// What its namespace is called: Playback, Audio.
    pub group: &'static str,
    /// Its keys, as the menus show them.
    pub keys: Vec<String>,
    pub state: State,
}

impl Entry {
    fn haystack(&self) -> Haystack<'_> {
        Haystack {
            title: self.spec.title,
            group: self.group,
            keywords: self.spec.keywords,
        }
    }
}

/// What a command changes, as it is, shown with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    /// Nothing it can say.
    #[default]
    Nothing,
    /// It's on, as Loop can be: a check.
    On,
    /// What it's set to: an aspect ratio, an output.
    Is(String),
}

impl State {
    pub fn of(value: &Value) -> Self {
        match value {
            Value::Bool(true) => Self::On,
            Value::String(text) if !text.is_empty() => Self::Is(text.clone()),
            Value::Number(number) => Self::Is(number.to_string()),
            Value::Object(fields) => fields
                .get("name")
                .and_then(Value::as_str)
                .map_or(Self::Nothing, |name| Self::Is(name.to_owned())),
            _ => Self::Nothing,
        }
    }
}

/// `window`, for a command that acts on a window or what's in it;
/// nothing, for the app's and every block's.
pub fn aimed(spec: &Spec, window: &Target) -> Target {
    if spec.scope.takes_target() {
        window.clone()
    } else {
        Target::default()
    }
}

/// What a namespace is called.
pub fn group(spec: &Spec) -> &'static str {
    let namespace = spec.namespace();
    NAMESPACES
        .iter()
        .find(|(name, _)| *name == namespace)
        .map_or(namespace, |(_, title)| title)
}

/// Whether the palette lists `spec`: not one that only reads, or that
/// must be told what to act on, or the palette's own.
fn listed(spec: &Spec) -> bool {
    !spec.query && !spec.needs_target && spec.id != COMMAND
}

/// Keys as the menus show them.
pub fn shown_keys(keys: &[String]) -> Vec<String> {
    keys.iter().map(|key| hotkeys::display(key)).collect()
}

/// Every command that can run on `window` (a target naming one), as it is
/// now, with its keys.
pub fn entries(window: &Target, lookup: &mut dyn Lookup) -> Vec<Entry> {
    let mut entries = Vec::new();
    for spec in api::all().filter(|spec| listed(spec)) {
        let target = aimed(spec, window);
        if !lookup.can_run(spec.id, &target) {
            continue;
        }
        entries.push(Entry {
            spec,
            group: group(spec),
            keys: shown_keys(&lookup.keys(spec.id)),
            state: State::of(&lookup.state(spec.id, &target)),
        });
    }
    entries
}

/// The entries `query` finds, best first, with those run lately going
/// before others found as well; with nothing typed, those run lately
/// first, the latest first, then the rest as the commands are listed.
pub fn order(query: &str, entries: &[Entry], recents: &[String]) -> Vec<Row> {
    let mut found: Vec<(i32, Option<usize>, Row)> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let found = search::rank(query, &entry.haystack())?;
            let recent = recents.iter().position(|id| id == entry.spec.id);
            Some((
                found.score,
                recent,
                Row {
                    index,
                    at: found.at,
                },
            ))
        })
        .collect();
    if query.trim().is_empty() {
        found.sort_by_key(|(_, recent, row)| (recent.unwrap_or(usize::MAX), row.index));
    } else {
        found.sort_by_key(|(score, recent, row)| {
            let bonus = recent.map_or(0, |at| {
                RECENT - RECENT_STEP * i32::try_from(at).unwrap_or(i32::MAX / RECENT_STEP)
            });
            (Reverse(score + bonus.max(0)), row.index)
        });
    }
    found.into_iter().map(|(_, _, row)| row).collect()
}

#[cfg(test)]
#[path = "tests/commands.rs"]
mod tests;
