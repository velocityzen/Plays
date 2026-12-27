//! The content and the state of the palette, which `PaletteView` draws.
//!
//! The state has the list, the rows that match the search, and the selected
//! row. It also has the command that asks for its arguments, and the command
//! whose keys are being changed. A pick returns the next step ([`Pick`]),
//! which the view carries out.

use serde_json::{Map, Value};

use super::asking::{Ask, Question, order_choices};
use super::commands::{self, Entry, aimed, shown_keys};
use super::invocation;
use super::places::{self, Place};
use crate::api::{Invocation, Spec, Target};

/// The heading over the commands run lately.
const RECENT_HEADING: &str = "Recent";

/// The heading over a command's keys, while they change.
pub(super) const KEYS_HEADING: &str = "Choose a Key to Remove It";

/// What a palette lists.
#[derive(Clone)]
pub enum Listing {
    /// The commands (⇧⌘P). `recents` has the ids of the commands that ran last
    /// from the palette, starting with the latest.
    Commands {
        entries: Vec<Entry>,
        recents: Vec<String>,
    },
    /// The places of "Go to…" (⌘P): windows, blocks and files.
    Places(Vec<Place>),
}

impl Listing {
    /// What it lists that `query` finds, best first.
    fn order(&self, query: &str) -> Vec<Row> {
        match self {
            Self::Commands { entries, recents } => commands::order(query, entries, recents),
            Self::Places(places) => places::order(query, places),
        }
    }

    /// The heading what it lists at `index` goes under, with nothing
    /// typed: Recent, for a command run lately, else its group's; a
    /// place's kind's.
    fn heading(&self, index: usize) -> &'static str {
        match self {
            Self::Commands { entries, recents } => {
                let entry = &entries[index];
                if recents.iter().any(|id| id == entry.spec.id) {
                    RECENT_HEADING
                } else {
                    entry.group
                }
            }
            Self::Places(places) => places[index].kind.heading(),
        }
    }
}

/// A line of the list: a heading, or the index of a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    Heading(&'static str),
    Row(usize),
}

/// A row that matches the search.
///
/// `index` is the index of the command, the place or the choice in its own
/// list. `at` has the byte offsets of the matching letters in its name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub index: usize,
    pub offsets: Vec<usize>,
}

/// A picked command that still needs arguments, and the current question.
pub struct Asking {
    pub spec: &'static Spec,
    /// Those given so far.
    args: Map<String, Value>,
    /// Those asked for so far, given or not.
    asked: Vec<&'static str>,
    pub question: Question,
}

/// A command whose keys are being changed.
pub struct Changing {
    pub spec: &'static Spec,
    /// The current keys, in the form of the settings.
    pub keys: Vec<String>,
    /// The other command that had the last pressed key, or `None` if the key
    /// was free.
    pub note: Option<String>,
}

/// The next step after the user picked a row or confirmed a typed value.
pub enum Pick {
    /// There is nothing to do. No row is selected, or the typed value is not
    /// valid. In the second case, the palette shows the reason.
    Nothing,
    /// Run the command that goes to the picked place.
    Go(Invocation),
    /// Continue with the command `spec`: ask for its next argument, or run it.
    ///
    /// `args` are the arguments so far. `asked` has the names of the arguments
    /// that the palette already asked for, with or without a value.
    GoOn {
        spec: &'static Spec,
        args: Map<String, Value>,
        asked: Vec<&'static str>,
    },
    /// Remove this key from the command whose keys are being changed.
    Remove(String),
}

/// The state of an open palette.
pub struct Palette {
    /// The window it's over, which what it runs is aimed at.
    window: Target,
    pub(super) listing: Listing,
    /// What it lists now, best first.
    pub(super) rows: Vec<Row>,
    /// The rows, under their headings while nothing is typed.
    pub(super) lines: Vec<Line>,
    /// The row Return picks.
    pub(super) selected: usize,
    pub(super) asking: Option<Asking>,
    /// The command whose keys are changing, in place of the list.
    pub(super) changing: Option<Changing>,
    /// Why what's typed won't do; typing takes it away.
    pub(super) error: Option<String>,
}

impl Palette {
    /// Creates a palette with the content `listing`. Its commands act on
    /// `window`.
    pub fn new(window: Target, listing: Listing) -> Self {
        let rows = listing.order("");
        let mut palette = Self {
            window,
            listing,
            rows,
            lines: Vec::new(),
            selected: 0,
            asking: None,
            changing: None,
            error: None,
        };
        palette.lines = palette.lay_out("");
        palette
    }

    /// Returns the window that the palette is over.
    pub fn window(&self) -> &Target {
        &self.window
    }

