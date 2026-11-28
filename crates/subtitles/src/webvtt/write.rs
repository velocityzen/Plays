//! Cues written as WebVTT, as HLS and Chromecast take them: where each
//! goes in its settings, its words as SubRip's are written, escaped.

use std::fmt::Write;

use crate::cue::{Align, Placement, Text};
use crate::srt::write::{timestamp, words};

/// The file's start; for HLS, `mpegts` maps its cues' zero to the media's
/// timestamps, in 90 kHz.
pub fn write_header(out: &mut String, mpegts: Option<u64>) {
    out.push_str("WEBVTT\n");
    if let Some(mpegts) = mpegts {
        let _ = writeln!(out, "X-TIMESTAMP-MAP=MPEGTS:{mpegts},LOCAL:00:00:00.000");
    }
    out.push('\n');
}

/// A cue showing from `start` to `end`, in seconds, with the words of
/// `texts`, where the first goes: the box its settings give, else the row
/// and column it's in, its rows put from the top or the middle, from near
/// either side.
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
