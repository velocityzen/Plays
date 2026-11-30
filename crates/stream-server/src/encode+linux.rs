//! NVENC, which takes frames as they are scaled, and VA-API, which takes
//! them in the GPU's memory: a pool of them, each uploaded from the scaled
//! frame before it is encoded.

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
    pub fn new(
        settings: &VideoSettings,
        format: Pixel,
        context: &mut ffmpeg::encoder::video::Video,
    ) -> Result<Self, Error> {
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

    /// `frame`, with `layer` blended in where it shows, uploaded and
    /// handed to the encoder, for VA-API; none for NVENC, which is handed
    /// frames itself.
    pub fn send(
        &self,
        encoder: &mut ffmpeg::encoder::Video,
        frame: &mut frame::Video,
        layer: &Layer,
    ) -> Option<Result<(), Error>> {
        layer.blend(frame);
        self.0.as_ref().map(|frames| frames.send(encoder, frame))
    }

    /// Nothing's held back from the encoder.
    pub fn flush(&mut self, _: &mut ffmpeg::encoder::Video) -> Result<(), Error> {
        Ok(())
    }
}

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

    /// Upload `frame` and hand it to the encoder.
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