    /// The rows, under a heading for each group while nothing is typed
    /// and nothing asked for.
    fn lay_out(&self, query: &str) -> Vec<Line> {
        let headed = query.trim().is_empty() && self.asking.is_none();
        let mut lines = Vec::with_capacity(self.rows.len());
        let mut under = None;
        for (at, row) in self.rows.iter().enumerate() {
            if headed {
                let heading = self.listing.heading(row.index);
                if under != Some(heading) {
                    lines.push(Line::Heading(heading));
                    under = Some(heading);
                }
            }
            lines.push(Line::Row(at));
        }
        lines
    }

    /// Returns `true` if the rows are in groups under headings.
    pub fn headed(&self) -> bool {
        matches!(self.lines.first(), Some(Line::Heading(_)))
    }

    /// Returns the index of the line to scroll to, so that `row` is visible.
    ///
    /// With `upward`, this is the heading if the row is the first one below
    /// it.
    pub fn line_of(&self, row: usize, upward: bool) -> usize {
        let line = self
            .lines
            .iter()
            .position(|line| *line == Line::Row(row))
            .unwrap_or(0);
        match line.checked_sub(1).map(|above| self.lines[above]) {
            Some(Line::Heading(_)) if upward => line - 1,
            _ => line,
        }
    }

    /// Removes the recent files from the list, and applies the search `query`
    /// again.
    ///
    /// Call this after the recent files are cleared. Returns the line to
    /// scroll to.
    pub fn forget_recent(&mut self, query: &str) -> usize {
        if let Listing::Places(listed) = &mut self.listing {
            listed.retain(|place| place.kind != places::Kind::Recent);
        }
        self.filter(query)
    }

    /// Lists what matches the search `query`, and returns the line to scroll
    /// to.
    ///
    /// The best match is selected. If the query is empty and the palette shows
    /// choices, the current choice is selected.
    pub fn filter(&mut self, query: &str) -> usize {
        self.error = None;
        self.rows = match &self.asking {
            None => self.listing.order(query),
            Some(asking) => match &asking.question.ask {
                Ask::Choose(choices) => order_choices(query, choices),
                Ask::Type(_) => Vec::new(),
            },
        };
        self.selected = 0;
        if query.trim().is_empty()
            && let Some(Asking {
                question:
                    Question {
                        ask: Ask::Choose(choices),
                        ..
                    },
                ..
            }) = &self.asking
            && let Some(at) = self.rows.iter().position(|row| choices[row.index].current)
        {
            self.selected = at;
        }
        self.lines = self.lay_out(query);
        self.line_of(self.selected, true)
    }

    /// Selects the previous row, and returns the line to scroll to. The last
    /// row follows the first one.
    pub fn select_previous(&mut self) -> usize {
        let row = self
            .selected
            .checked_sub(1)
            .unwrap_or(self.rows.len().saturating_sub(1));
        self.select(row)
    }

    /// Selects the next row, and returns the line to scroll to. The first row
    /// follows the last one.
    pub fn select_next(&mut self) -> usize {
        let next = self.selected + 1;
        self.select(if next < self.rows.len() { next } else { 0 })
    }

    /// Selects `row`, and returns the line to scroll to.
    pub fn select(&mut self, row: usize) -> usize {
        let upward = row < self.selected;
        self.selected = row;
        self.line_of(row, upward)
    }

    /// Selects the row under the pointer, and returns `true` if this changed
    /// the selection.
    pub fn point_at(&mut self, row: usize) -> bool {
        let moved = self.selected != row;
        self.selected = row;
        moved
    }

    /// Returns `true` if ⌘ has a different effect on the selected place
    /// ([`Place::added`]).
    ///
    /// This is the case for the files in the folder and for the recent files
    /// and streams.
    pub fn selected_has_add_command(&self) -> bool {
        self.selected_place()
            .is_some_and(|place| place.added.is_some())
    }

    /// Picks the selected row with ⌘. A file is added to this window, and any
    /// other row acts as in [`pick`](Self::pick).
    pub fn pick_added(&mut self, typed: &str) -> Pick {
        match self.selected_place().and_then(|place| place.added.clone()) {
            Some(added) => Pick::Go(added),
            None => self.pick(typed),
        }
    }

    /// The place picked, listing places.
    fn selected_place(&self) -> Option<&Place> {
        let Listing::Places(places) = &self.listing else {
            return None;
        };
        let row = self.rows.get(self.selected)?;
        places.get(row.index)
    }

