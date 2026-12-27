//! The search in the Settings window.
//!
//! It finds the rows that contain every word of the query in the label, the
//! description or the choices. If the title of a card or the name of a pane
//! matches, all of its rows match. Upper and lower case are equal.

use super::form::Group;

/// The words typed, lowercased, that rows have to have.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Finder {
    words: Vec<String>,
}

impl Finder {
    pub(super) fn new(typed: &str) -> Self {
        Self {
            words: typed.split_whitespace().map(str::to_lowercase).collect(),
        }
    }

    /// Whether nothing's typed, which finds everything.
    pub(super) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The words left that aren't in `text`, for what's under it to have.
    pub(super) fn under(&self, text: &str) -> Self {
        let text = text.to_lowercase();
        Self {
            words: self
                .words
                .iter()
                .filter(|word| !text.contains(word.as_str()))
                .cloned()
                .collect(),
        }
    }

    /// Whether each word is in one of `texts`; with none left, whatever
    /// they are.
    pub(super) fn finds<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> bool {
        let texts: Vec<String> = texts.into_iter().map(str::to_lowercase).collect();
        self.words
            .iter()
            .all(|word| texts.iter().any(|text| text.contains(word.as_str())))
    }
}

/// A pane's `groups`, narrowed to the rows `finder` finds under its name:
/// all of a group whose heading has the words left, and of the others the
/// rows with them; none of those with no rows found.
pub(super) fn narrow(groups: Vec<Group>, finder: &Finder) -> Vec<Group> {
    groups
        .into_iter()
        .filter_map(|mut group| {
            let left = group
                .title
                .map_or_else(|| finder.clone(), |title| finder.under(title));
            group
                .rows
                .retain(|row| left.finds(row.text.iter().map(AsRef::as_ref)));
            (!group.rows.is_empty()).then_some(group)
        })
        .collect()
}

#[cfg(test)]
#[path = "tests/search.rs"]
mod tests;
