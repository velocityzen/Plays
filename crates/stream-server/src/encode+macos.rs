//! VideoToolbox, which takes each frame in an IOSurface pixel buffer from a
//! pool: one converted into it on the GPU in one pass, the subtitles'
//! layer blended in (`convert`); else one the CPU made copied into it, the
//! layer blended into it in place on the GPU where they show (`layer`).
//! Either is handed to the encoder as it is. A frame the GPU's working on
//! is held until the next is sent, so the GPU's time goes by while that
//! one's decoded. A pass that can't be made, or fails, leaves the frames
//! to the CPU from then on.

use std::ffi::c_void;
use std::ptr;

use core_foundation::base::{CFRelease, CFRetain, TCFType};
use core_video::pixel_buffer::CVPixelBuffer;
use ffmpeg::format::Pixel;
use ffmpeg::{ffi, frame};
use ffmpeg_next as ffmpeg;

use super::{OnGpu, VideoSettings};
use crate::Error;
use crate::convert::{self, Gpu, Running};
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
    /// The last frame, wrapped, while the GPU works on it.
    held: Option<(frame::Video, Work)>,
    /// The pass converting frames, made for the first.
    gpu: Pass,
}

enum Pass {
    Untried,
    Made(Box<Gpu>),
    /// It couldn't be made, or a pass failed.
    Off,
}

/// What the GPU's doing to a frame.
enum Work {
    /// Blending the layer into a frame the CPU made.
    Blend(Blend),
    /// Converting a frame, which is made on the CPU instead if that fails.
    Converted(Running, Box<OnGpu>),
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
        #[cfg(not(test))]
        let gpu = Pass::Untried;
        #[cfg(test)]
        let gpu = if super::ON_CPU.get() {
            Pass::Off
        } else {
            Pass::Untried
        };
        Ok(Self {
            frames,
            held: None,
            gpu,
        })
    }

    /// Whether the GPU converts `frame`, and if so how its samples lie,
    /// and its layout, for one in memory: the pass made for the first
    /// frame, else off from then on.
    pub fn converts(
        &mut self,
        frame: &frame::Video,
    ) -> Option<(convert::Source, Option<filters::Layout>)> {
        if let Pass::Untried = self.gpu {
            self.gpu = match Gpu::new() {
                Ok(gpu) => Pass::Made(Box::new(gpu)),
                Err(err) => {
                    log::warn!("a cast's frames are converted on the CPU: {err}");
                    Pass::Off
                }
            };
        }
        let Pass::Made(_) = self.gpu else {
            return None;
        };
        let (layout, in_memory) = match filters::pixel_buffer(frame) {
            Some(buffer) => (filters::buffer_layout(&buffer)?, false),
            None => (filters::Layout::of(frame)?, true),
        };
        let source = convert::Source::of(frame, &layout)?;
        Some((source, in_memory.then_some(layout)))
    }

    /// The GPU's pass, for tests to make it fail.
    #[cfg(test)]
    pub fn gpu(&mut self) -> Option<&mut Gpu> {
        match &mut self.gpu {
            Pass::Made(gpu) => Some(gpu),
            _ => None,
        }
    }

    /// Start converting `job` on the GPU into a pixel buffer, `layer`
    /// blended in where it shows; it's handed to the encoder when the next
    /// frame's sent. The frame held before must have been handed over.
    /// The job back where the pass couldn't start, which is off from then
    /// on.
    pub fn convert(&mut self, job: Box<OnGpu>, layer: &Layer) -> Result<(), Box<OnGpu>> {
        debug_assert!(self.held.is_none(), "the frame before is handed over");
        let Pass::Made(gpu) = &mut self.gpu else {
            return Err(job);
        };
        match start(gpu, &self.frames, &job, layer) {
            Ok((wrapped, work)) => {
                let work = match work {
                    Started::Converting(running) => Work::Converted(running, job),
                    Started::Blending(blend) => Work::Blend(blend),
                };
                self.held = Some((wrapped, work));
                Ok(())
            }
            Err(err) => {
                log::warn!("a cast's frames are converted on the CPU from now on: {err}");
                self.gpu = Pass::Off;
                Err(job)
            }
        }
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
        debug_assert!(self.held.is_none(), "the frame before is handed over");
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
        match blend {
            Some(blend) => {
                self.held = Some((wrapped, Work::Blend(blend)));
                Ok(())
            }
            None => send(encoder, &wrapped),
        }
    }

    /// Hand the encoder the frame the GPU's working on, once it's done.
    /// Where its conversion failed, the frame it was converted from back
    /// instead, to make on the CPU, and the pass off from then on.
    pub fn flush(
        &mut self,
        encoder: &mut ffmpeg::encoder::Video,
    ) -> Result<Option<Box<OnGpu>>, Error> {
        let Some((wrapped, work)) = self.held.take() else {
            return Ok(None);
        };
        match work {
            Work::Blend(blend) => {
                if let Err(err) = blend.done() {
                    log::warn!("a frame's subtitles weren't blended in: {err}");
                }
            }
            Work::Converted(running, job) => {
                if let Err(err) = running.done() {
                    log::warn!("a cast's frames are converted on the CPU from now on: {err}");
                    self.gpu = Pass::Off;
                    return Ok(Some(job));
                }
            }
        }
        send(encoder, &wrapped).map(|()| None)
    }
}

