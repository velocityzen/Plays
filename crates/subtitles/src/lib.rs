//! Reads, times and draws subtitles in many formats.
//!
//! The crate turns subtitles into cues. A [`Cue`] has a start, an end and a
//! [`CueContent`], which holds styled text ([`Text`]) and images ([`Bitmap`]).
//! A [`CueQueue`] keeps the cues around the playhead and says which ones show
//! at a given time.
//!
//! 1. Read the subtitles with the module for their format.
//! 2. Put the result in a [`Cue`] and add it to a [`CueQueue`].
//! 3. Call [`CueQueue::showing`] for each frame.
//! 4. Draw the result with the `render` module, or with your own renderer.
//!
//! FFmpeg demuxes and decodes the media outside this crate. These modules read
//! what comes from FFmpeg or from a file:
//!
//! - [`ass`]: ASS and SSA scripts, and the ASS events that FFmpeg makes from
//!   most other text formats.
//! - [`srt`]: the markup of SubRip, and a writer for SubRip files.
//! - [`webvtt`]: WebVTT files and cues, and a writer for them.
//! - [`ttml`]: TTML documents, which FFmpeg cannot read.
//! - [`sami`]: SAMI files, with a choice of language.
//! - [`text`]: plain text without markup.
//! - [`mov_text`] and [`moov`]: MP4 timed text, and the description of its
//!   tracks.
//! - [`demuxed`]: the packets of the formats that FFmpeg can demux but not
//!   completely decode.
//! - [`bitmap`]: the images of PGS, VobSub and DVB subtitles.
//! - [`captions`]: CEA-608 and CEA-708 captions in the packets of a video.
//! - [`file`](mod@file): subtitle files on disk, with a limit on their size.
//!
//! [`SubtitleStyle`] says how subtitles look if the file does not say it.
//! [`typeset`] has the traits for a renderer that draws text into the frames
//! of a video. [`placing`] keeps images away from the bottom of the picture.
//!
//! The `gpui` feature adds the `render` module, which lays out and draws
//! subtitles with gpui. The `testing` feature adds the `testing` module, which
//! makes small subtitle tracks for tests.
//!
//! # Examples
//!
//! ```
//! use std::sync::Arc;
//!
//! use subtitles::{Cue, CueContent, CueQueue, ass, srt};
//!
//! // Read one line of SubRip markup.
//! let mut line = String::new();
//! srt::to_ass("<i>Hello</i>", None, &mut line);
//! let text = ass::parse_ass(&line).expect("the line has words");
//!
//! // Show it from second 1 to second 3.
//! let content = CueContent {
//!     texts: vec![text],
//!     ..CueContent::default()
//! };
//! let mut queue = CueQueue::default();
//! queue.push(Cue::new(1.0, Some(3.0), Some(Arc::new(content))));
//!
//! let showing = queue.showing(2.0);
//! assert_eq!(showing[0].texts[0].text, "Hello");
//! assert!(queue.showing(4.0).is_empty());
//! ```

pub mod ass;
pub mod bitmap;
pub mod captions;
mod css;
mod cue;
pub mod demuxed;
pub mod file;
pub mod moov;
pub mod mov_text;
pub mod mp4;
pub mod placing;
#[cfg(feature = "gpui")]
pub mod render;
pub mod sami;
mod sfnt;
pub mod srt;
mod style;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod text;
pub mod ttml;
pub mod typeset;
mod utf16;
pub mod webvtt;
mod ycbcr;

pub use cue::{
    Align, Bitmap, Blank, BorderStyle, Clip, Cue, CueContent, CueQueue, CueTiming, Drawn,
    FontLoader, Fonts, Karaoke, KaraokeEffect, Look, Marquee, Placement, Scroll, ScrollDirection,
    ShapeClip, Showing, Singing, Span, Styled, Syllable, Text, TextBox, Turn, Wrap, same_cues,
};
pub use style::{
    Rgb, SUBTITLE_COLORS, SUBTITLE_POSITION_RANGE, SUBTITLE_SIZE_RANGE, SubtitleArea, SubtitleEdge,
    SubtitleStyle, SubtitleWeight,
};
pub use ycbcr::{Matrix, YCbCr};
