//! Video decoded on the GPU through FFmpeg's hwaccel API: VideoToolbox on
//! macOS; VA-API, NVDEC (CUDA) or VDPAU on Linux, whichever works first.
//!
//! - a decoder given a device (`attach`), and FFmpeg's own AV1 decoder
//!   taken where it decodes on the GPU and FFmpeg's pick doesn't
//!   (`instead_of`)
//! - a frame on the GPU copied back to memory (`download`)
//! - which codecs the GPU decodes, as the system says (`hardware_decodes`),
//!   and which kinds of ProRes (`ProRes`, `prores_hardware_decodes`)
//! - a decoder opened on the GPU where it can, else in software, and one
//!   from a pool (`open`, `open_pooled`)
//! - a decoder from the pool that goes on in software where the GPU keeps
//!   failing, opened again after a seek where it would show pictures from
//!   before it (`Decoder`)
//! - one on a thread of its own, between a queue of packets and a queue
//!   of frames (`decoding`)
//! - decoders kept for reuse, closed apart, and background decoding let in
//!   as playback leaves room (`pool`)
//! - the keyframes a decoder kept past a flush goes on from (`keyframe`)
//! - HEVC of more than one layer kept to its base layer, which the GPU
//!   decodes alone (`base_layer`)
//! - a subtitle track's packets read into texts (`subtitles`)
//!
//! On macOS, frames can stay on the GPU and be drawn from there. Elsewhere,
//! and wherever that isn't possible, they are copied back to memory.
//!
//! FFmpeg picks libdav1d for AV1, which decodes only in software; its own
//! AV1 decoder decodes only on the GPU, and is taken instead where the GPU
//! can.

use std::collections::HashMap;
use std::ptr;
use std::sync::{Mutex, OnceLock};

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

/// Whether a hardware decoder keeps the frames it refers to itself, past a
/// flush, so that it's opened again rather than flushed.
pub use os::KEEPS_REFERENCES;
/// Whether a hardware decoder decodes a frame at a time, so that it takes
/// one thread.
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

/// The hardware a decoder decodes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hardware {
    /// Its API's name, as `attach` gives it.
    pub api: &'static str,
    /// Whether the decoder decodes only on it (FFmpeg's own AV1 decoder),
    /// so that its first error has it replaced, not a few.
    pub only: bool,
}

/// A device context, created once and shared by every decoder of its type
/// (like the ffmpeg command line tool does). Never freed.
struct Device(*mut ffi::AVBufferRef);

// SAFETY: FFmpeg device contexts may be used from several decoders on
// different threads; we only ever hand out new references to it.
unsafe impl Send for Device {}

/// Opened devices by type; `None` records a type that failed to open, so it
/// isn't retried (and doesn't log an error) for every file.
static DEVICES: OnceLock<Mutex<HashMap<u32, Option<Device>>>> = OnceLock::new();

/// Set, tests find no device: for a GPU that opens and then fails on frames
/// now and then, as VideoToolbox does in the virtual machine that GitHub
/// runs macOS tests in.
#[cfg(any(test, feature = "testing"))]
const NO_GPU_DECODING: &str = "PLAYS_NO_GPU_DECODING";

fn device(kind: Kind) -> Option<*mut ffi::AVBufferRef> {
    #[cfg(any(test, feature = "testing"))]
    if std::env::var_os(NO_GPU_DECODING).is_some() {
        return None;
    }
    let mut devices = DEVICES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    devices
        .entry(kind as u32)
        .or_insert_with(|| {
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

/// Another decoder of `default`'s codec, to decode on the GPU with where
/// `default` (FFmpeg's pick) can't and it can on this machine: FFmpeg's own
/// AV1 decoder over libdav1d. It decodes nothing without the GPU.
pub fn instead_of(default: &Codec) -> Option<Codec> {
    if KINDS.iter().any(|&kind| supports(default, kind)) {
        return None;
    }
    decoders(default.id()).find(|codec| {
        KINDS.iter().any(|&kind| {
            supports(codec, kind) && decodes(codec.id(), kind) && device(kind).is_some()
        })
    })
}

/// Whether this machine's GPU decodes `id`, as its system says before
/// anything is decoded: VideoToolbox on macOS, VA-API's profiles on Linux
/// (CUDA and VDPAU say nothing). Only where a decoder FFmpeg has for it
/// decodes there. Of H.264, HEVC, VP9 and AV1; ProRes is asked of by its
/// kinds (`prores_hardware_decodes`).
pub fn hardware_decodes(id: codec::Id) -> bool {
    says_decodes(id, None)
}

/// Whether this machine's GPU decodes `prores`, as `hardware_decodes` says
/// of the others: never RAW, which VideoToolbox says it decodes, but whose
/// pictures FFmpeg can't take from it (-12905, as no pixel format it asks
/// for is one VideoToolbox gives).
pub fn prores_hardware_decodes(prores: ProRes) -> bool {
    prores != ProRes::Raw && says_decodes(prores.id(), Some(prores.fourcc()))
}

/// Whether the system says the GPU decodes `id`, of the kind `fourcc`
/// names where it names one.
fn says_decodes(id: codec::Id, fourcc: Option<[u8; 4]>) -> bool {
    KINDS.iter().any(|&kind| {
        decoders(id).any(|codec| supports(&codec, kind))
            && device(kind).is_some_and(|device| os::says_decodes(id, fourcc, kind, device))
    })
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

/// Give an unopened decoder context a hardware device, if one supports the
/// codec on this machine. Returns the name of the API.
///
/// FFmpeg's default format negotiation then picks the hardware format, and
/// falls back to software by itself when the hardware can't take a stream
/// (an unsupported profile or size, for example).
pub fn attach(context: &mut codec::context::Context, codec: &Codec) -> Option<&'static str> {
    for &kind in KINDS {
        if !supports(codec, kind) {
            continue;
        }
        let Some(device) = device(kind) else {
            continue;
        };
        // SAFETY: the context isn't open yet, and it owns (and later frees) the
        // new reference.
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

/// Whether a decoded frame lives in GPU memory.
pub fn is_hardware_frame(frame: &frame::Video) -> bool {
    // SAFETY: reading a field of a valid frame.
    unsafe { !(*frame.as_ptr()).hw_frames_ctx.is_null() }
}

/// Copy a GPU frame into memory (usually as NV12, or P010 for 10-bit video):
/// into `target`'s own, where it was the last frame's, as it's taken and
/// faulted in at 4K sixty times a second otherwise.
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

/// A thread's name, `what` it does for the file or the device called
/// `name`: but its zeros, which a thread's name can't have, as starting
/// one so named panics.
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