/// What's started on the GPU for a frame.
enum Started {
    Converting(Running),
    /// Converted, the pass done, the layer being blended in by its own:
    /// where the pass can't read the layer, drawn on another GPU.
    Blending(Blend),
}

/// Start converting `job` with `gpu` into a pixel buffer from `frames`,
/// `layer` blended in where it shows: the buffer, wrapped, and what's
/// running.
fn start(
    gpu: &mut Gpu,
    frames: &Frames,
    job: &OnGpu,
    layer: &Layer,
) -> Result<(frame::Video, Started), String> {
    let buffer = frames.get().map_err(|err| err.to_string())?;
    let source;
    let planes = match &job.layout {
        Some(layout) => convert::Planes::Memory(&job.source, layout),
        None => {
            source = filters::pixel_buffer(&job.source).ok_or("a frame left the GPU")?;
            convert::Planes::Buffer(&source)
        }
    };
    let over = layer.shown();
    let apart = over.as_ref().is_some_and(|over| !gpu.reads(over));
    let running = gpu.start(
        planes,
        &job.described,
        (&job.convert, &job.tone, &job.dovi, job.gamut.as_ref()),
        &buffer,
        frames.ten_bit(),
        over.as_ref().filter(|_| !apart),
    )?;
    let wrapped = stamped(&job.source, &buffer).map_err(|err| err.to_string())?;
    if !apart {
        return Ok((wrapped, Started::Converting(running)));
    }
    running.done()?;
    let blend = layer
        .blend(&buffer, frames.ten_bit())?
        .ok_or("nothing's drawn to blend")?;
    Ok((wrapped, Started::Blending(blend)))
}

/// `buffer` as a frame VideoToolbox's encoders take, at `like`'s time and
/// of its type, and nothing else of it: not its side data, which says
/// what its source was.
fn stamped(like: &frame::Video, buffer: &CVPixelBuffer) -> Result<frame::Video, Error> {
    let mut stamp = frame::Video::empty();
    stamp.set_pts(like.pts());
    stamp.set_kind(like.kind());
    stamp.set_width(buffer.get_width() as u32);
    stamp.set_height(buffer.get_height() as u32);
    wrapped(&stamp, buffer)
}

/// `frame`, a wrapped pixel buffer, handed to `encoder`, the buffer
/// tagged with the colors it codes, which its frames are made in:
/// VideoToolbox refuses to code HLG from a buffer that says none.
fn send(encoder: &mut ffmpeg::encoder::Video, frame: &frame::Video) -> Result<(), Error> {
    let mut colors = frame::Video::empty();
    // SAFETY: the encoder's context and both frames are valid, and
    // `wrapped` put `frame`'s pixel buffer in its `data[3]`.
    let tagged = unsafe {
        let context = encoder.as_ptr();
        let raw = colors.as_mut_ptr();
        // Copied as the C ints they are, not as the Rust enums bound to
        // them, as ffmpeg-safe reads them.
        let fields = [
            (
                (&raw const (*context).color_primaries).cast::<u32>(),
                (&raw mut (*raw).color_primaries).cast::<u32>(),
            ),
            (
                (&raw const (*context).color_trc).cast::<u32>(),
                (&raw mut (*raw).color_trc).cast::<u32>(),
            ),
            (
                (&raw const (*context).colorspace).cast::<u32>(),
                (&raw mut (*raw).colorspace).cast::<u32>(),
            ),
            (
                (&raw const (*context).color_range).cast::<u32>(),
                (&raw mut (*raw).color_range).cast::<u32>(),
            ),
        ];
        for (from, to) in fields {
            to.write(from.read());
        }
        let pixels = (*frame.as_ptr()).data[3].cast();
        ffi::av_vt_pixbuf_set_attachments(ptr::null_mut(), pixels, raw)
    };
    if tagged < 0 {
        return Err(Error::Encode(
            "a pixel buffer's colors weren't tagged".into(),
        ));
    }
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