    /// Returns the selected command.
    ///
    /// Returns `None` if the palette lists places, asks for an argument, or
    /// changes the keys of a command.
    pub fn selected_spec(&self) -> Option<&'static Spec> {
        let Listing::Commands { entries, .. } = &self.listing else {
            return None;
        };
        if self.asking.is_some() || self.changing.is_some() {
            return None;
        }
        let row = self.rows.get(self.selected)?;
        Some(entries[row.index].spec)
    }

    /// Returns `true` if the palette lists commands, and `false` if it lists
    /// places.
    pub fn lists_commands(&self) -> bool {
        matches!(self.listing, Listing::Commands { .. })
    }

    /// Picks the selected row or the value `typed`, and returns the next step.
    ///
    /// `typed` counts only if the palette asks for a typed argument. If the
    /// value is not valid, the palette keeps the reason to show it. If the
    /// keys of a command are being changed, the step removes the selected key.
    pub fn pick(&mut self, typed: &str) -> Pick {
        if let Some(changing) = &self.changing {
            return self
                .rows
                .get(self.selected)
                .and_then(|row| changing.keys.get(row.index))
                .cloned()
                .map_or(Pick::Nothing, Pick::Remove);
        }
        let Some(asking) = &self.asking else {
            return match &self.listing {
                Listing::Commands { .. } => {
                    self.selected_spec()
                        .map_or(Pick::Nothing, |spec| Pick::GoOn {
                            spec,
                            args: Map::new(),
                            asked: Vec::new(),
                        })
                }
                Listing::Places(places) => self
                    .rows
                    .get(self.selected)
                    .map_or(Pick::Nothing, |row| Pick::Go(places[row.index].run.clone())),
            };
        };
        let mut args = asking.args.clone();
        let mut asked = asking.asked.clone();
        asked.push(asking.question.arg);
        match &asking.question.ask {
            Ask::Choose(choices) => {
                let Some(row) = self.rows.get(self.selected) else {
                    return Pick::Nothing;
                };
                args.extend(choices[row.index].args.clone());
            }
            Ask::Type(read) => match read(typed) {
                Ok(value) => {
                    args.insert(asking.question.arg.to_owned(), value);
                }
                Err(why) => {
                    self.error = Some(why);
                    return Pick::Nothing;
                }
            },
        }
        Pick::GoOn {
            spec: asking.spec,
            args,
            asked,
        }
    }

    /// Starts to ask for an argument of `spec`.
    ///
    /// `args` are the arguments so far, and `asked` has the names of the
    /// arguments that the palette already asked for. Call
    /// [`filter`](Self::filter) after this to list the choices of the
    /// question.
    pub fn ask(
        &mut self,
        spec: &'static Spec,
        args: Map<String, Value>,
        asked: Vec<&'static str>,
        question: Question,
    ) {
        self.asking = Some(Asking {
            spec,
            args,
            asked,
            question,
        });
    }

    /// Returns the invocation of `spec` with `args`. It acts on the window of
    /// the palette if the command takes a target.
    pub fn invocation(&self, spec: &Spec, args: Map<String, Value>) -> Invocation {
        let args = if args.is_empty() {
            Value::Null
        } else {
            Value::Object(args)
        };
        invocation(spec.id, args, aimed(spec, &self.window))
    }

    /// Starts to change the keys of `spec`, and returns the line to scroll to.
    ///
    /// The list shows `keys`, the current keys of the command, and the first
    /// one is selected.
    pub fn start_changing(&mut self, spec: &'static Spec, keys: Vec<String>) -> usize {
        self.changing = Some(Changing {
            spec,
            keys,
            note: None,
        });
        self.error = None;
        self.list_keys(0)
    }

    /// The keys, under their heading, the one at `at` picked, or the
    /// last; the line to bring into view.
    fn list_keys(&mut self, at: usize) -> usize {
        let count = self
            .changing
            .as_ref()
            .map_or(0, |changing| changing.keys.len());
        self.rows = (0..count)
            .map(|index| Row {
                index,
                offsets: Vec::new(),
            })
            .collect();
        self.lines = if count == 0 {
            Vec::new()
        } else {
            std::iter::once(Line::Heading(KEYS_HEADING))
                .chain((0..count).map(Line::Row))
                .collect()
        };
        self.selected = at.min(count.saturating_sub(1));
        self.line_of(self.selected, true)
    }

    /// Updates the list after a key was added, and returns the line to scroll
    /// to.
    ///
    /// `keys` are the new keys of the command, with the added key at the end,
    /// which is now selected. `note` is the other command that had this key.
    pub fn keys_added(&mut self, keys: Vec<String>, note: Option<String>) -> usize {
        let Some(changing) = &mut self.changing else {
            return 0;
        };
        changing.keys = keys;
        changing.note = note;
        self.list_keys(usize::MAX)
    }

    /// Updates the list after the selected key was removed, and returns the
    /// line to scroll to.
    ///
    /// `keys` are the remaining keys. The key after the removed one is
    /// selected.
    pub fn key_removed(&mut self, keys: Vec<String>) -> usize {
        let Some(changing) = &mut self.changing else {
            return 0;
        };
        changing.keys = keys;
        changing.note = None;
        self.list_keys(self.selected)
    }

    /// Ends the change of keys, and lists the commands that match `query`
    /// again.
    ///
    /// `keys` returns the current keys of a command. The command whose keys
    /// changed is selected. Returns the line to scroll to, or `None` if no
    /// keys were being changed.
    pub fn stop_changing(
        &mut self,
        keys: impl Fn(&str) -> Vec<String>,
        query: &str,
    ) -> Option<usize> {
        let changing = self.changing.take()?;
        if let Listing::Commands { entries, .. } = &mut self.listing {
            for entry in entries.iter_mut() {
                entry.keys = shown_keys(&keys(entry.spec.id));
            }
        }
        let mut line = self.filter(query);
        if let Listing::Commands { entries, .. } = &self.listing
            && let Some(at) = self
                .rows
                .iter()
                .position(|row| entries[row.index].spec.id == changing.spec.id)
        {
            self.selected = at;
            line = self.line_of(at, true);
        }
        Some(line)
    }
}

