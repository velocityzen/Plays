//! What the palette shows and where it is, drawn by `PaletteView`: what
//! it lists, the rows what's typed finds under their headings, the row
//! picked, the command asking for its arguments, and the keys of the one
//! whose shortcut is changing. Picking comes to what to do next (`Pick`),
//! which the view does.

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
    /// Commands (⇧⌘P), those run from it lately first.
    Commands {
        entries: Vec<Entry>,
        recents: Vec<String>,
    },
    /// Places to go to (Go to…, ⌘P): windows, blocks and files.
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

/// A line of the list: a heading, or a row by its place among those
/// listed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    Heading(&'static str),
    Row(usize),
}

/// A row: an entry, a place or a choice, by its place among them, and
/// where the letters typed are in its name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub index: usize,
    pub at: Vec<usize>,
}

/// The command picked, while asking for its arguments.
pub struct Asking {
    pub spec: &'static Spec,
    /// Those given so far.
    args: Map<String, Value>,
    /// Those asked for so far, given or not.
    asked: Vec<&'static str>,
    pub question: Question,
}

/// The command whose keys are changing, and what it has.
pub struct Changing {
    pub spec: &'static Spec,
    /// Its keys now, as saved.
    pub keys: Vec<String>,
    /// Whose the key pressed last was, if another command's.
    pub note: Option<String>,
}

/// What picking a row, or what's typed, comes to.
pub enum Pick {
    /// Nothing more: there's no row, or what's typed won't do, which the
    /// palette says.
    Nothing,
    /// Go to the place picked, running its command.
    Go(Invocation),
    /// Go on with `spec`, given `args`, those in `asked` asked for: ask
    /// for what it takes next, or run it.
    GoOn {
        spec: &'static Spec,
        args: Map<String, Value>,
        asked: Vec<&'static str>,
    },
    /// Take this key from the command's keys.
    Remove(String),
}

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
    /// A palette listing `listing`, whose commands act on `window`.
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

    /// The window it's over.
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

    /// Whether its rows are under headings.
    pub fn headed(&self) -> bool {
        matches!(self.lines.first(), Some(Line::Heading(_)))
    }

    /// The line to scroll into view for the row `row`: the heading over
    /// it, when it's the first under one and the list goes up.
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

    /// Forget the files played lately that it lists, as they've been
    /// cleared, and list what `query` finds of the rest; the line to bring
    /// into view.
    pub fn forget_recent(&mut self, query: &str) -> usize {
        if let Listing::Places(listed) = &mut self.listing {
            listed.retain(|place| place.kind != places::Kind::Recent);
        }
        self.filter(query)
    }

    /// List what `query` finds, the best picked, or with nothing typed
    /// the choice that's picked now; the line to bring into view.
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

    /// Pick the row before, or from the first the last; the line to
    /// bring into view.
    pub fn select_previous(&mut self) -> usize {
        let row = self
            .selected
            .checked_sub(1)
            .unwrap_or(self.rows.len().saturating_sub(1));
        self.select(row)
    }

    /// Pick the row after, or from the last the first; the line to bring
    /// into view.
    pub fn select_next(&mut self) -> usize {
        let next = self.selected + 1;
        self.select(if next < self.rows.len() { next } else { 0 })
    }

    /// Pick `row`; the line to bring into view.
    pub fn select(&mut self, row: usize) -> usize {
        let upward = row < self.selected;
        self.selected = row;
        self.line_of(row, upward)
    }

    /// Pick the row pointed at; whether it wasn't picked already.
    pub fn point_at(&mut self, row: usize) -> bool {
        let moved = self.selected != row;
        self.selected = row;
        moved
    }

    /// The command of the row picked, while commands are listed.
    /// Whether the place picked is one ⌘ picks otherwise (`Place::added`):
    /// a file, in the folder or played lately.
    pub fn selected_adds(&self) -> bool {
        self.selected_place()
            .is_some_and(|place| place.added.is_some())
    }

    /// As `pick`, but ⌘'s: a file picked is added to this window.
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

    /// Whether it lists commands, not places.
    pub fn lists_commands(&self) -> bool {
        matches!(self.listing, Listing::Commands { .. })
    }

    /// Take the row picked, or `typed`, while asking for that: go on with
    /// the command, or go to the place; the key picked, while keys are
    /// changing.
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

    /// Ask `question` before running `spec`, given `args`, those in
    /// `asked` asked for; list its choices once `filter` is told what's
    /// typed.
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

    /// Running `spec` with `args` from the palette, aimed at its window if
    /// it acts on one.
    pub fn invocation(&self, spec: &Spec, args: Map<String, Value>) -> Invocation {
        let args = if args.is_empty() {
            Value::Null
        } else {
            Value::Object(args)
        };
        invocation(spec.id, args, aimed(spec, &self.window))
    }

    /// List `spec`'s keys, `keys`, in place of the commands, the first
    /// picked; the line to bring into view.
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
                at: Vec::new(),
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

    /// The command's keys are `keys`, one pressed added last, which was
    /// `note`'s; it's picked. The line to bring into view.
    pub fn keys_added(&mut self, keys: Vec<String>, note: Option<String>) -> usize {
        let Some(changing) = &mut self.changing else {
            return 0;
        };
        changing.keys = keys;
        changing.note = note;
        self.list_keys(usize::MAX)
    }

    /// The command's keys are `keys`, the one picked taken away; the one
    /// after it is picked. The line to bring into view.
    pub fn key_removed(&mut self, keys: Vec<String>) -> usize {
        let Some(changing) = &mut self.changing else {
            return 0;
        };
        changing.keys = keys;
        changing.note = None;
        self.list_keys(self.selected)
    }

    /// Back to what `query` finds of the commands, each with its keys as
    /// `keys` says they are now, the one whose keys changed picked; the
    /// line to bring into view. `None` if they weren't changing.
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
    /// What it lists, in order: the commands' ids, or the places' or
    /// choices' names.
    /// While keys are changing, the keys, as saved.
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

    /// Each heading and what it lists under it, as `listed` names them;
    /// with no headings, all of it under "".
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

    /// The row Return picks, as `listed` names it.
    pub fn picked(&self) -> Option<String> {
        self.listed().into_iter().nth(self.selected)
    }

    /// The command and the argument asked for, while asking.
    pub fn asking(&self) -> Option<(&'static str, &'static str)> {
        self.asking
            .as_ref()
            .map(|asking| (asking.spec.id, asking.question.arg))
    }

    /// What `command` changes, as it was when the palette opened.
    pub fn state(&self, command: &str) -> Option<commands::State> {
        let Listing::Commands { entries, .. } = &self.listing else {
            return None;
        };
        entries
            .iter()
            .find(|entry| entry.spec.id == command)
            .map(|entry| entry.state.clone())
    }

    /// The choices, or places, that are what's picked now, or where it
    /// is.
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

    /// What it lists, while places are: each one's kind and name.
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

    /// The place picked, as `places_listed` names it, and where it is.
    #[cfg(test)]
    pub fn picked_place(&self) -> Option<(places::Kind, String, Option<String>)> {
        let Listing::Places(places) = &self.listing else {
            return None;
        };
        let place = &places[self.rows.get(self.selected)?.index];
        Some((place.kind, place.label.clone(), place.detail.clone()))
    }

    /// The command whose keys are changing.
    pub fn changing(&self) -> Option<&'static str> {
        self.changing.as_ref().map(|changing| changing.spec.id)
    }

    /// Why what's typed won't do.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

#[cfg(test)]
#[path = "tests/palette.rs"]
mod tests;
