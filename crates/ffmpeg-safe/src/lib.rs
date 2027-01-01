//! Reads media with FFmpeg without undefined behavior.
//!
//! The crate `ffmpeg-next` gives Rust access to FFmpeg, but some of its
//! functions trust the media too much. For example, they read any text as
//! UTF-8, or read a number from a file as a Rust enum that has no such
//! variant. A damaged or unusual file can then cause undefined behavior. This
//! crate replaces those functions, and adds functions that `ffmpeg-next` does
//! not have:
//!
//! - [`input_file`], [`input_stream`] and [`input_stream_serving`] open media
//!   and limit what it can reach. [`Connection`] reads the bytes of a file on
//!   the network. [`Pinned`] keeps the certificate of a server.
//! - [`tag()`], [`language`], [`frame_rate`], [`coded_size`] and similar
//!   functions describe a stream.
//! - [`Colors`], [`plane()`] and [`frame()`] read a video frame. [`coded`]
//!   reads the metadata of a stream.
//! - [`SubtitleText`] and [`subtitle_decoder`] read subtitles.
//! - [`Layout`], [`Resampler`] and [`only_channel`] work with sound.
//! - [`BitstreamFilter`] rewrites encoded packets.
//!
//! To use the crate:
//!
//! 1. Call [`init()`] before anything else.
//! 2. Open a file with [`input_file`], or a network stream with
//!    [`input_stream`].
//! 3. Pass the streams, parameters, packets and frames of `ffmpeg-next` to the
//!    functions of this crate.
//!
//! The file `clippy.toml` of the workspace forbids the functions of
//! `ffmpeg-next` that this crate replaces.
//!
//! # Examples
//!
//! ```no_run
//! use std::path::Path;
//!
//! use ffmpeg_next::media::Type;
//! use ffmpeg_safe::{Colors, coded_size, frame_rate, init, input_file, language};
//!
//! /// Prints a description of the video in a file.
//! fn describe(path: &Path) -> Result<(), ffmpeg_next::Error> {
//!     init()?;
//!     let input = input_file(path)?;
//!     if let Some(stream) = input.streams().best(Type::Video) {
//!         let parameters = stream.parameters();
//!         println!("Size: {:?}", coded_size(&parameters));
//!         println!("Frame rate: {:?}", frame_rate(&stream));
//!         println!("Colors: {:?}", Colors::of_parameters(&parameters));
//!         println!("Language: {:?}", language(&stream.metadata()));
//!     }
//!     Ok(())
//! }
//! ```

mod bitstream;
mod captions;
mod channel;
mod colors;
mod connection;
mod init;
mod input;
mod layout;
mod nal;
mod pinned;
mod plane;
mod resampler;
mod serving;
mod side_data;
mod stream;
mod subtitle;
mod tag;

pub use bitstream::BitstreamFilter;
pub use captions::{CaptionPacket, caption_parameters};
pub use channel::only_channel;
pub use colors::{Colors, Tags, is_rgb};
pub use connection::Connection;
pub use init::init;
pub use input::{
    FILE_PROTOCOLS, NETWORK_PROTOCOLS, can_seek, forget_length, input_file, input_file_with,
    input_stream, network_options, read_error, read_only, read_packet, seek_before,
};
pub use layout::Layout;
pub use nal::{extradata, nal_units, with_extradata};
pub use pinned::Pinned;
pub use plane::{alpha_depth, bottom_up, depth, has_alpha, is_420, plane, plane_mut, planes_mut};
pub use resampler::Resampler;
pub use serving::{NotOpened, Serve, Served, ServedInput, input_stream_serving};
pub use side_data::{
    Coded, DisplayMatrix, DolbyVision, Framed, Level, Rpu, Spherical, SphericalProjection, Stereo,
    add_dovi_metadata, add_hdr_plus, add_packet_side_data, coded, frame, has_coded,
    packet_side_data, put_encoder, put_frame, remove_dolby_vision, remove_frame, rpu, sys,
};
pub use stream::{
    CodecDescription, StreamSetup, attached_fonts, chroma_shift, codec_tag, coded_aspect,
    coded_size, container_aspect, field_order, frame_rate, is_subtitles, language, reordered,
    set_codec_tag,
};
pub use subtitle::{
    SubtitleText, ass_line, block_addition, cue_identifier, cue_settings, encoding_of,
    fitted_to_height, has_durations, is_shown_until_next, subtitle_decoder, subtitle_position,
};
pub use tag::{tag, tags};
