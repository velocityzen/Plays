//! The commands that the palette lists.
//!
//! The list has each command that can run in the window, with its keys and its
//! state. A search puts the best match first and prefers commands that ran
//! recently.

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

/// A command in the list, with its state from the time when the palette
/// opened.
#[derive(Clone)]
pub struct Entry {
    pub spec: &'static Spec,
    /// The title of the namespace of the command, such as "Playback".
    pub group: &'static str,
    /// The keys of the command, in the form that menus show.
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

/// The state of what a command changes, for its row.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    /// The command has no state to show.
    #[default]
    Nothing,
    /// The feature is on. The row shows a check mark.
    On,
    /// The current value, such as an aspect ratio or the name of an output.
    Is(String),
}

impl State {
    /// Converts the state that the API returns.
    ///
    /// `true` becomes [`On`](Self::On). A text, a number, or the field `name`
    /// of an object becomes [`Is`](Self::Is). Anything else becomes
    /// [`Nothing`](Self::Nothing).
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

/// Returns the target for `spec`: `window` if the command acts on a window or
/// on something in it, or else an empty target.
pub fn aimed(spec: &Spec, window: &Target) -> Target {
    if spec.scope.takes_target() {
        window.clone()
    } else {
        Target::default()
    }
}

/// Returns the title of the namespace of `spec`, such as "Playback".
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

/// Converts keys from the form of the settings to the form that menus show.
pub fn shown_keys(keys: &[String]) -> Vec<String> {
    keys.iter().map(|key| hotkeys::display(key)).collect()
}

/// Returns the commands that can run on `window`, with their current keys and
/// state.
///
/// `window` must name a window. Queries, the palette's own command, and
/// commands that need an explicit target are not included.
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

/// Returns the commands that match `query`, starting with the best match.
///
/// `recents` has the ids of the last commands, starting with the latest. These
/// rank higher than other commands with a similar match. For an empty query,
/// they come first, and the other commands follow in their normal order.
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
                    offsets: found.offsets,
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
