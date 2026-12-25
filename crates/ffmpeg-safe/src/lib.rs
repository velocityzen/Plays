//! What ffmpeg-next reads unsoundly from FFmpeg, or not at all, read
//! soundly, files opened as themselves, streams whose opens Plays may
//! answer itself, servers taken by a certificate Plays was told, FFmpeg's
//! bitstream filters, sound resampled keeping its layout, and FFmpeg set up
//! once.
//! clippy.toml bans the ffmpeg-next calls these stand in for.

mod bitstream;
mod captions;
mod colors;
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
pub use colors::{Colors, Tags, is_rgb};
pub use init::init;
pub use input::{
    FILE_PROTOCOLS, NETWORK_PROTOCOLS, forget_length, input_file, input_file_with, input_stream,
    network_options,
};
pub use layout::Layout;
pub use nal::{extradata, nal_units, with_extradata};
pub use pinned::{Pinned, pin_connection};
pub use plane::{alpha_depth, bottom_up, depth, has_alpha, is_420, plane, plane_mut, planes_mut};
pub use resampler::Resampler;
pub use serving::{Reader, Serve, Served, input_stream_serving};
pub use side_data::{
    Coded, DisplayMatrix, DolbyVision, Framed, Rpu, add_dovi_metadata, add_hdr_plus,
    add_packet_side_data, coded, frame, has_coded, packet_side_data, put_encoder, put_frame,
    remove_frame, rpu, sys,
};
pub use stream::{
    Described, attached_fonts, chroma_shift, codec_tag, coded_aspect, coded_size, container_aspect,
    frame_rate, is_subtitles, language, reordered, set_codec_tag,
};
pub use subtitle::{
    SubtitleText, ass_line, block_addition, cue_identifier, cue_settings, encoding_of,
    fitted_to_height, lengths_given, shown_till_next, subtitle_decoder, subtitle_position,
};
pub use tag::{tag, tags};
