//! The chapters of a file.
//!
//! The functions find the chapter at a position, and the chapter that a jump
//! forward or back goes to. [`Chapters`] also knows which chapters are an
//! intro or credits, so that the player can skip them.

use std::ops::Deref;
use std::sync::Arc;

/// How near its start a time counts as in a chapter, for a seek that lands
/// a hair before it.
const AT_START: f64 = 0.01;

/// A named section of a file, on the playback timeline.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Chapter {
    /// The start in seconds.
    pub start: f64,
    /// The end in seconds.
    pub end: f64,
    /// The title, or `None` if the file gives none.
    pub title: Option<String>,
}

impl Chapter {
    /// Returns the title, or a name such as "Chapter 2" if there is no title.
    ///
    /// `index` is the position of the chapter in the file, starting at 0.
    pub fn name(&self, index: usize) -> String {
        self.title
            .clone()
            .unwrap_or_else(|| format!("Chapter {}", index + 1))
    }
}

/// A part of a show that can be skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The opening titles of a show.
    Intro,
    /// The credits at the end.
    Credits,
}

/// The chapters of a file in order, with the parts that can be skipped.
///
/// Create it from a `Vec<Chapter>`, and use it as a slice of [`Chapter`]. The
/// parts are found once, when the value is created, so [`skip`](Self::skip) is
/// fast enough to call for every frame. Clones share their data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chapters {
    all: Arc<[Chapter]>,
    skipped: Arc<[Skipped]>,
}

/// A chapter that's skipped.
#[derive(Clone, Debug, PartialEq)]
struct Skipped {
    /// Its place among them.
    chapter: usize,
    part: Part,
    /// Where it's skipped to: its end, or that of the last chapter right
    /// after it of the same part, as an opening in two.
    to: f64,
}

impl From<Vec<Chapter>> for Chapters {
    fn from(all: Vec<Chapter>) -> Self {
        let mut skipped: Vec<Skipped> = Vec::new();
        // From the last, whose end the ones before it are skipped to.
        for (index, chapter) in all.iter().enumerate().rev() {
            let Some(part) = chapter.part() else {
                continue;
            };
            let to = match skipped.last() {
                Some(after) if after.chapter == index + 1 && after.part == part => after.to,
                _ => chapter.end,
            };
            skipped.push(Skipped {
                chapter: index,
                part,
                to,
            });
        }
        Self {
            all: all.into(),
            skipped: skipped.into(),
        }
    }
}

impl Deref for Chapters {
    type Target = [Chapter];

    fn deref(&self) -> &[Chapter] {
        &self.all
    }
}

impl Chapters {
    /// Returns the part that contains `time`, and the time in seconds where it
    /// ends.
    ///
    /// Chapters of the same part that directly follow each other are skipped
    /// together. Returns `None` if `time` is not in an intro or credits.
    pub fn skip(&self, time: f64) -> Option<(Part, f64)> {
        let index = at(self, time)?;
        let skipped = self.skipped.iter().find(|part| part.chapter == index)?;
        Some((skipped.part, skipped.to))
    }
}

// For tests: how many titles were read for the part they name.
#[cfg(test)]
thread_local! {
    static TITLES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Chapter {
    /// Returns the part that the title names, or `None` if it names no such
    /// part.
    ///
    /// Titles such as "Intro", "Opening", "OP" and "Opening Credits" name an
    /// intro. Titles such as "Credits", "End Credits", "Ending", "ED" and
    /// "Outro" name the credits. The case and a number at the end are ignored.
    pub fn part(&self) -> Option<Part> {
        #[cfg(test)]
        TITLES_READ.with(|read| read.set(read.get() + 1));
        let title = self.title.as_deref()?.to_lowercase();
        let words: Vec<&str> = title
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        let name = words.join(" ");
        // "OP2", "Opening 2".
        let name = name
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end();
        match name {
            "intro" | "opening" | "op" | "opening credits" | "opening titles" | "opening theme"
            | "title sequence" => Some(Part::Intro),
            "credits" | "end credits" | "ending credits" | "closing credits" | "end titles"
            | "ending" | "ending theme" | "ed" | "outro" => Some(Part::Credits),
            _ => None,
        }
    }
}

/// Returns the index of the last chapter that starts at or before `time`, in
/// seconds.
///
/// A time that is up to 0.01 seconds before a chapter already counts as in it.
/// Returns `None` before the first chapter.
pub fn at(chapters: &[Chapter], time: f64) -> Option<usize> {
    chapters
        .iter()
        .rposition(|chapter| chapter.start <= time + AT_START)
}

/// Returns the index of the chapter after the one that contains `time`.
///
/// This is the first chapter if `time` is before it. Returns `None` in the
/// last chapter.
pub fn next(chapters: &[Chapter], time: f64) -> Option<usize> {
    let index = at(chapters, time).map_or(0, |index| index + 1);
    (index < chapters.len()).then_some(index)
}

/// Returns the index of the chapter that a jump back from `time` goes to.
///
/// This is the current chapter if `time` is more than `restart` seconds after
/// its start. Otherwise it is the chapter before, or the first chapter if
/// there is none before. Returns `None` before the first chapter.
pub fn previous(chapters: &[Chapter], time: f64, restart: f64) -> Option<usize> {
    let index = at(chapters, time)?;
    if time - chapters[index].start > restart {
        Some(index)
    } else {
        Some(index.saturating_sub(1))
    }
}

/// Returns where chapters start, as fractions of `duration`, to mark them on
/// the seek bar.
///
/// The list leaves out a chapter that starts at 0, or at or after the end. It
/// is empty if `duration` is not positive.
pub fn marks(chapters: &[Chapter], duration: f64) -> Vec<f32> {
    if duration <= 0.0 {
        return Vec::new();
    }
    chapters
        .iter()
        .map(|chapter| chapter.start / duration)
        .filter(|&fraction| fraction > 0.0 && fraction < 1.0)
        .map(|fraction| fraction as f32)
        .collect()
}

#[cfg(test)]
#[path = "tests/chapters.rs"]
mod tests;
