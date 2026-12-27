//! The lists of preferred languages on the Audio and Subtitles panes, and the
//! functions that change them. The most preferred language is first.

use crate::settings::Settings;
use crate::settings::fields::{Field, setting};
use media::tracks::{languages, same_language};

/// One of the two lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Audio,
    Subtitles,
}

impl List {
    /// Returns the setting that stores the list.
    pub fn field(self) -> &'static Field {
        match self {
            Self::Audio => &setting::LANGUAGES_AUDIO,
            Self::Subtitles => &setting::LANGUAGES_SUBTITLES,
        }
    }

    /// Returns the id for the buttons and the menu.
    pub fn id(self) -> &'static str {
        match self {
            Self::Audio => "audio-languages",
            Self::Subtitles => "subtitle-languages",
        }
    }

    /// Returns the languages in the list.
    pub fn of(self, settings: &Settings) -> &[String] {
        match self {
            Self::Audio => &settings.languages.audio,
            Self::Subtitles => &settings.languages.subtitles,
        }
    }

    /// Returns the description in the first row.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Audio => "The first of these a file has, else its own",
            Self::Subtitles => "The first of these a file has, else those beside it or its own",
        }
    }
}

/// Returns `chosen` with the language at the index `at` moved to the index
/// `to`.
pub fn moved(chosen: &[String], at: usize, to: usize) -> Vec<String> {
    let mut languages = chosen.to_vec();
    let language = languages.remove(at);
    languages.insert(to, language);
    languages
}

/// Returns `chosen` with the language at the index `at` one place higher. The
/// first language stays first.
pub fn up(chosen: &[String], at: usize) -> Vec<String> {
    moved(chosen, at, at.saturating_sub(1))
}

/// Returns `chosen` with the language at the index `at` one place lower. The
/// last language stays last.
pub fn down(chosen: &[String], at: usize) -> Vec<String> {
    moved(chosen, at, (at + 1).min(chosen.len() - 1))
}

/// Returns `chosen` without the language at the index `at`.
pub fn removed(chosen: &[String], at: usize) -> Vec<String> {
    chosen
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != at)
        .map(|(_, code)| code.clone())
        .collect()
}

/// Returns `chosen` with the language `code` at the end.
pub fn added(chosen: &[String], code: &str) -> Vec<String> {
    let mut added = chosen.to_vec();
    added.push(code.to_owned());
    added
}

/// Returns the codes and names of the languages that match `query` and are not
/// in `chosen`.
///
/// Languages with a name that starts with `query`, or with exactly this code,
/// come first. Each part of the list is in alphabetical order. An empty query
/// matches all languages.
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
