//! Cues written as SubRip, as a DLNA TV takes them, and the words and
//! times WebVTT's are written in too.

use std::fmt::Write;

use crate::cue::Text;

/// A cue, numbered `number` (from 1), showing from `start` to `end`, in
/// seconds, with the words of `texts`.
pub fn write_cue(out: &mut String, number: usize, (start, end): (f64, f64), texts: &[Text]) {
    let _ = writeln!(out, "{number}");
    timestamp(out, start, ',');
    out.push_str(" --> ");
    timestamp(out, end, ',');
    out.push('\n');
    words(out, texts, false);
    out.push_str("\n\n");
}

/// Hours, minutes and seconds, two digits each, and milliseconds after
/// `separator`; none before zero, as a negative number is no `u64`.
pub(crate) fn timestamp(out: &mut String, seconds: f64, separator: char) {
    let millis = (seconds * 1000.0).round() as u64;
    let _ = write!(
        out,
        "{:02}:{:02}:{:02}{separator}{:03}",
        millis / 3_600_000,
        millis / 60_000 % 60,
        millis / 1000 % 60,
        millis % 1000
    );
}

/// The words of `texts`, each from a line of its own: in `<i>` and `<b>`
/// where they're italic or bold, opened and closed on each line, as not
/// every player carries a tag across lines; without blank lines, which end
/// a cue, spaces ending a line, or spaces starting the first. `&`, `<` and
/// `>` are written as entities where `escaped`, as WebVTT's are.
pub(crate) fn words(out: &mut String, texts: &[Text], escaped: bool) {
    let mut first = true;
    for text in texts {
        let mut at = 0;
        for row in text.text.split(['\n', '\r']) {
            let start = at;
            at += row.len() + 1;
            let kept = row.trim_end();
            if kept.is_empty() {
                continue;
            }
            let lead = if first {
                kept.len() - kept.trim_start().len()
            } else {
                0
            };
            if !first {
                out.push('\n');
            }
            first = false;
            styled(out, text, (start + lead, start + kept.len()), escaped);
        }
    }
}

/// The bytes `from` to `to` of `text`'s words, a run of each style in its
/// tags.
fn styled(out: &mut String, text: &Text, (from, to): (usize, usize), escaped: bool) {
    let mut open = None;
    let mut at = 0;
    for span in &text.spans {
        let (start, end) = (at.max(from), (at + span.len).min(to));
        at += span.len;
        if start >= end {
            continue;
        }
        let style = (span.italic, span.bold);
        if open != Some(style) {
            if let Some(style) = open {
                close(out, style);
            }
            opened(out, style);
            open = Some(style);
        }
        let words = &text.text[start..end];
        if escaped {
            for c in words.chars() {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    c => out.push(c),
                }
            }
        } else {
            out.push_str(words);
        }
    }
    if let Some(style) = open {
        close(out, style);
    }
}

/// The tags that open a run that's italic, bold, or both.
fn opened(out: &mut String, (italic, bold): (bool, bool)) {
    if bold {
        out.push_str("<b>");
    }
    if italic {
        out.push_str("<i>");
    }
}

/// The tags that close it.
fn close(out: &mut String, (italic, bold): (bool, bool)) {
    if italic {
        out.push_str("</i>");
    }
    if bold {
        out.push_str("</b>");
    }
}

#[cfg(test)]
#[path = "tests/write.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/write_properties.rs"]
mod properties;