#[cfg(test)]
impl Palette {
    /// Returns what the palette lists, in order.
    ///
    /// This is the ids of commands, or the names of places or choices. If keys
    /// are being changed, it is the keys, in the form of the settings.
    pub fn listed(&self) -> Vec<String> {
        if let Some(changing) = &self.changing {
            return self
                .rows
                .iter()
                .map(|row| changing.keys[row.index].clone())
                .collect();
        }
        self.rows
            .iter()
            .map(|row| match (&self.asking, &self.listing) {
                (None, Listing::Commands { entries, .. }) => entries[row.index].spec.id.to_owned(),
                (None, Listing::Places(places)) => places[row.index].label.clone(),
                (Some(asking), _) => match &asking.question.ask {
                    Ask::Choose(choices) => choices[row.index].label.clone(),
                    Ask::Type(_) => String::new(),
                },
            })
            .collect()
    }

    /// Returns each heading with what is below it, in the form of
    /// [`listed`](Self::listed). Without headings, everything is under an
    /// empty heading.
    pub fn sections(&self) -> Vec<(String, Vec<String>)> {
        let listed = self.listed();
        let mut sections: Vec<(String, Vec<String>)> = Vec::new();
        for line in &self.lines {
            match *line {
                Line::Heading(heading) => sections.push((heading.to_owned(), Vec::new())),
                Line::Row(row) => match sections.last_mut() {
                    Some((_, under)) => under.push(listed[row].clone()),
                    None => sections.push((String::new(), vec![listed[row].clone()])),
                },
            }
        }
        sections
    }

    /// Returns the selected row, in the form of [`listed`](Self::listed).
    pub fn picked(&self) -> Option<String> {
        self.listed().into_iter().nth(self.selected)
    }

    /// Returns the id of the command and the name of the argument that the
    /// palette asks for.
    pub fn asking(&self) -> Option<(&'static str, &'static str)> {
        self.asking
            .as_ref()
            .map(|asking| (asking.spec.id, asking.question.arg))
    }

    /// Returns the state of `command` from the time when the palette opened.
    pub fn state(&self, command: &str) -> Option<commands::State> {
        let Listing::Commands { entries, .. } = &self.listing else {
            return None;
        };
        entries
            .iter()
            .find(|entry| entry.spec.id == command)
            .map(|entry| entry.state.clone())
    }

    /// Returns the names of the current choices or places.
    pub fn current(&self) -> Vec<String> {
        match (
            self.asking.as_ref().map(|asking| &asking.question.ask),
            &self.listing,
        ) {
            (Some(Ask::Choose(choices)), _) => choices
                .iter()
                .filter(|choice| choice.current)
                .map(|choice| choice.label.clone())
                .collect(),
            (None, Listing::Places(places)) => places
                .iter()
                .filter(|place| place.current)
                .map(|place| place.label.clone())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Returns the kind and the name of each listed place.
    #[cfg(test)]
    pub fn places_listed(&self) -> Vec<(places::Kind, String)> {
        let Listing::Places(places) = &self.listing else {
            return Vec::new();
        };
        self.rows
            .iter()
            .map(|row| {
                let place = &places[row.index];
                (place.kind, place.label.clone())
            })
            .collect()
    }

    /// Returns the kind, the name and the detail of the selected place.
    #[cfg(test)]
    pub fn picked_place(&self) -> Option<(places::Kind, String, Option<String>)> {
        let Listing::Places(places) = &self.listing else {
            return None;
        };
        let place = &places[self.rows.get(self.selected)?.index];
        Some((place.kind, place.label.clone(), place.detail.clone()))
    }

    /// Returns the id of the command whose keys are being changed.
    pub fn changing(&self) -> Option<&'static str> {
        self.changing.as_ref().map(|changing| changing.spec.id)
    }

    /// Returns the reason that the typed value is not valid.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

#[cfg(test)]
#[path = "tests/palette.rs"]
mod tests;
