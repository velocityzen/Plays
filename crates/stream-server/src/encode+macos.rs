//! VideoToolbox, which takes frames as they are scaled.

use ffmpeg::format::Pixel;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::VideoSettings;
use crate::Error;
use crate::profile::VideoCodec;

/// The hardware encoders to try for a codec, in order.
pub(super) fn video_encoders(codec: VideoCodec) -> &'static [&'static str] {
    match codec {
        VideoCodec::H264 => &["h264_videotoolbox"],
        VideoCodec::Hevc => &["hevc_videotoolbox"],
        _ => &[],
    }
}

/// Nothing: frames go straight to the encoder.
pub(super) struct Upload;

impl Upload {
    pub fn new(
        _: &VideoSettings,
        _: Pixel,
        _: &mut ffmpeg::encoder::video::Video,
    ) -> Result<Self, Error> {
        Ok(Self)
    }

    /// None, as the encoder is handed frames itself.
    pub fn send(
        &self,
        _: &mut ffmpeg::encoder::Video,
        _: &frame::Video,
    ) -> Option<Result<(), Error>> {
        None
    }
}
