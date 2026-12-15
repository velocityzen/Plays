use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;

/// A cue as it's written: its start and end in milliseconds, its
/// identifier, if it has one, and its lines of words.
type Written = (u64, u64, Option<String>, Vec<String>);

#[hegel::composite]
fn cues(tc: &TestCase) -> Vec<Written> {
    let count = tc.draw(gs::integers::<usize>().max_value(6));
    (0..count)
        .map(|_| {
            // Some starting together, out of order.
            let start = tc.draw(gs::sampled_from(vec![0, 1000, 59_999, 3_600_000]))
                + tc.draw(gs::integers::<u64>().max_value(3));
            // Some ending when they start or before, which show nothing.
            let end = if tc.draw(gs::integers::<u8>().max_value(3)) == 0 {
                start.saturating_sub(tc.draw(gs::integers::<u64>().max_value(2000)))
            } else {
                start + tc.draw(gs::integers::<u64>().max_value(400_000_000))
            };
            let identifier = tc.draw(gs::optional(
                gs::from_regex(r"[a-z0-9][a-z0-9 -]{0,6}").fullmatch(true),
            ));
            let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(3));
            let lines = (0..count)
                .map(|_| {
                    tc.draw(
                        gs::from_regex(r"[A-Za-z0-9]{1,6}( [A-Za-z0-9]{1,6}){0,2}").fullmatch(true),
                    )
                })
                .collect();
            (start, end, identifier, lines)
        })
        .collect()
}

/// `ms` as a WebVTT timestamp, its hours left out where they can be, if
/// `short`.
fn timestamp_of(ms: u64, short: bool) -> String {
    let (hours, minutes, seconds) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    let thousandths = ms % 1000;
    if short && hours == 0 {
        format!("{minutes:02}:{seconds:02}.{thousandths:03}")
    } else {
        format!("{hours:02}:{minutes:02}:{seconds:02}.{thousandths:03}")
    }
}

#[hegel::test]
fn cues_read_back_as_written_with_or_without_blank_lines_between_them(tc: TestCase) {
    let cues = tc.draw(cues());
    let newline = tc.draw(gs::sampled_from(vec!["\n", "\r\n", "\r"]));
    let mut file = String::from("WEBVTT");
    for (start, end, identifier, lines) in &cues {
        // The first cue's identifier is the signature block's if no blank
        // line is between them, and a cue's after its text without one.
        let blank = identifier.is_some() || tc.draw(gs::booleans());
        file.push_str(if blank { "\n\n" } else { "\n" });
        if let Some(identifier) = identifier {
            file.push_str(identifier);
            file.push('\n');
        }
        let short = tc.draw(gs::booleans());
        file.push_str(&timestamp_of(*start, short));
        file.push_str(" --> ");
        file.push_str(&timestamp_of(*end, short));
        file.push('\n');
        file.push_str(&lines.join("\n"));
    }
    let file = file.replace('\n', newline);
    let read = File::read(&file).unwrap();
    // Those that show for some time, by start, then the one ending last
    // first; stable.
    let mut expected: Vec<Written> = cues.iter().filter(|cue| cue.1 > cue.0).cloned().collect();
    expected.sort_by_key(|cue| (cue.0, std::cmp::Reverse(cue.1)));
    assert_eq!(read.cues.len(), expected.len());
    for (cue, (start, end, _, lines)) in read.cues.iter().zip(&expected) {
        assert!((cue.start - *start as f64 / 1000.0).abs() < 1e-6);
        assert!((cue.end - *end as f64 / 1000.0).abs() < 1e-6);
        assert_eq!(cue.text.text, lines.join("\n"));
    }
}

#[hegel::test]
fn a_timestamp_reads_back_as_written(tc: TestCase) {
    let hours = tc.draw(gs::integers::<u64>().max_value(10_000));
    let minutes = tc.draw(gs::integers::<u64>().max_value(99));
    let seconds = tc.draw(gs::integers::<u64>().max_value(99));
    let thousandths = tc.draw(gs::integers::<u64>().max_value(999));
    let written = format!("{hours:02}:{minutes:02}:{seconds:02}.{thousandths:03} x");
    let read = timestamp(&written);
    if minutes > 59 || seconds > 59 {
        assert_eq!(read, None);
    } else {
        let (time, rest) = read.unwrap();
        let ms = ((hours * 60 + minutes) * 60 + seconds) * 1000 + thousandths;
        assert!((time - ms as f64 / 1000.0).abs() < 1e-6);
        assert_eq!(rest, " x");
        if hours == 0 {
            let short = timestamp(&written[3..]).unwrap();
            assert_eq!(short, (time, rest));
        }
    }
}

#[hegel::test]
fn any_text_is_read_as_cues_that_show_by_start_then_the_last_to_end(tc: TestCase) {
    let text = tc.draw(hegel::one_of!(
        gs::text().max_size(200),
        // Lines like a WebVTT file's, more likely to be read as one.
        gs::from_regex(
            r"(﻿?WEBVTT)?((STYLE|REGION|NOTE|id:r|::cue\(#a\) \{ color: red \}|a|<b>a</b>|0[01]:0[0-9]\.[0-9]{3} ?--> ?0[01]:0[0-9]\.[0-9]{3}( region:r| line:0)?|-->| )?(\n|\r\n|\r)){0,20}",
        )
        .fullmatch(true),
    ));
    // A file if it starts with the word WEBVTT, after a byte order mark
    // or not.
    let unmarked = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let webvtt = unmarked
        .strip_prefix("WEBVTT")
        .is_some_and(|after| after.is_empty() || after.starts_with([' ', '\t', '\n', '\r']));
    let read = File::read(&text);
    assert_eq!(read.is_some(), webvtt, "{text:?}");
    let Some(read) = read else {
        return;
    };
    for pair in read.cues.windows(2) {
        assert!(
            pair[0].start < pair[1].start
                || (pair[0].start == pair[1].start && pair[0].end >= pair[1].end)
        );
    }
    for cue in &read.cues {
        assert!(cue.start < cue.end);
        assert_well_formed(&cue.text);
    }
}
