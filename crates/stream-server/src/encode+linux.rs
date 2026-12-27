//! The hardware encoders on Linux: NVENC and VA-API.
//!
//! NVENC takes frames from memory. VA-API takes them from the memory of the
//! GPU, so each frame goes into a pool there first.
//!
//! NVENC writes the HDR10 values of the frames only if it has some when it
//! opens. An encoder for PQ video opens with unknown values, and the values of
//! each frame replace them. VA-API writes the values of a frame with each
//! keyframe.

use std::ptr;

use ffmpeg::ffi;
use ffmpeg::format::Pixel;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::VideoSettings;
use crate::Error;
use crate::layer::Layer;
use crate::profile::VideoCodec;

/// The hardware encoders to try for a codec, in order.
pub(super) fn video_encoders(codec: VideoCodec) -> &'static [&'static str] {
    match codec {
        VideoCodec::H264 => &["h264_nvenc", "h264_vaapi"],
        VideoCodec::Hevc => &["hevc_nvenc", "hevc_vaapi"],
        _ => &[],
    }
}

/// VA-API's frames, for its encoders; none for NVENC's.
pub(super) struct Upload(Option<Frames>);

impl Upload {
    /// Prepares an encoder that is not open yet, and creates the frame pool
    /// for VA-API.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no memory, or if VA-API is not available.
    pub fn new(
        settings: &VideoSettings,
        format: Pixel,
        context: &mut ffmpeg::encoder::video::Video,
    ) -> Result<Self, Error> {
        if opens_with_hdr10(settings) && !unknown_hdr10(context) {
            return Err(Error::Encode("no memory for HDR10's values".into()));
        }
        if !settings.encoder.ends_with("_vaapi") {
            return Ok(Self(None));
        }
        let frames = Frames::new(format, settings.width, settings.height)?;
        // SAFETY: the context is valid and not yet open; it takes its own
        // reference to the frames.
        unsafe {
            let raw = context.as_mut_ptr();
            (*raw).pix_fmt = ffi::AVPixelFormat::AV_PIX_FMT_VAAPI;
            (*raw).hw_frames_ctx = ffi::av_buffer_ref(frames.frames);
        }
        Ok(Self(Some(frames)))
    }

    /// Blends the layer into a frame, and for VA-API also sends the frame to
    /// the encoder.
    ///
    /// Returns `None` for NVENC. The caller then sends the frame itself.
    pub fn send(
        &self,
        encoder: &mut ffmpeg::encoder::Video,
        frame: &mut frame::Video,
        layer: &Layer,
    ) -> Option<Result<(), Error>> {
        layer.blend(frame);
        self.0.as_ref().map(|frames| frames.send(encoder, frame))
    }

    /// Does nothing, because no frame waits for the encoder on Linux.
    pub fn flush(&mut self, _: &mut ffmpeg::encoder::Video) -> Result<(), Error> {
        Ok(())
    }
}

/// Whether the encoder opens with HDR10's values, all unknown, so that it
/// writes its frames': NVENC, encoding in PQ.
fn opens_with_hdr10(settings: &VideoSettings) -> bool {
    settings.encoder.ends_with("_nvenc") && settings.colors.is_some_and(|colors| colors.is_pq())
}

/// Give an encoder not yet open HDR10's values, all unknown: a mastering
/// display of zeros, as FFmpeg's NVENC reads it whether or not it says it
/// has any, and a MaxCLL and MaxFALL of 0, which say none. False without
/// memory.
fn unknown_hdr10(context: &mut ffmpeg::encoder::video::Video) -> bool {
    let zero = ffi::AVRational { num: 0, den: 1 };
    let display = ffmpeg_safe::sys::MasteringDisplay {
        display_primaries: [[zero; 2]; 3],
        white_point: [zero; 2],
        min_luminance: zero,
        max_luminance: zero,
        has_primaries: 0,
        has_luminance: 0,
    };
    let light = ffmpeg_safe::sys::ContentLightLevel {
        max_cll: 0,
        max_fall: 0,
    };
    ffmpeg_safe::put_encoder(context, display) && ffmpeg_safe::put_encoder(context, light)
}

