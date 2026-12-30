//! Decodes video with FFmpeg, on the GPU if possible.
//!
//! FFmpeg uses the decoding hardware through an API of the system:
//! VideoToolbox on macOS, and VA-API, NVDEC or VDPAU on Linux. On Linux, the
//! first one that works is used. If the GPU cannot decode a stream, this crate
//! decodes it in software.
//!
//! To decode a stream:
//!
//! 1. Open a [`Decoder`] with the parameters of the stream and a [`Setup`].
//! 2. Send each packet to it with [`Decoder::send`].
//! 3. Take the frames with [`Decoder::receive`] or
//!    [`Decoder::receive_in_memory`] after each packet.
//! 4. At the end of the stream, call [`Decoder::send_eof`] and take the
//!    remaining frames.
//!
//! The modules contain more tools:
//!
//! - [`decoding`] runs a decoder on its own thread.
//! - [`pool`] keeps decoders for later use, and limits decoding in the
//!   background.
//! - [`keyframe`] finds out where decoding can continue after a seek.
//! - [`base_layer`] removes the additional layers from HEVC streams, because
//!   the GPU decodes only the first one.
//! - [`subtitles`] reads the packets of subtitle tracks.
//!
//! # Hardware decoding
//!
//! On macOS, frames can stay in GPU memory, and can be drawn from there. In
//! all other cases, copy them to main memory with [`download`].
//!
//! For AV1, FFmpeg prefers the decoder `libdav1d`, which works only in
//! software. FFmpeg also has its own AV1 decoder, which works only on the GPU.
//! This crate uses that one if the GPU can decode AV1.
//!
//! # Examples
//!
//! ```no_run
//! use std::error::Error;
//! use std::path::Path;
//!
//! use decoders::pool::{Policy, Pool};
//! use decoders::{Decoder, Setup, Threads};
//! use ffmpeg_next::{frame, media};
//!
//! /// Decodes a video file and returns the number of its frames.
//! fn count_frames(path: &Path) -> Result<usize, Box<dyn Error>> {
//!     ffmpeg_safe::init()?;
//!     let mut input = ffmpeg_safe::input_file(path)?;
//!     let stream = input.streams().best(media::Type::Video).ok_or("no video")?;
//!     let (index, parameters) = (stream.index(), stream.parameters());
//!     let setup = Setup {
//!         time_base: stream.time_base(),
//!         frame_rate: 25.0,
//!         threads: Threads::of(&parameters, 4),
//!         set_up: |_| {},
//!     };
//!     let pool = Pool::new(Policy::NONE);
//!     let mut decoder = Decoder::open(&pool, &parameters, true, setup)?;
//!     let mut frame = frame::Video::empty();
//!     let mut count = 0;
//!     for (stream, packet) in input.packets() {
//!         if stream.index() == index {
//!             decoder.send(&packet);
//!             while decoder.receive_in_memory(&mut frame) {
//!                 count += 1;
//!             }
//!         }
//!     }
//!     decoder.send_eof();
//!     while decoder.receive_in_memory(&mut frame) {
//!         count += 1;
//!     }
//!     Ok(count)
//! }
//! ```

use std::ptr;
use std::sync::OnceLock;

use ffmpeg::ffi;
use ffmpeg::{Codec, codec, frame};
use ffmpeg_next as ffmpeg;

use ffi::AVHWDeviceType as Kind;

#[cfg(target_os = "macos")]
#[path = "lib+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "lib+linux.rs"]
mod os;

/// Whether the hardware decoder keeps its reference frames after a flush.
///
/// Reference frames are the pictures that the decoder needs to decode other
/// pictures. If this is `true`, open the decoder again after a seek, unless
/// decoding continues at a keyframe that needs no earlier frames.
pub use os::KEEPS_REFERENCES;
/// Whether the hardware decodes one frame at a time, so that more than one
/// thread gives no advantage.
pub use os::ONE_AT_A_TIME;
use os::{KINDS, decodes};

pub mod base_layer;
mod decoder;
pub mod decoding;
mod error;
pub mod keyframe;
mod open;
pub mod pool;
mod prores;
pub mod subtitles;

pub use decoder::{Decoder, ERROR_LIMIT, Setup, Threads};
pub use error::{Error, Result};
pub use open::{Opening, open, open_pooled};
pub use prores::ProRes;

#[cfg(test)]
mod testing;

/// The hardware that a decoder uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hardware {
    /// The name of the API, such as "VideoToolbox" or "VA-API".
    pub api: &'static str,
    /// Whether the decoder works only on this hardware, as the AV1 decoder of
    /// FFmpeg does. A [`Decoder`] then changes to software after the first
    /// error.
    pub only: bool,
}

/// A device context, shared by the decoders of its kind, as each has a
/// reference of its own.
struct Device(*mut ffi::AVBufferRef);

