//! Finds the words in the text of a text field.
//!
//! The field uses them for the keys that move by a word, and for a double
//! click.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

/// Where the word before `offset` starts, or the one `offset` is in; the
/// start of `text` where there's none.
pub(super) fn word_before(text: &str, offset: usize) -> usize {
    (text.split_word_bound_indices())
        .take_while(|(at, _)| *at < offset)
        .filter(|(_, word)| is_word(word))
        .last()
        .map_or(0, |(at, _)| at)
}

/// Where the word after `offset` ends, or the one `offset` is in; the end
/// of `text` where there's none.
pub(super) fn word_after(text: &str, offset: usize) -> usize {
    (text.split_word_bound_indices())
        .map(|(at, word)| (at + word.len(), word))
        .find(|(end, word)| *end > offset && is_word(word))
        .map_or(text.len(), |(end, _)| end)
}

/// The word of `line` that `offset` is in, or the space or sign there; the
/// last one at its end.
pub(super) fn word_at(line: &str, offset: usize) -> Range<usize> {
    (line.split_word_bound_indices())
        .map(|(at, word)| at..at + word.len())
        .take_while(|word| word.start <= offset)
        .last()
        .unwrap_or(0..0)
}

/// Whether a part of a text is a word, not a space or a sign.
fn is_word(part: &str) -> bool {
    part.chars().any(|c| c.is_alphanumeric() || c == '_')
}

#[cfg(test)]
#[path = "tests/words_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/words.rs"]
mod tests;
