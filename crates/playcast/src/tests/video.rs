use super::*;
use crate::testing::{Cast, ignored};

fn cue(start: f64, end: f64, text: &str) -> Cue {
    Cue {
        start,
        end,
        text: text.into(),
    }
}

/// A cue that runs on into the next segment's file is read once.
#[test]
fn cues_are_read_once() {
    let first =
        "WEBVTT\n\n00:00:01.000 --> 00:00:03.000\nHello\n\n00:00:05.000 --> 00:00:07.000\nThere\n";
    let second =
        "WEBVTT\n\n00:00:05.000 --> 00:00:07.000\nThere\n\n00:00:08.000 --> 00:00:09.000\nAgain\n";
    let cues = read_cues([first, "not WebVTT", second].into_iter());
    assert_eq!(
        cues,
        [
            cue(1.0, 3.0, "Hello"),
            cue(5.0, 7.0, "There"),
            cue(8.0, 9.0, "Again")
        ]
    );
}

/// What shows is the cues of the moment, a line each, and nothing between
/// them.
#[test]
fn the_cues_of_the_moment_show() {
    let cues = [cue(1.0, 3.0, "One"), cue(2.0, 4.0, "Two")];
    assert_eq!(shown_at(&cues, 0.5), None);
    assert_eq!(shown_at(&cues, 1.0).as_deref(), Some("One"));
    assert_eq!(shown_at(&cues, 2.5).as_deref(), Some("One\nTwo"));
    assert_eq!(shown_at(&cues, 3.0).as_deref(), Some("Two"));
    assert_eq!(shown_at(&cues, 4.0), None);
}

/// The subtitles the stream server lists are read, timed as its segments
/// are.
#[test]
fn the_stream_servers_subtitles_are_read() {
    let Some(path) = ignored("embeddedmov_textexcerpt.mp4") else {
        return;
    };
    let cast = Cast::of(path, Some(2));
    let files = cast.cues();
    let cues = read_cues(files.iter().map(String::as_str));
    assert!(!cues.is_empty());
    assert!(cues.windows(2).all(|pair| pair[0].start <= pair[1].start));
    let first = &cues[0];
    assert!(first.start >= 0.0 && first.end < 30.0, "{first:?}");
    assert_eq!(
        shown_at(&cues, first.start).as_deref(),
        Some(first.text.as_str())
    );
}