// SAFETY: FFmpeg device contexts may be used from several decoders on
// different threads; we only ever hand out new references to it, which are
// counted atomically.
unsafe impl Send for Device {}
// SAFETY: as above.
unsafe impl Sync for Device {}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: our own reference, which nothing uses after this.
        unsafe { ffi::av_buffer_unref(&mut self.0) };
    }
}

/// Set, tests find no device: for a GPU that opens and then fails on frames
/// now and then, as VideoToolbox does in the virtual machine that GitHub
/// runs macOS tests in.
#[cfg(any(test, feature = "testing"))]
const NO_GPU_DECODING: &str = "PLAYS_NO_GPU_DECODING";

/// The devices of this computer that decode on the GPU.
///
/// Each device opens when it is first needed, and closes after this value and
/// all decoders that use it are dropped. A device that fails to open is not
/// tried again. Use one value for the whole app. A [`Pool`](pool::Pool) has
/// one.
#[derive(Default)]
pub struct Devices {
    /// Those opened, or that failed to open, in the order of `KINDS`.
    opened: [OnceLock<Option<Device>>; KINDS.len()],
}

impl Devices {
    fn device(&self, kind: Kind) -> Option<*mut ffi::AVBufferRef> {
        #[cfg(any(test, feature = "testing"))]
        if std::env::var_os(NO_GPU_DECODING).is_some() {
            return None;
        }
        let at = KINDS.iter().position(|&each| each == kind)?;
        self.opened[at]
            .get_or_init(|| {
                let mut device = ptr::null_mut();
                // SAFETY: `device` receives a new reference or stays null.
                let result = unsafe {
                    ffi::av_hwdevice_ctx_create(&mut device, kind, ptr::null(), ptr::null_mut(), 0)
                };
                if result < 0 || device.is_null() {
                    log::info!(
                        "{} isn't available: {}",
                        api_name(kind),
                        ffmpeg::Error::from(result)
                    );
                    None
                } else {
                    log::info!("hardware decoding with {} is available", api_name(kind));
                    Some(Device(device))
                }
            })
            .as_ref()
            .map(|device| device.0)
    }

    /// Returns a different decoder for the same codec that can use the GPU of
    /// this computer.
    ///
    /// `default` is the decoder that FFmpeg prefers. Returns `None` if
    /// `default` can use a GPU itself, or if no other decoder can. In practice,
    /// this returns the AV1 decoder of FFmpeg in place of `libdav1d`. That
    /// decoder does not work without a GPU.
    pub fn hardware_alternative(&self, default: &Codec) -> Option<Codec> {
        if KINDS.iter().any(|&kind| supports(default, kind)) {
            return None;
        }
        decoders(default.id()).find(|codec| {
            KINDS.iter().any(|&kind| {
                supports(codec, kind) && decodes(codec.id(), kind) && self.device(kind).is_some()
            })
        })
    }

    /// Returns `true` if the GPU of this computer can decode a codec, according
    /// to the system.
    ///
    /// This works before anything is decoded, for H.264, HEVC, VP9 and AV1. For
    /// all other codecs the result is `false`. Use
    /// [`prores_hardware_decodes`](Self::prores_hardware_decodes) for ProRes.
    /// On Linux, only VA-API gives this information, so the result is `false`
    /// for NVDEC and VDPAU.
    pub fn hardware_decodes(&self, id: codec::Id) -> bool {
        self.says_decodes(id, None)
    }

    /// Returns `true` if the GPU of this computer can decode a kind of ProRes,
    /// according to the system.
    ///
    /// The result is always `false` for ProRes RAW. VideoToolbox can decode it,
    /// but does not give the pictures in a format that FFmpeg supports.
    pub fn prores_hardware_decodes(&self, prores: ProRes) -> bool {
        prores != ProRes::Raw && self.says_decodes(prores.id(), Some(prores.fourcc()))
    }

    /// Whether the system says the GPU decodes `id`, of the kind `fourcc`
    /// names where it names one.
    fn says_decodes(&self, id: codec::Id, fourcc: Option<[u8; 4]>) -> bool {
        KINDS.iter().any(|&kind| {
            decoders(id).any(|codec| supports(&codec, kind))
                && (self.device(kind))
                    .is_some_and(|device| os::says_decodes(id, fourcc, kind, device))
        })
    }

    /// Connects a decoder to the GPU, and returns the name of the API.
    ///
    /// Call this before you open the decoder with `context`. Returns `None` if
    /// no hardware on this computer supports the codec.
    ///
    /// FFmpeg can still decode in software after this, for example if the GPU
    /// does not support the profile or the size of the stream.
    pub fn attach(
        &self,
        context: &mut codec::context::Context,
        codec: &Codec,
    ) -> Option<&'static str> {
        for &kind in KINDS {
            if !supports(codec, kind) {
                continue;
            }
            let Some(device) = self.device(kind) else {
                continue;
            };
            // SAFETY: the context isn't open yet, and it owns (and later frees)
            // the new reference.
            unsafe {
                let reference = ffi::av_buffer_ref(device);
                if reference.is_null() {
                    continue;
                }
                (*context.as_mut_ptr()).hw_device_ctx = reference;
            }
            return Some(api_name(kind));
        }
        None
    }
}

