use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::ass::parse_ass;
use crate::cue::{Align, Placement, Span, TextBuilder};
use crate::srt::markup;

/// A text of lines of words, each italic, bold, both or neither.
#[hegel::composite]
fn styled(tc: &TestCase) -> Text {
    let word = hegel::tuples!(
        gs::from_regex(r"[A-Za-z0-9.,!?']{1,6}").fullmatch(true),
        gs::booleans(),
        gs::booleans()
    );
    let line = gs::vecs(word).min_size(1).max_size(4);
    let lines = tc.draw(gs::vecs(line).min_size(1).max_size(3));
    let mut text = TextBuilder::with_capacity(64);
    for (at, line) in lines.iter().enumerate() {
        if at > 0 {
            text.push('\n', Span::default());
        }
        for (at, (word, italic, bold)) in line.iter().enumerate() {
            let style = Span {
                italic: *italic,
                bold: *bold,
                ..Span::default()
            };
            if at > 0 {
                text.push(' ', style);
            }
            for c in word.chars() {
                text.push(c, style);
            }
        }
    }
    text.finish((Placement::Bottom, Align::Center), None)
        .unwrap()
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
    let texts = tc.draw(gs::vecs(styled()).min_size(1).max_size(2));
    let number = tc.draw(gs::integers::<usize>().min_value(1).max_value(1_000_000));
    let start = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(360_000.0));
    let end = start + tc.draw(gs::floats::<f64>().min_value(0.0).max_value(3600.0));
    let mut out = String::new();
    write_cue(&mut out, number, (start, end), &texts);
    let mut lines = out.splitn(3, '\n');
    assert_eq!(lines.next(), Some(number.to_string().as_str()));
    let (from, till) = lines.next().unwrap().split_once(" --> ").unwrap();
    assert_eq!(millis(from), (start * 1000.0).round() as u64);
    assert_eq!(millis(till), (end * 1000.0).round() as u64);
    let payload = lines.next().unwrap();
    assert!(payload.ends_with("\n\n"));
    let payload = payload.trim_end_matches('\n');
    assert!(!payload.contains("\n\n"));
    let mut line = String::new();
    markup(payload, &mut line);
    let read = parse_ass(&line).unwrap();
    let written: Vec<(char, bool, bool)> = texts
        .iter()
        .enumerate()
        .flat_map(|(at, text)| {
            let joined = (at > 0).then_some(('\n', false, false));
            joined.into_iter().chain(faces(text))
        })
        .collect();
    // A line break between texts is styled as what's after it.
    let read = faces(&read);
    assert_eq!(read.len(), written.len());
    for (read, written) in read.iter().zip(&written) {
        assert_eq!(read.0, written.0);
        if read.0 != '\n' {
            assert_eq!(read, written);
        }
    }
}
