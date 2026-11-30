//! VideoToolbox, which takes each frame in an IOSurface pixel buffer: the
//! scaled frame copied into one from a pool, the subtitles' layer blended
//! into it in place on the GPU where they show (`layer`), and handed to the
//! encoder as it is. A frame being blended into is held until the next is
//! sent, so the GPU's time goes by while that one's decoded.

use std::ffi::c_void;
use std::ptr;

use core_foundation::base::{CFRelease, CFRetain, TCFType};
use core_video::pixel_buffer::CVPixelBuffer;
use ffmpeg::format::Pixel;
use ffmpeg::{ffi, frame};
use ffmpeg_next as ffmpeg;

use super::VideoSettings;
use crate::Error;
use crate::layer::{Blend, Frames, Layer};
use crate::profile::VideoCodec;

/// The hardware encoders to try for a codec, in order.
pub(super) fn video_encoders(codec: VideoCodec) -> &'static [&'static str] {
    match codec {
        VideoCodec::H264 => &["h264_videotoolbox"],
        VideoCodec::Hevc => &["hevc_videotoolbox"],
        _ => &[],
    }
}

/// The pixel buffers frames go to the encoder in.
pub(super) struct Upload {
    frames: Frames,
    /// The last frame, wrapped, while the layer's blended into it.
    blending: Option<(frame::Video, Blend)>,
}

impl Upload {
    pub fn new(
        settings: &VideoSettings,
        format: Pixel,
        context: &mut ffmpeg::encoder::video::Video,
    ) -> Result<Self, Error> {
        let frames = Frames::new(format, (settings.width, settings.height))?;
        // SAFETY: the context is valid and not yet open. VideoToolbox's
        // encoders take pixel buffers, and their format from `sw_pix_fmt`.
        unsafe {
            let raw = context.as_mut_ptr();
            (*raw).pix_fmt = ffi::AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX;
            (*raw).sw_pix_fmt = format.into();
        }
        Ok(Self {
            frames,
            blending: None,
        })
    }

    /// `frame` handed to the encoder in a pixel buffer, with `layer`
    /// blended in where it shows: once that's done, when the next frame's
    /// sent.
    pub fn send(
        &mut self,
        encoder: &mut ffmpeg::encoder::Video,
        frame: &mut frame::Video,
        layer: &Layer,
    ) -> Option<Result<(), Error>> {
        Some(self.sent(encoder, frame, layer))
    }

    fn sent(
        &mut self,
        encoder: &mut ffmpeg::encoder::Video,
        frame: &frame::Video,
        layer: &Layer,
    ) -> Result<(), Error> {
        let buffer = self.frames.copied(frame)?;
        let blend = if layer.shows() {
            layer
                .blend(&buffer, self.frames.ten_bit())
                .unwrap_or_else(|err| {
                    log::warn!("a frame's subtitles weren't blended in: {err}");
                    None
                })
        } else {
            None
        };
        let wrapped = wrapped(frame, &buffer)?;
        self.flush(encoder)?;
        match blend {
            Some(blend) => {
                self.blending = Some((wrapped, blend));
                Ok(())
            }
            None => send(encoder, &wrapped),
        }
    }

    /// Hand the encoder the frame the layer's being blended into, once
    /// that's done.
    pub fn flush(&mut self, encoder: &mut ffmpeg::encoder::Video) -> Result<(), Error> {
        let Some((wrapped, blend)) = self.blending.take() else {
            return Ok(());
        };
        if let Err(err) = blend.done() {
            log::warn!("a frame's subtitles weren't blended in: {err}");
        }
        send(encoder, &wrapped)
    }
}

fn send(encoder: &mut ffmpeg::encoder::Video, frame: &frame::Video) -> Result<(), Error> {
    encoder
        .send_frame(frame)
        .map_err(|err| Error::Encode(format!("encoding: {err}")))
}

/// `buffer` as a frame VideoToolbox's encoders take, with `frame`'s
/// properties: its time, its type and its side data.
fn wrapped(frame: &frame::Video, buffer: &CVPixelBuffer) -> Result<frame::Video, Error> {
    let mut wrapped = frame::Video::empty();
    // SAFETY: both frames are valid. The wrapped frame holds a reference
    // to the pixel buffer of its own, let go of when FFmpeg frees it.
    unsafe {
        let raw = wrapped.as_mut_ptr();
        if ffi::av_frame_copy_props(raw, frame.as_ptr()) < 0 {
            return Err(Error::Encode("a frame's properties weren't copied".into()));
        }
        (*raw).format = ffi::AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX as i32;
        (*raw).width = frame.width() as i32;
        (*raw).height = frame.height() as i32;
        let pixels = buffer.as_concrete_TypeRef();
        CFRetain(pixels.cast());
        (*raw).buf[0] = ffi::av_buffer_create(pixels.cast(), 1, Some(release), ptr::null_mut(), 0);
        if (*raw).buf[0].is_null() {
            CFRelease(pixels.cast());
            return Err(Error::Encode("a pixel buffer couldn't be wrapped".into()));
        }
        (*raw).data[3] = pixels.cast();
    }
    Ok(wrapped)
}

/// Let go of a wrapped frame's pixel buffer.
unsafe extern "C" fn release(_: *mut c_void, pixels: *mut u8) {
    // SAFETY: `wrapped` retained it for the frame, now freed.
    unsafe { CFRelease(pixels.cast_const().cast()) };
}