fn api_name(kind: Kind) -> &'static str {
    match kind {
        Kind::AV_HWDEVICE_TYPE_VIDEOTOOLBOX => "VideoToolbox",
        Kind::AV_HWDEVICE_TYPE_VAAPI => "VA-API",
        Kind::AV_HWDEVICE_TYPE_CUDA => "NVDEC",
        Kind::AV_HWDEVICE_TYPE_VDPAU => "VDPAU",
        _ => "hardware decoding",
    }
}

/// Whether `codec` can decode on `kind` devices given just a device context.
fn supports(codec: &Codec, kind: Kind) -> bool {
    let method = ffi::AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX as i32;
    (0..)
        // SAFETY: the codec pointer is static; FFmpeg returns null past the last config.
        .map_while(|i| unsafe { ffi::avcodec_get_hw_config(codec.as_ptr(), i).as_ref() })
        .any(|config| config.device_type == kind && config.methods & method != 0)
}

/// Every decoder FFmpeg has for `id`, in its order.
fn decoders(id: codec::Id) -> impl Iterator<Item = Codec> {
    let id = ffi::AVCodecID::from(id);
    let mut opaque = ptr::null_mut();
    // SAFETY: FFmpeg's codecs are static, and it returns null past the
    // last one.
    std::iter::from_fn(move || unsafe { ffi::av_codec_iterate(&mut opaque).as_ref() })
        .filter(move |codec| {
            // SAFETY: the codec is one of FFmpeg's.
            codec.id == id && unsafe { ffi::av_codec_is_decoder(*codec) } != 0
        })
        // SAFETY: as above.
        .map(|codec| unsafe { Codec::wrap(codec) })
}

/// Returns `true` if the pixels of a frame are in GPU memory.
pub fn is_hardware_frame(frame: &frame::Video) -> bool {
    // SAFETY: reading a field of a valid frame.
    unsafe { !(*frame.as_ptr()).hw_frames_ctx.is_null() }
}

/// Copies a frame from GPU memory to main memory.
///
/// The format of the copy is usually NV12, or P010 for 10-bit video. Use the
/// same `target` for each frame of a video. The function then uses its memory
/// again, which is much faster for large pictures.
///
/// # Errors
///
/// Returns [`Error::Download`] if FFmpeg cannot copy the frame.
pub fn download(source: &frame::Video, target: &mut frame::Video) -> Result<()> {
    let reused = holds_room_for(target, source);
    // SAFETY: both frames are valid; the target keeps its buffers only where
    // they fit and nothing else holds them, else is reset first so FFmpeg
    // allocates fresh ones of the right format for it.
    unsafe {
        let into = target.as_mut_ptr();
        if reused {
            // What it said of the last frame, which copying the props adds
            // to rather than replaces.
            ffi::av_frame_side_data_free(&mut (*into).side_data, &mut (*into).nb_side_data);
            ffi::av_dict_free(&mut (*into).metadata);
        } else {
            ffi::av_frame_unref(into);
        }
        let mut result = ffi::av_hwframe_transfer_data(into, source.as_ptr(), 0);
        if result < 0 && reused {
            ffi::av_frame_unref(into);
            result = ffi::av_hwframe_transfer_data(into, source.as_ptr(), 0);
        }
        if result < 0 {
            return Err(Error::Download(ffmpeg::Error::from(result)));
        }
        // Timestamps, aspect ratio and color information.
        ffi::av_frame_copy_props(target.as_mut_ptr(), source.as_ptr());
    }
    Ok(())
}

/// Whether `target` has pixels to copy GPU frame `source` into: its size,
/// in the format the GPU keeps it in, and held by nothing else.
fn holds_room_for(target: &frame::Video, source: &frame::Video) -> bool {
    // SAFETY: both frames are valid, and only read; a GPU frame's frames
    // context is an AVHWFramesContext.
    unsafe {
        let (into, from) = (target.as_ptr(), source.as_ptr());
        if (*into).buf[0].is_null() || (*from).hw_frames_ctx.is_null() {
            return false;
        }
        let frames = (*(*from).hw_frames_ctx)
            .data
            .cast::<ffi::AVHWFramesContext>();
        ((*into).width, (*into).height) == ((*from).width, (*from).height)
            && (*into).format == (*frames).sw_format as i32
            && ffi::av_frame_is_writable(into.cast_mut()) > 0
    }
}

/// Returns a name for a thread that does the task `what` for the file or
/// device `name`.
///
/// Zero characters are removed from `name`, because a thread cannot start with
/// such a name.
pub fn thread_name(what: &str, name: &str) -> String {
    format!("{what} {}", name.replace('\0', ""))
}

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/lib_hardware.rs"]
mod hardware;

#[cfg(test)]
#[path = "tests/lib_properties.rs"]
mod properties;
