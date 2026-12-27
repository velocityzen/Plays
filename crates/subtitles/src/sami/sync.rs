//! Converts the paragraphs of a SAMI `SYNC` element to an ASS line.

use super::find;
use crate::srt;

/// What a `SYNC` element does to the subtitles of a class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synced {
    /// It shows the new line, which is empty if its paragraphs are empty.
    Shows,
    /// It clears the screen, because a paragraph starts with `&nbsp;`.
    Clears,
    /// It has no paragraph of the class, so the previous line still shows.
    Passes,
}

/// A converter for `SYNC` elements.
///
/// Use one reader for the whole file, because it uses its buffers again.
#[derive(Debug, Default)]
pub struct Reader {
    speaker: String,
    words: String,
}

impl Reader {
    /// Adds the text of a `SYNC` element to `out`, as an ASS line.
    ///
    /// `source` is the contents of the element. `class` is the name of the
    /// class to read, or `None` for all paragraphs. Each paragraph starts a
    /// new row, and `<br>` breaks a row. The name of the speaker comes first,
    /// in italics.
    ///
    /// The result says what the element does to the subtitles on the screen.
    pub fn to_ass(&mut self, source: &str, class: Option<&str>, out: &mut String) -> Synced {
        let Self { speaker, words } = self;
        speaker.clear();
        words.clear();
        let (mut others, mut ours) = (false, false);
        let mut rest = source;
        while let Some(at) = paragraph(rest) {
            let Some(end) = rest[at..].find('>') else {
                break;
            };
            let tag = &rest[at..at + end];
            let mut text = &rest[at + end + 1..];
            let next = paragraph(text).unwrap_or(text.len());
            rest = &text[next..];
            text = &text[..next];
            if class.is_some_and(|class| !attribute(tag, "class").eq_ignore_ascii_case(class)) {
                others = true;
                continue;
            }
            ours = true;
            let into = if attribute(tag, "id").eq_ignore_ascii_case("source") {
                speaker.clear();
                &mut *speaker
            } else {
                if !words.is_empty() {
                    words.push_str(r"\N");
                }
                &mut *words
            };
            let text = text.trim_start();
            if text.starts_with("&nbsp;") {
                return Synced::Clears;
            }
            collapse(text, into);
        }
        if others && !ours {
            return Synced::Passes;
        }
        if !speaker.is_empty() {
            out.push_str(r"{\i1}");
            srt::markup(speaker, out);
            out.push_str(r"{\i0}\N");
        }
        srt::markup(words, out);
        Synced::Shows
    }
}

/// Where the next paragraph of `text` starts: a `<P` before `>` or a
/// space, in any case.
fn paragraph(text: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = find(&text[from..], "<P").map(|at| from + at) {
        match text.as_bytes().get(at + 2) {
            Some(b'>') => return Some(at),
            Some(byte) if byte.is_ascii_whitespace() => return Some(at),
            _ => from = at + 2,
        }
    }
    None
}

/// `text` into `into`: `<BR>` as a line break, each run of spaces and
/// line breaks one space, as FFmpeg runs them, over a `<BR>` too.
fn collapse(text: &str, into: &mut String) {
    let mut spaced = false;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if rest
            .get(..3)
            .is_some_and(|tag| tag.eq_ignore_ascii_case("<BR"))
        {
            into.push_str(r"\N");
            rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
            continue;
        }
        if c.is_ascii_whitespace() {
            if !spaced {
                into.push(' ');
            }
            spaced = true;
        } else {
            into.push(c);
            spaced = false;
        }
        rest = &rest[c.len_utf8()..];
    }
}

/// The value of `name` in a tag, in any case, quoted or not; empty if it
/// has none.
fn attribute<'a>(tag: &'a str, name: &str) -> &'a str {
    let mut from = 0;
    while let Some(at) = find(&tag[from..], name).map(|at| from + at) {
        from = at + name.len();
        let before = tag[..at].chars().next_back();
        let after = tag[from..].trim_start();
        if before.is_some_and(|c| c.is_ascii_whitespace())
            && let Some(value) = after.strip_prefix('=')
        {
            let value = value.trim_start();
            return match value.strip_prefix('"') {
                Some(quoted) => &quoted[..quoted.find('"').unwrap_or(quoted.len())],
                None => &value[..value.find(char::is_whitespace).unwrap_or(value.len())],
            };
        }
    }
    ""
}

#[cfg(test)]
#[path = "tests/sync.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/sync_properties.rs"]
mod properties;
