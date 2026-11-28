use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::{Span, TextBuilder};
use crate::webvtt::{Anchor, CueBox, Header, Line, Sheet, parse};

/// A text of lines of words, each italic, bold, both or neither.
#[hegel::composite]
fn styled(tc: &TestCase) -> Text {
    let word = hegel::tuples!(
        gs::from_regex(r"[A-Za-z0-9&<>.,!?']{1,6}").fullmatch(true),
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

/// Milliseconds as WebVTT writes them.
fn millis(timestamp: &str) -> u64 {
    let (time, millis) = timestamp.split_once('.').unwrap();
    let [hours, minutes, seconds]: [u64; 3] = time
        .split(':')
        .map(|part| part.parse().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    ((hours * 60 + minutes) * 60 + seconds) * 1000 + millis.parse::<u64>().unwrap()
}

#[hegel::test]
fn a_cue_written_reads_back_as_itself(tc: TestCase) {
    let mut text = tc.draw(styled());
    let start = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(360_000.0));
    let end = start + tc.draw(gs::floats::<f64>().min_value(0.0).max_value(3600.0));
    let placement = tc.draw(gs::sampled_from(vec![
        Placement::Top,
        Placement::Middle,
        Placement::Bottom,
    ]));
    let align = tc.draw(gs::sampled_from(vec![
        Align::Left,
        Align::Center,
        Align::Right,
    ]));
    (text.placement, text.align) = (placement, align);
    if tc.draw(gs::booleans()) {
        text.cue_box = CueBox::of("line:10%,end position:20%,line-left size:30% align:right");
    }
    let mut out = String::new();
    write_cue(&mut out, (start, end), std::slice::from_ref(&text));
    let (cue, rest) = out.split_once('\n').unwrap();
    assert!(rest.ends_with("\n\n") && !rest.trim_end_matches('\n').contains("\n\n"));
    let mut parts = cue.split(' ');
    let from = parts.next().unwrap();
    assert_eq!(parts.next(), Some("-->"));
    let till = parts.next().unwrap();
    assert_eq!(millis(from), (start * 1000.0).round() as u64);
    assert_eq!(millis(till), (end * 1000.0).round() as u64);
    let settings: Vec<&str> = parts.collect();
    let placed = CueBox::of(&settings.join(" "));
    match text.cue_box {
        Some(cue_box) => assert_eq!(placed, Some(cue_box)),
        None => {
            let line = placed.and_then(|placed| placed.line);
            let expected = match placement {
                Placement::Top => Some(Line::Rows(0)),
                Placement::Middle => Some(Line::Share {
                    at: 0.5,
                    anchor: Anchor::Center,
                }),
                Placement::Bottom => None,
            };
            assert_eq!(line, expected);
            assert_eq!(placed.map_or(Align::Center, |placed| placed.align), align);
        }
    }
    let read = parse(rest.trim_end_matches('\n'), &Sheet::default(), None).unwrap();
    assert_eq!(faces(&read), faces(&text));
}

#[hegel::test]
fn a_header_maps_its_zero_to_the_medias(tc: TestCase) {
    let mpegts = tc.draw(gs::optional(gs::integers::<u64>()));
    let mut out = String::new();
    write_header(&mut out, mpegts);
    let header = Header::read(out.as_bytes()).unwrap();
    assert_eq!(header, Header::default());
    assert!(out.starts_with("WEBVTT\n") && out.ends_with("\n\n"));
    assert_eq!(
        out.contains(&format!("MPEGTS:{}", mpegts.unwrap_or_default())),
        mpegts.is_some()
    );
}
