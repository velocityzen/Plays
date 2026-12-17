//! Subtitles read, timed and drawn, for Plays and its stream server:
//!
//! - cues, what each shows and when, kept around the playhead (`cue`)
//! - each format's reading: ASS and SSA (`ass`), WebVTT (`webvtt`),
//!   SubRip's markup (`srt`), SAMI's SYNCs and classes (`sami`), plain
//!   text (`text`), and bitmaps' images (`bitmap`)
//! - TTML files, which FFmpeg can't read, read whole (`ttml`), and
//!   WebVTT files, which it reads only in part (`webvtt`)
//! - what FFmpeg demuxes but can't decode, read from its packets:
//!   WebVTT in MP4 and Matroska, TTML in MP4, and MP4 timed text, whose
//!   decoder reads only some of it (`demuxed`, `mov_text`), and what an
//!   MP4 file's `moov` says of their tracks that FFmpeg passes over
//!   (`moov`)
//! - cues written as WebVTT and SubRip, as casts take them (`webvtt`,
//!   `srt`)
//! - CEA-608 captions read from a video's own packets (`captions`)
//! - how subtitles look, as the settings have it (`style`), and where
//!   those at the bottom go (`placing`)
//! - Y'CbCr encodings, which ASS colors are carried between (`ycbcr`)
//! - what draws text as the player does, into pixels or on the GPU, for
//!   casts (`typeset`)
//! - with the `gpui` feature, their layout and drawing (`render`)
//! - with the `testing` feature, tracks made for other crates' tests
//!   (`testing`)
//!
//! Decoding is FFmpeg's, outside: every text format reaches here as ASS
//! events or plain text, but SubRip's and SAMI's, which come as they're
//! written, TTML's, which FFmpeg can't read and comes as a file or as
//! packets, WebVTT files', which come whole, WebVTT's in MP4 and Matroska
//! and MP4 timed text, which come as packets, and bitmaps as palette
//! indices. Where a picture shows, turned and cropped, is the player's to
//! say, through `render::Framing`.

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
    Align, Bitmap, Clip, Cue, CueContent, CueQueue, Drawn, Fonts, Karaoke, KaraokeEffect, Look,
    Marquee, Placement, Scroll, ScrollDirection, ShapeClip, Showing, Singing, Span, Styled,
    Syllable, Text, TextBox, Wrap,
};
pub use style::{
    Rgb, SUBTITLE_COLORS, SUBTITLE_POSITION_RANGE, SUBTITLE_SIZE_RANGE, SubtitleArea, SubtitleEdge,
    SubtitleStyle, SubtitleWeight,
};
pub use ycbcr::{Matrix, YCbCr};
