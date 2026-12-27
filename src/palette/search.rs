//! The search of the palette.
//!
//! Each typed word is matched separately, against the title, the group and the
//! keywords of a command, or against the name of a choice. The letters of the
//! word must occur in the same order, but not side by side.
//!
//! A letter counts more at the start of a word or directly after the previous
//! match. The query `tl` therefore finds "Toggle Loop" before "Subtitles
//! Later". A match in the title counts more than a match elsewhere.

/// A letter found.
const LETTER: i32 = 1;
/// A letter that starts a word.
const WORD_START: i32 = 8;
/// A letter right after the one found before: more than one starting a
/// word, so `vol` finds Volume before Video Overlay Lock.
const NEXT: i32 = 10;
/// Taken off for each letter before the first found, up to `EARLY`.
const LATE: i32 = 1;
const EARLY: i32 = 6;
/// What a word found in a title counts for more than one found elsewhere.
const TITLE: i32 = 10;

/// The matching letters in a text, and the score of the match. A higher score
/// is better.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub score: i32,
    /// The byte offset of each matching letter in the text, in ascending
    /// order.
    pub offsets: Vec<usize>,
}

/// Finds the letters of `query` in `text`, in the same order.
///
/// The search ignores case and the spaces in `query`. If there are several
/// ways to match, the one with the best score counts. Returns `None` if a
/// letter is missing. An empty query matches everything with a score of 0.
pub fn find(query: &str, text: &str) -> Option<Found> {
    let query: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if query.is_empty() {
        return Some(Found::default());
    }
    let letters = letters(text);
    if query.len() > letters.len() {
        return None;
    }
    // best[i][j]: the score of `query[..=i]` found with `query[i]` at
    // `letters[j]`, and where `query[i - 1]` was.
    let mut best: Vec<Vec<Option<(i32, usize)>>> = vec![vec![None; letters.len()]; query.len()];
    for (j, letter) in letters.iter().enumerate() {
        if letter.char == query[0] {
            let late = LATE * i32::try_from(j).unwrap_or(i32::MAX).min(EARLY);
            best[0][j] = Some((LETTER + letter.start_bonus() - late, 0));
        }
    }
    for i in 1..query.len() {
        // The best of `best[i - 1][..j - 1]`, as `j` goes on: a letter
        // found before, but not right before.
        let mut before: Option<(i32, usize)> = None;
        for j in 1..letters.len() {
            if j >= 2
                && let Some((score, _)) = best[i - 1][j - 2]
                && before.is_none_or(|(most, _)| score > most)
            {
                before = Some((score, j - 2));
            }
            if letters[j].char != query[i] {
                continue;
            }
            let next = best[i - 1][j - 1].map(|(score, _)| (score + LETTER + NEXT, j - 1));
            let apart = before.map(|(score, k)| (score + LETTER + letters[j].start_bonus(), k));
            best[i][j] = match (next, apart) {
                (Some(next), Some(apart)) if apart.0 > next.0 => Some(apart),
                (Some(next), _) => Some(next),
                (None, apart) => apart,
            };
        }
    }
    let last = query.len() - 1;
    let (mut j, (score, _)) = best[last]
        .iter()
        .enumerate()
        .filter_map(|(j, found)| found.map(|found| (j, found)))
        .max_by_key(|&(j, (score, _))| (score, std::cmp::Reverse(j)))?;
    let mut at = vec![0; query.len()];
    for i in (0..query.len()).rev() {
        at[i] = letters[j].offset;
        if let Some((_, k)) = best[i][j] {
            j = k;
        }
    }
    Some(Found { score, offsets: at })
}

/// A letter of a text, lowercased, where it is, and whether it starts a
/// word.
struct Letter {
    char: char,
    offset: usize,
    starts_word: bool,
}

impl Letter {
    fn start_bonus(&self) -> i32 {
        if self.starts_word { WORD_START } else { 0 }
    }
}

fn letters(text: &str) -> Vec<Letter> {
    let mut letters = Vec::with_capacity(text.len());
    let mut previous: Option<char> = None;
    for (offset, char) in text.char_indices() {
        let starts_word = match previous {
            None => true,
            Some(previous) => {
                !previous.is_alphanumeric()
                    || previous.is_lowercase() && char.is_uppercase()
                    || previous.is_alphabetic() != char.is_alphabetic()
            }
        };
        previous = Some(char);
        // A letter that lowercases to more than one keeps the first, so
        // offsets stay one for each.
        let char = char.to_lowercase().next().unwrap_or(char);
        letters.push(Letter {
            char,
            offset,
            starts_word,
        });
    }
    letters
}

/// The texts of a command that the search covers.
pub struct Haystack<'a> {
    pub title: &'a str,
    /// The title of the namespace of the command, such as "Playback".
    pub group: &'a str,
    pub keywords: &'a [&'a str],
}

/// Returns how well a command matches `query`, with the matching letters of
/// its title.
///
/// Each word of `query` counts where it matches best: in the title, the group
/// or a keyword. Returns `None` if a word matches none of them.
pub fn rank(query: &str, haystack: &Haystack) -> Option<Found> {
    let mut found = Found::default();
    for word in query.split_whitespace() {
        let in_title = find(word, haystack.title).map(|mut title| {
            title.score += TITLE;
            title
        });
        let elsewhere = std::iter::once(haystack.group)
            .chain(haystack.keywords.iter().copied())
            .filter_map(|text| find(word, text))
            .map(|found| found.score)
            .max();
        let title = match (in_title, elsewhere) {
            (Some(title), None) => title,
            (Some(title), Some(score)) if title.score >= score => title,
            (_, Some(score)) => {
                found.score += score;
                continue;
            }
            (None, None) => return None,
        };
        found.score += title.score;
        found.offsets.extend(title.offsets);
    }
    found.offsets.sort_unstable();
    found.offsets.dedup();
    Some(found)
}

#[cfg(test)]
#[path = "tests/search.rs"]
mod tests;
