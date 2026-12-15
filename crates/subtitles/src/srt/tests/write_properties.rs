use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::ass::parse_ass;
use crate::cue::Span;
use crate::cue::properties::text_of;
use crate::srt::markup;

/// A line: spaces before it, its words, each italic, bold, both or
/// neither, spaces after it, and what breaks it from the next.
type Line = (String, Vec<(String, bool, bool)>, String, &'static str);

/// A text of lines of words of any letters but markup's, each italic,
/// bold, both or neither, as a writer may be given it, not as one is
/// built: its lines spaced at either end or not, some blank, broken by
/// `\n`, `\r` or both. With the lines it's of.
#[hegel::composite]
fn styled(tc: &TestCase) -> (Text, Vec<Line>) {
    let word = hegel::tuples!(
        gs::from_regex(r"[^\s<>{}&\\]{1,6}").fullmatch(true),
        gs::booleans(),
        gs::booleans()
    );
    let spaces = || gs::from_regex(r" {0,2}").fullmatch(true);
    let line = hegel::tuples!(
        spaces(),
        gs::vecs(word).max_size(4),
        spaces(),
        gs::sampled_from(vec!["\n", "\r", "\r\n"])
    );
    let lines = tc.draw(gs::vecs(line).min_size(1).max_size(3));
    tc.assume(lines.iter().any(|(_, words, ..)| !words.is_empty()));
    // Each character in its style, a space between words in the next's.
    let mut chars: Vec<(char, Span)> = Vec::new();
    for (at, (before, words, after, _)) in lines.iter().enumerate() {
        if at > 0 {
            let broken = lines[at - 1].3;
            chars.extend(broken.chars().map(|c| (c, Span::default())));
        }
        chars.extend(before.chars().map(|c| (c, Span::default())));
        for (at, (word, italic, bold)) in words.iter().enumerate() {
            let style = Span {
                italic: *italic,
                bold: *bold,
                ..Span::default()
            };
            if at > 0 {
                chars.push((' ', style));
            }
            chars.extend(word.chars().map(|c| (c, style)));
        }
        chars.extend(after.chars().map(|c| (c, Span::default())));
    }
    (text_of(&chars), lines)
}

/// Each character's italic and bold.
fn faces(text: &Text) -> Vec<(char, bool, bool)> {
    let mut faces = Vec::new();
    let mut at = 0;
    for span in &text.spans {
        let words = &text.text[at..at + span.len];
        at += span.len;
        faces.extend(words.chars().map(|c| (c, span.italic, span.bold)));
    }
    faces
}

/// Milliseconds as SubRip writes them.
fn millis(timestamp: &str) -> u64 {
    let (time, millis) = timestamp.split_once(',').unwrap();
    let parts: Vec<u64> = time.split(':').map(|part| part.parse().unwrap()).collect();
    ((parts[0] * 60 + parts[1]) * 60 + parts[2]) * 1000 + millis.parse::<u64>().unwrap()
}

#[hegel::test]
fn a_cue_written_reads_back_as_itself(tc: TestCase) {
    let drawn = tc.draw(gs::vecs(styled()).min_size(1).max_size(2));
    let texts: Vec<Text> = drawn.iter().map(|(text, _)| text.clone()).collect();
    let number = tc.draw(gs::integers::<usize>().min_value(1).max_value(1_000_000));
    // From before zero, which is written as zero.
    let start = tc.draw(gs::floats::<f64>().min_value(-10.0).max_value(360_000.0));
    let end = start + tc.draw(gs::floats::<f64>().min_value(0.0).max_value(3600.0));
    let mut out = String::new();
    write_cue(&mut out, number, (start, end), &texts);
    let mut lines = out.splitn(3, '\n');
    assert_eq!(lines.next(), Some(number.to_string().as_str()));
    let (from, till) = lines.next().unwrap().split_once(" --> ").unwrap();
    // To the nearest millisecond.
    for (written, time) in [(from, start), (till, end)] {
        let written = millis(written) as f64;
        assert!(
            (written - time.max(0.0) * 1000.0).abs() <= 0.5,
            "{written} for {time}"
        );
    }
    let payload = lines.next().unwrap();
    assert!(payload.ends_with("\n\n"));
    let payload = payload.trim_end_matches('\n');
    assert!(!payload.contains("\n\n"), "{payload:?}");
    assert!(!payload.contains('\r'), "{payload:?}");
    let mut line = String::new();
    markup(payload, &mut line);
    let read = parse_ass(&line).unwrap();
    // Its lines that have words, without the spaces around them, one
    // after another.
    let written: Vec<(char, bool, bool)> = drawn
        .iter()
        .flat_map(|(_, lines)| lines)
        .filter(|(_, words, ..)| !words.is_empty())
        .enumerate()
        .flat_map(|(at, (_, words, ..))| {
            let joined = (at > 0).then_some(('\n', false, false));
            let words = words
                .iter()
                .enumerate()
                .flat_map(|(at, (word, italic, bold))| {
                    let spaced = (at > 0).then_some((' ', *italic, *bold));
                    spaced
                        .into_iter()
                        .chain(word.chars().map(|c| (c, *italic, *bold)))
                });
            joined.into_iter().chain(words)
        })
        .collect();
    // A line break between lines is styled as what's after it.
    let read = faces(&read);
    assert_eq!(read.len(), written.len(), "{payload:?}");
    for (read, written) in read.iter().zip(&written) {
        assert_eq!(read.0, written.0);
        if read.0 != '\n' {
            assert_eq!(read, written);
        }
    }
}