/// Copy `from`'s HDR10 values, any it has, to `to`. False without memory.
///
/// # Safety
///
/// Both must be valid frames, `to` not `from`.
unsafe fn copy_hdr10(from: *const ffi::AVFrame, to: *mut ffi::AVFrame) -> bool {
    use ffi::AVFrameSideDataType::{
        AV_FRAME_DATA_CONTENT_LIGHT_LEVEL, AV_FRAME_DATA_MASTERING_DISPLAY_METADATA,
    };
    [
        AV_FRAME_DATA_MASTERING_DISPLAY_METADATA,
        AV_FRAME_DATA_CONTENT_LIGHT_LEVEL,
    ]
    .into_iter()
    .all(|kind| {
        // SAFETY: as the caller says; the side data FFmpeg makes is as big
        // as the one copied, and neither overlaps the other.
        unsafe {
            let side = ffi::av_frame_get_side_data(from, kind);
            if side.is_null() {
                return true;
            }
            let copy = ffi::av_frame_new_side_data(to, kind, (*side).size);
            if copy.is_null() {
                return false;
            }
            ptr::copy_nonoverlapping((*side).data, (*copy).data, (*side).size);
            true
        }
    })
}

/// A pool of frames in the memory of the GPU, for VA-API.
pub struct Frames {
    device: *mut ffi::AVBufferRef,
    pub frames: *mut ffi::AVBufferRef,
}

impl Drop for Frames {
    fn drop(&mut self) {
        // SAFETY: both references were taken in `new`, and are released once.
        unsafe {
            ffi::av_buffer_unref(&mut self.frames);
            ffi::av_buffer_unref(&mut self.device);
        }
    }
}

impl Frames {
    /// Creates a pool for frames of a format and a size in pixels.
    ///
    /// # Errors
    ///
    /// Returns an error if VA-API is not available.
    pub fn new(format: Pixel, width: u32, height: u32) -> Result<Self, Error> {
        // SAFETY: FFmpeg's hardware context API, each result checked
        // before use; what is made is released on drop or failure.
        unsafe {
            let mut device = ptr::null_mut();
            if ffi::av_hwdevice_ctx_create(
                &mut device,
                ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
                ptr::null(),
                ptr::null_mut(),
                0,
            ) < 0
            {
                return Err(Error::NoEncoder);
            }
            let mut frames = ffi::av_hwframe_ctx_alloc(device);
            if frames.is_null() {
                ffi::av_buffer_unref(&mut device);
                return Err(Error::NoEncoder);
            }
            let context = (*frames).data.cast::<ffi::AVHWFramesContext>();
            (*context).format = ffi::AVPixelFormat::AV_PIX_FMT_VAAPI;
            (*context).sw_format = format.into();
            (*context).width = width as i32;
            (*context).height = height as i32;
            (*context).initial_pool_size = 20;
            if ffi::av_hwframe_ctx_init(frames) < 0 {
                ffi::av_buffer_unref(&mut frames);
                ffi::av_buffer_unref(&mut device);
                return Err(Error::NoEncoder);
            }
            Ok(Self { device, frames })
        }
    }

    /// Copies a frame to the GPU, and sends it to the encoder.
    ///
    /// # Errors
    ///
    /// Returns an error if the copy or the encoding fails.
    pub fn send(
        &self,
        encoder: &mut ffmpeg::encoder::Video,
        frame: &frame::Video,
    ) -> Result<(), Error> {
        // SAFETY: a frame from the pool, filled from `frame`, given to
        // the encoder (which takes its own reference) and then freed.
        unsafe {
            let mut uploaded = ffi::av_frame_alloc();
            if uploaded.is_null() {
                return Err(Error::Encode("no memory for a frame".into()));
            }
            let result = if ffi::av_hwframe_get_buffer(self.frames, uploaded, 0) < 0
                || ffi::av_hwframe_transfer_data(uploaded, frame.as_ptr(), 0) < 0
                || !copy_hdr10(frame.as_ptr(), uploaded)
            {
                Err(Error::Encode("uploading a frame to VA-API failed".into()))
            } else {
                (*uploaded).pts = (*frame.as_ptr()).pts;
                (*uploaded).pict_type = (*frame.as_ptr()).pict_type;
                if ffi::avcodec_send_frame(encoder.as_mut_ptr(), uploaded) < 0 {
                    Err(Error::Encode("encoding with VA-API failed".into()))
                } else {
                    Ok(())
                }
            };
            ffi::av_frame_free(&mut uploaded);
            result
        }
    }
}

#[cfg(test)]
#[path = "tests/encode+linux.rs"]
mod tests;
