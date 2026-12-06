//! The languages Audio and Subtitles prefer, first first, and how they
//! change: a language moved to another's place, taken off, or added last
//! from those a search finds.

use crate::media::tracks::{languages, same_language};
use crate::settings::Settings;
use crate::settings::fields::{Field, setting};

/// Which list of languages: one pane's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Audio,
    Subtitles,
}

impl List {
    /// The setting it is.
    pub fn field(self) -> &'static Field {
        match self {
            Self::Audio => &setting::LANGUAGES_AUDIO,
            Self::Subtitles => &setting::LANGUAGES_SUBTITLES,
        }
    }

    /// What its buttons and menu are tagged with.
    pub fn id(self) -> &'static str {
        match self {
            Self::Audio => "audio-languages",
            Self::Subtitles => "subtitle-languages",
        }
    }

    /// The languages it has, first first.
    pub fn of(self, settings: &Settings) -> &[String] {
        match self {
            Self::Audio => &settings.languages.audio,
            Self::Subtitles => &settings.languages.subtitles,
        }
    }

    /// What the first row says, and its hint.
    pub fn says(self) -> (&'static str, &'static str) {
        match self {
            Self::Audio => (
                "Play audio in",
                "The first of these a file has, else its own.",
            ),
            Self::Subtitles => (
                "Show subtitles in",
                "The first of these a file has, else those beside it or its own.",
            ),
        }
    }
}

/// `chosen` with the language at `at` moved to `to`.
pub fn moved(chosen: &[String], at: usize, to: usize) -> Vec<String> {
    let mut languages = chosen.to_vec();
    let language = languages.remove(at);
    languages.insert(to, language);
    languages
}

/// `chosen` with the language at `at` one up, the first staying first.
pub fn up(chosen: &[String], at: usize) -> Vec<String> {
    moved(chosen, at, at.saturating_sub(1))
}

/// `chosen` with the language at `at` one down, the last staying last.
pub fn down(chosen: &[String], at: usize) -> Vec<String> {
    moved(chosen, at, (at + 1).min(chosen.len() - 1))
}

/// `chosen` without the language at `at`.
pub fn removed(chosen: &[String], at: usize) -> Vec<String> {
    chosen
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != at)
        .map(|(_, code)| code.clone())
        .collect()
}

/// `chosen` with `code` last.
pub fn added(chosen: &[String], code: &str) -> Vec<String> {
    let mut added = chosen.to_vec();
    added.push(code.to_owned());
    added
}

/// The languages not in `chosen` that `query` finds, A to Z, as their
/// codes and names: first those whose name starts with it or that it's a
/// code of, then those with it elsewhere in their name or starting their
/// code. Every one, for nothing typed.
pub fn offered(chosen: &[String], query: &str) -> Vec<(&'static str, &'static str)> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<_> = languages()
        .into_iter()
        .filter(|(code, _)| !chosen.iter().any(|c| c == code))
        .filter_map(|(code, name)| {
            if query.is_empty() {
                return Some((true, (code, name)));
            }
            let lower = name.to_lowercase();
            let first = lower.starts_with(&query) || same_language(code, &query);
            (first || lower.contains(&query) || code.starts_with(&query))
                .then_some((first, (code, name)))
        })
        .collect();
    // Stable, so each part stays A to Z.
    found.sort_by_key(|&(first, _)| !first);
    found.into_iter().map(|(_, language)| language).collect()
}

#[cfg(test)]
#[path = "tests/languages.rs"]
mod tests;
