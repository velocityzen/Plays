//! Writes cues in the WebVTT format.

use std::fmt::Write;

use crate::cue::{Align, Placement, Text};
use crate::srt::write::{timestamp, words};

/// Adds the start of a WebVTT file to `out`.
///
/// For a segment of an HLS stream, `mpegts` is the media timestamp at which
/// the time of the cues is 0. Its unit is 1/90,000 second.
pub fn write_header(out: &mut String, mpegts: Option<u64>) {
    out.push_str("WEBVTT\n");
    if let Some(mpegts) = mpegts {
        let _ = writeln!(out, "X-TIMESTAMP-MAP=MPEGTS:{mpegts},LOCAL:00:00:00.000");
    }
    out.push('\n');
}

/// Adds a WebVTT cue to `out`.
///
/// `start` and `end` are times in seconds. The words of all `texts` go into
/// the same cue, and the place of the first text sets its position.
pub fn write_cue(out: &mut String, (start, end): (f64, f64), texts: &[Text]) {
    timestamp(out, start, '.');
    out.push_str(" --> ");
    timestamp(out, end, '.');
    match texts.first() {
        Some(Text {
            cue_box: Some(cue_box),
            ..
        }) => {
            let _ = write!(out, "{cue_box}");
        }
        Some(text) => {
            out.push_str(match text.placement {
                Placement::Top => " line:0",
                Placement::Middle => " line:50%,center",
                Placement::Bottom => "",
            });
            out.push_str(match text.align {
                Align::Left => " position:5% align:left",
                Align::Center => "",
                Align::Right => " position:95% align:right",
            });
        }
        None => {}
    }
    out.push('\n');
    words(out, texts, true);
    out.push_str("\n\n");
}

#[cfg(test)]
#[path = "tests/write.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/write_properties.rs"]
mod properties;
