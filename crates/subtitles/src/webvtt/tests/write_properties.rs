use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::Span;
use crate::cue::properties::text_of;
use crate::webvtt::{Anchor, CueBox, Header, Line, Sheet, parse};

/// Lines of characters, each italic or not and bold or not.
type Faces = Vec<Vec<(char, bool, bool)>>;

/// A text of lines of words, each italic, bold, both or neither, as a
/// writer may be given it: its lines spaced at either end or not, some
/// blank, broken by `\n`, `\r` or both. With its lines' words, each in
/// its style, and a space between them in the next's.
#[hegel::composite]
fn styled(tc: &TestCase) -> (Text, Faces) {
    let word = hegel::tuples!(
        gs::from_regex(r"[A-Za-z0-9&<>.,!?']{1,6}").fullmatch(true),
        gs::booleans(),
        gs::booleans()
    );
    let spaces = || gs::from_regex(r" {0,2}").fullmatch(true);
    let line = hegel::tuples!(spaces(), gs::vecs(word).max_size(4), spaces());
    let lines = tc.draw(gs::vecs(line).min_size(1).max_size(3));
    let mut chars: Vec<(char, Span)> = Vec::new();
    let mut faces = Vec::new();
    for (at, (before, words, after)) in lines.iter().enumerate() {
        if at > 0 {
            let broken = tc.draw(gs::sampled_from(vec!["\n", "\r", "\r\n"]));
            chars.extend(broken.chars().map(|c| (c, Span::default())));
        }
        chars.extend(before.chars().map(|c| (c, Span::default())));
        let mut line = Vec::new();
        for (at, (word, italic, bold)) in words.iter().enumerate() {
            let style = Span {
                italic: *italic,
                bold: *bold,
                ..Span::default()
            };
            let spaced = (at > 0).then_some(' ');
            for c in spaced.into_iter().chain(word.chars()) {
                chars.push((c, style));
                line.push((c, *italic, *bold));
            }
        }
        chars.extend(after.chars().map(|c| (c, Span::default())));
        if !line.is_empty() {
            faces.push(line);
        }
    }
    (text_of(&chars), faces)
}

/// A cue's settings: any of a line, a position, a size and an alignment,
/// each as WebVTT writes it.
#[hegel::composite]
fn settings(tc: &TestCase) -> String {
    let percent = || {
        let hundredths = tc.draw(gs::integers::<u16>().max_value(10_000));
        format!("{}.{:02}%", hundredths / 100, hundredths % 100)
    };
    let mut settings = Vec::new();
    if tc.draw(gs::booleans()) {
        let line = if tc.draw(gs::booleans()) {
            tc.draw(gs::integers::<i32>().min_value(-20).max_value(20))
                .to_string()
        } else {
            percent()
        };
        let anchor = tc.draw(gs::sampled_from(vec!["", ",start", ",center", ",end"]));
        settings.push(format!("line:{line}{anchor}"));
    }
    if tc.draw(gs::booleans()) {
        let anchor = tc.draw(gs::sampled_from(vec![
            "",
            ",line-left",
            ",center",
            ",line-right",
        ]));
        settings.push(format!("position:{}{anchor}", percent()));
    }
    if tc.draw(gs::booleans()) {
        settings.push(format!("size:{}", percent()));
    }
    if tc.draw(gs::booleans()) {
        let align = tc.draw(gs::sampled_from(vec![
            "start", "center", "end", "left", "right",
        ]));
        settings.push(format!("align:{align}"));
    }
    settings.join(" ")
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

/// Whether `read` is the box `written` was, its shares written to a
/// thousandth of a percent.
fn assert_near(read: CueBox, written: CueBox) {
    let near = |a: f32, b: f32| (a - b).abs() <= 1e-5;
    let lines = match (read.line, written.line) {
        (
            Some(Line::Share { at, anchor }),
            Some(Line::Share {
                at: was,
                anchor: anchored,
            }),
        ) => near(at, was) && anchor == anchored,
        (line, was) => line == was,
    };
    let across = match (read.across, written.across) {
        (Some((left, width)), Some((was, wide))) => near(left, was) && near(width, wide),
        (across, was) => across == was,
    };
    assert!(
        lines && across && read.align == written.align && read.region == written.region,
        "{read:?} read as {written:?}"
    );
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
    let drawn = tc.draw(gs::vecs(styled()).min_size(1).max_size(3));
    tc.assume(drawn.iter().any(|(_, lines)| !lines.is_empty()));
    let mut texts: Vec<Text> = drawn.iter().map(|(text, _)| text.clone()).collect();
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
    // Where the first goes: its box, if its settings give one, else its
    // row and column.
    let text = &mut texts[0];
    (text.placement, text.align) = (placement, align);
    text.cue_box = CueBox::parse(&tc.draw(settings()));
    let cue_box = text.cue_box;
    let mut out = String::new();
    write_cue(&mut out, (start, end), &texts);
    let (cue, rest) = out.split_once('\n').unwrap();
    assert!(rest.ends_with("\n\n"));
    assert!(!rest.trim_end_matches('\n').contains("\n\n"), "{rest:?}");
    let mut parts = cue.split(' ');
    let from = parts.next().unwrap();
    assert_eq!(parts.next(), Some("-->"));
    let till = parts.next().unwrap();
    assert_eq!(millis(from), (start * 1000.0).round() as u64);
    assert_eq!(millis(till), (end * 1000.0).round() as u64);
    let settings: Vec<&str> = parts.collect();
    let placed = CueBox::parse(&settings.join(" "));
    match cue_box {
        // A box no other than the one a cue has without settings is
        // written as none.
        Some(cue_box) => {
            let plain = CueBox::parse("align:center").unwrap();
            assert_near(placed.unwrap_or(plain), cue_box);
        }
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
    // The lines of every text that have words, one after another, but a
    // line break's style.
    let read = parse(rest.trim_end_matches('\n'), &Sheet::default(), None).unwrap();
    let lines: Vec<&Vec<(char, bool, bool)>> = drawn.iter().flat_map(|(_, lines)| lines).collect();
    let mut written = Vec::new();
    for (at, line) in lines.into_iter().enumerate() {
        if at > 0 {
            written.push(('\n', false, false));
        }
        written.extend(line);
    }
    let read = faces(&read);
    assert_eq!(read.len(), written.len(), "{rest:?}");
    for (read, written) in read.iter().zip(&written) {
        assert_eq!(read.0, written.0);
        if read.0 != '\n' {
            assert_eq!(read, written);
        }
    }
}

#[hegel::test]
fn a_header_maps_its_zero_to_the_medias(tc: TestCase) {
    let mpegts = tc.draw(gs::optional(gs::integers::<u64>()));
    let mut out = String::new();
    write_header(&mut out, mpegts);
    let header = Header::read(out.as_bytes());
    assert_eq!(header, Header::default());
    assert!(out.starts_with("WEBVTT\n") && out.ends_with("\n\n"));
    assert_eq!(
        out.contains(&format!("MPEGTS:{}", mpegts.unwrap_or_default())),
        mpegts.is_some()
    );
}
