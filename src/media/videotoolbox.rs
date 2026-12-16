//! Zero-copy video on macOS: frames decoded by VideoToolbox stay in GPU memory
//! and gpui draws them with its `surface()` element, instead of being copied
//! to memory, converted to BGRA and uploaded again as a texture.
//!
//! gpui draws surfaces from full-range NV12 (`420f`) pixel buffers with a fixed
//! BT.601 matrix, while VideoToolbox decodes to video-range buffers in the
//! video's own matrix (usually BT.709 for HD). A `VTPixelTransferSession`
//! converts between the two on the GPU, scaling to the display size on the
//! way, into IOSurface-backed buffers from a pool.
//!
//! HDR video (PQ or HLG) goes to 10-bit BT.2020 buffers (`x420`) instead,
//! tagged with its primaries and transfer function. Plays' copy of gpui
//! (vendor/gpui) draws those with its HDR shader, brighter than SDR white
//! where the screen allows. A frame already in such a buffer, at the size
//! it shows, is drawn from its own: copying an 8K frame takes about as long
//! as it shows.
//!
//! Dolby Vision profiles 5 and 20 aren't YCbCr, so mustn't be converted:
//! their frames are only scaled, into buffers of their own format, and carry
//! the frame's reshaping (`dovi`) for gpui's Dolby Vision shader under
//! [`DOLBY_VISION_ATTACHMENT`].
//!
//! HDR decoded in software goes the same way (`Converter::upload`), to be
//! as bright: each frame is copied into a 10-bit 4:2:0 buffer in its own
//! range (by swscale, or, already 10-bit 4:2:0, rows in parallel), which
//! the session then converts as it would a VideoToolbox frame.

use std::ffi::{c_int, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{ptr, slice};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use core_foundation::base::{CFRelease, CFType, CFTypeRef, OSStatus, TCFType, kCFAllocatorDefault};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::CFData;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_video::buffer::{
    CVBufferHasAttachment, CVBufferPropagateAttachments, CVBufferRemoveAttachment,
    CVBufferSetAttachment, TCVBuffer, kCVAttachmentMode_ShouldNotPropagate,
    kCVAttachmentMode_ShouldPropagate,
};
use core_video::image_buffer::{
    CVImageBufferColorPrimaries, CVImageBufferKeys, CVImageBufferTransferFunction,
    CVImageBufferYCbCrMatrix,
};
use core_video::pixel_buffer::{
    CVPixelBuffer, CVPixelBufferGetPixelFormatType, CVPixelBufferKeys, CVPixelBufferRef,
    kCVPixelBufferLock_ReadOnly, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange, kCVPixelFormatType_OneComponent16,
};
use core_video::pixel_buffer_pool::CVPixelBufferPool;
use ffmpeg::ffi;
use ffmpeg::frame;
use ffmpeg::software::scaling;
use ffmpeg::util::color;
use ffmpeg::util::format::Pixel;
use ffmpeg_next as ffmpeg;
use rayon::prelude::*;

use super::dovi::{self, Reshaping};
use super::hdr::{self, Transfer};
use super::raw::{self, ForGpu};
use super::{picture, still};
use ffmpeg_safe::Colors;

/// The pixel buffer attachment (a `CFData` of `hdr::ShaderParams`) that
/// makes vendor/gpui draw a surface as Dolby Vision. Matches
/// `DOLBY_VISION_ATTACHMENT` in its metal_renderer.rs.
pub const DOLBY_VISION_ATTACHMENT: &str = "PlaysDolbyVision";
/// The pixel buffer attachment (a `CFNumber`) with the gamma vendor/gpui
/// draws a surface with. Matches `GAMMA_ATTACHMENT` in its metal_renderer.rs.
pub(super) const GAMMA_ATTACHMENT: &str = "PlaysGamma";
/// The pixel buffer attachment (a `CFNumber`) with the brightest an HDR
/// surface's video gets, in nits (`hdr::peak_nits`), which vendor/gpui tone
/// maps to. Matches `PEAK_ATTACHMENT` in its metal_renderer.rs.
pub const PEAK_ATTACHMENT: &str = "PlaysPeak";
/// The pixel buffer attachment (`CFData`) that makes a 16-bit one-plane
/// buffer ProRes RAW's mosaic, with how gpui develops it (`ForGpu`'s
/// params). Matches `RAW_ATTACHMENT` in its metal_renderer.rs.
pub const RAW_ATTACHMENT: &str = "PlaysRaw";
/// The pixel buffer attachment (a `CFData` of `gpui::SceneCurve::to_bytes`)
/// with HDR10+'s curve for an HDR surface's scene, which vendor/gpui tone
/// maps by. Matches `SCENE_CURVE_ATTACHMENT` in its metal_renderer.rs.
pub const SCENE_CURVE_ATTACHMENT: &str = "PlaysSceneCurve";
/// The pixel buffer attachment (a `CFData` of `gpui::ShotCurve::to_bytes`)
/// with Dolby Vision's curve for an HDR surface's shot, which vendor/gpui
/// tone maps by. Matches `SHOT_CURVE_ATTACHMENT` in its metal_renderer.rs.
pub const SHOT_CURVE_ATTACHMENT: &str = "PlaysShotCurve";
/// The pixel buffer attachment (a `CFNumber` of `gpui::ToneCurve::number`)
/// with which of Plays' curves vendor/gpui tone maps an HDR surface by
/// where neither of its video's own does. Matches `TONE_CURVE_ATTACHMENT`
/// in its metal_renderer.rs.
pub const TONE_CURVE_ATTACHMENT: &str = "PlaysToneCurve";

type VTPixelTransferSessionRef = *mut c_void;

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    fn VTPixelTransferSessionCreate(
        allocator: *const c_void,
        session: *mut VTPixelTransferSessionRef,
    ) -> OSStatus;
    fn VTPixelTransferSessionTransferImage(
        session: VTPixelTransferSessionRef,
        source: CVPixelBufferRef,
        destination: CVPixelBufferRef,
    ) -> OSStatus;
    fn VTPixelTransferSessionInvalidate(session: VTPixelTransferSessionRef);
    pub(crate) fn VTSessionSetProperty(
        session: CFTypeRef,
        key: CFStringRef,
        value: CFTypeRef,
    ) -> OSStatus;

    static kVTPixelTransferPropertyKey_DestinationYCbCrMatrix: CFStringRef;
    static kVTPixelTransferPropertyKey_RealTime: CFStringRef;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferGetIOSurface(buffer: CVPixelBufferRef) -> *const c_void;
}

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    fn IOSurfaceGetAllocSize(surface: *const c_void) -> usize;
}

/// A decoded picture in GPU memory, in the format gpui's `surface()` draws.
#[derive(Clone)]
pub struct Surface {
    buffer: CVPixelBuffer,
    id: u64,
    hdr: bool,
    /// How an HDR frame's samples encode light; none for Dolby Vision.
    transfer: Option<Transfer>,
    /// Dolby Vision's reshaping, which gpui's own shader does as it draws.
    reshaping: Option<Arc<Reshaping>>,
    /// The brightest its video gets, in nits, if anything says.
    peak_nits: Option<f32>,
    /// HDR10+'s curve for its scene, if it gives one.
    scene_curve: Option<hdr::SceneCurve>,
    /// Dolby Vision's curve for its shot, if its RPU gives one: shared, as
    /// it's big for a surface cloned to be drawn.
    shot_curve: Option<Arc<hdr::ShotCurve>>,
    /// ProRes RAW's frame, if the buffer is its mosaic, which gpui
    /// develops as it draws it, kept to develop on the CPU for a
    /// screenshot.
    raw: Option<Arc<raw::Kept>>,
}

// SAFETY: CoreVideo buffers are reference counted thread-safely, and nothing
// writes to the pixels once they're decoded, uploaded or transferred, nor
// to their attachments, set as they're made, before they're shared. Those
// written later are written on the main thread alone, and CoreVideo locks
// attachments: the gamma, the video's own curves and Plays' curve, by
// `for_drawing`, only when they changed since it was made, as it paints,
// which stops while Picture in Picture hands the buffer to AVKit; and the
// clean aperture, by Picture in Picture's scaler (`Scaler::scale` in
// src/pip/mod+macos.rs), for as long as it scales the buffer, then put back.
unsafe impl Send for Surface {}
// SAFETY: as for `Send`.
unsafe impl Sync for Surface {}

impl Surface {
    /// Unique for the life of the process (pooled buffers are reused, so the
    /// buffer's address isn't).
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Its width and height in pixels: as developed, for ProRes RAW's
    /// mosaic.
    pub fn size(&self) -> (u32, u32) {
        if let Some(raw) = &self.raw {
            return raw.size;
        }
        (
            self.buffer.get_width() as u32,
            self.buffer.get_height() as u32,
        )
    }

    /// The buffer as it is, tagged with its colors: for Picture in
    /// Picture, and to read back in tests. ProRes RAW's mosaic, which only
    /// gpui develops, for one of its frames.
    pub fn buffer(&self) -> &CVPixelBuffer {
        &self.buffer
    }

    /// How many bytes it takes: its IOSurface's, as allocated, else its
    /// buffer's.
    pub fn bytes(&self) -> usize {
        let raw = self.buffer.as_concrete_TypeRef();
        // SAFETY: the buffer is valid while it's held, and the surface it's
        // on, if it's on one, with it.
        let surface = unsafe { CVPixelBufferGetIOSurface(raw) };
        if surface.is_null() {
            self.buffer.get_data_size()
        } else {
            // SAFETY: as above.
            unsafe { IOSurfaceGetAllocSize(surface) }
        }
    }

    /// Whether it's ProRes RAW's mosaic, which only gpui develops.
    pub fn is_raw(&self) -> bool {
        self.raw.is_some()
    }

    /// The frame's reshaping, if it is Dolby Vision: only gpui's own
    /// shader shows it right as it is.
    pub fn reshaping(&self) -> Option<&Reshaping> {
        self.reshaping.as_deref()
    }

    /// The gamma it is drawn with now, for its kind of video.
    pub fn gamma(&self) -> f32 {
        picture::gamma(self.hdr)
    }

    /// The buffer to draw now, with the current gamma for its kind of video
    /// attached, HDR10+'s curve for its scene and Dolby Vision's for its
    /// shot while `tone` follows them, and the curve of Plays' it gives: as
    /// it was made, else set again as it's drawn, so a change shows at
    /// once, paused surfaces included.
    pub fn for_drawing(&self, tone: hdr::ToneMapping) -> CVPixelBuffer {
        let gamma = self.gamma();
        if attached_gamma(&self.buffer) != Some(gamma) {
            tag_gamma(&self.buffer, gamma);
        }
        if self.hdr && attached_tone_curve(&self.buffer) != Some(tone.curve) {
            tag_tone_curve(&self.buffer, tone.curve);
        }
        let on = tone.own;
        if let Some(curve) = &self.scene_curve
            && has_attachment(&self.buffer, SCENE_CURVE_ATTACHMENT) != on
        {
            tag_scene_curve(&self.buffer, on.then_some(curve));
        }
        if let Some(curve) = self.shot_curve.as_deref()
            && has_attachment(&self.buffer, SHOT_CURVE_ATTACHMENT) != on
        {
            tag_shot_curve(&self.buffer, on.then_some(curve));
        }
        self.buffer.clone()
    }

    /// Its samples, read back from GPU memory into a frame tagged with the
    /// colors they're drawn in: for a screenshot of what shows. Dolby
    /// Vision's are as decoded, for its reshaping.
    pub fn read(&self) -> Result<frame::Video> {
        // ProRes RAW's, developed on the CPU, as the GPU develops it.
        if let Some(raw) = &self.raw {
            return raw.developed();
        }
        let colors = |range, space, primaries, transfer| Colors {
            range,
            space,
            primaries,
            transfer,
        };
        let transfer = match self.transfer {
            Some(Transfer::Pq) => color::TransferCharacteristic::SMPTE2084,
            Some(Transfer::Hlg) => color::TransferCharacteristic::ARIB_STD_B67,
            None => color::TransferCharacteristic::Unspecified,
        };
        let buffer = &self.buffer;
        // CoreVideo's names, as they are.
        #[allow(non_upper_case_globals)]
        let (format, colors) = match buffer.get_pixel_format() {
            // gpui draws these with BT.601's matrix.
            kCVPixelFormatType_420YpCbCr8BiPlanarFullRange => (
                Pixel::NV12,
                colors(
                    color::Range::JPEG,
                    color::Space::SMPTE170M,
                    color::Primaries::Unspecified,
                    color::TransferCharacteristic::Unspecified,
                ),
            ),
            kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange => (
                Pixel::P010LE,
                colors(
                    color::Range::MPEG,
                    color::Space::BT2020NCL,
                    color::Primaries::BT2020,
                    transfer,
                ),
            ),
            // Only Dolby Vision, in its own format.
            kCVPixelFormatType_420YpCbCr10BiPlanarFullRange => (
                Pixel::P010LE,
                colors(
                    color::Range::JPEG,
                    color::Space::BT2020NCL,
                    color::Primaries::BT2020,
                    transfer,
                ),
            ),
            format => bail!("a surface in pixel format {format:#x}"),
        };
        let status = buffer.lock_base_address(kCVPixelBufferLock_ReadOnly);
        ensure!(status == 0, "couldn't lock a pixel buffer (error {status})");
        let planes: Option<Vec<(&[u8], usize)>> = (0..2)
            // SAFETY: locked, a two-plane buffer's planes are their rows
            // times the bytes a row, which nothing writes to after the
            // transfer that filled them.
            .map(|index| unsafe {
                let base = buffer.get_base_address_of_plane(index).cast::<u8>();
                let stride = buffer.get_bytes_per_row_of_plane(index);
                let rows = buffer.get_height_of_plane(index);
                (!base.is_null()).then(|| (slice::from_raw_parts(base, stride * rows), stride))
            })
            .collect();
        let frame = planes
            .context("a pixel buffer has no memory")
            .and_then(|planes| still::frame_of(format, self.size(), &planes, colors));
        buffer.unlock_base_address(kCVPixelBufferLock_ReadOnly);
        let mut frame = frame?;
        if let Some(nits) = self.peak_nits {
            hdr::attach_peak(&mut frame, nits)?;
        }
        if let Some(curve) = &self.scene_curve {
            hdr::attach_scene_curve(&mut frame, curve)?;
        }
        if let Some(curve) = &self.shot_curve {
            hdr::attach_shot_curve(&mut frame, curve)?;
        }
        Ok(frame)
    }
}

/// Hands ProRes RAW's mosaics to gpui, which develops them as it draws
/// them. One per decoder.
#[derive(Default)]
pub struct Mosaics {
    /// Buffers for mosaics of one size.
    pool: Option<((u32, u32), CVPixelBufferPool)>,
    /// Whether the surfaces it makes may be kept.
    kept: bool,
}

impl Mosaics {
    /// Whether the surfaces it makes from now on may be kept, as long as
    /// the frame cache keeps them: each then of its own, not the pool's,
    /// which holds those given back till it's asked for another.
    pub fn set_kept(&mut self, kept: bool) {
        self.kept = kept;
    }

    /// `frame`'s mosaic as a surface gpui develops as `raw` says, its
    /// samples copied as they are.
    pub fn upload(&mut self, frame: &frame::Video, raw: &ForGpu) -> Result<Surface> {
        let (width, height) = (frame.width(), frame.height());
        let (data, stride) = ffmpeg_safe::plane(frame, 0).context("ProRes RAW has no pictures")?;
        let row = 2 * width as usize;
        // Its last row's end: none for a mosaic of no rows.
        let end = (height as usize)
            .checked_sub(1)
            .and_then(|last| stride.checked_mul(last)?.checked_add(row));
        ensure!(
            row > 0 && stride >= row && end.is_some_and(|end| data.len() >= end),
            "ProRes RAW's mosaic is short"
        );
        let format = kCVPixelFormatType_OneComponent16;
        let buffer = if self.kept {
            pixel_buffer(width, height, format)?
        } else {
            if self
                .pool
                .as_ref()
                .is_none_or(|(size, _)| *size != (width, height))
            {
                self.pool = Some(((width, height), pixel_buffer_pool(width, height, format)?));
            }
            let (_, pool) = self.pool.as_ref().expect("made above");
            pool.create_pixel_buffer()
                .map_err(|status| anyhow!("couldn't get a pixel buffer (error {status})"))?
        };
        let status = buffer.lock_base_address(0);
        ensure!(status == 0, "couldn't lock a pixel buffer (error {status})");
        // SAFETY: locked, its memory's address is read.
        let into = unsafe { buffer.get_base_address() }.cast::<u8>();
        let into_stride = buffer.get_bytes_per_row();
        let written = if into.is_null() || into_stride < row {
            Err(anyhow!("a pixel buffer has no memory for the mosaic"))
        } else {
            // SAFETY: locked, the buffer is its rows times the bytes a row,
            // each at least a row of the mosaic, which nothing else reads
            // or writes yet; the frame's rows are checked above.
            unsafe {
                for y in 0..height as usize {
                    ptr::copy_nonoverlapping(
                        data[y * stride..].as_ptr(),
                        into.add(y * into_stride),
                        row,
                    );
                }
            }
            Ok(())
        };
        buffer.unlock_base_address(0);
        written?;
        tag_raw(&buffer, &raw.params);
        tag_peak(&buffer, raw.peak_nits);
        tag_gamma(&buffer, picture::gamma(true));
        Ok(Surface {
            buffer,
            id: next_id(),
            hdr: true,
            transfer: None,
            reshaping: None,
            peak_nits: Some(raw.peak_nits),
            scene_curve: None,
            shot_curve: None,
            raw: Some(Arc::new(raw::Kept::of(frame, raw)?)),
        })
    }
}

/// A new surface's id, unique for the life of the process.
fn next_id() -> u64 {
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Converts VideoToolbox frames into surfaces, or frames decoded in
/// software. One per decoder.
pub struct Converter {
    session: TransferSession,
    /// What the session is set up for: HDR frames or not.
    hdr: Option<bool>,
    pool: Option<Pool>,
    upload: Option<Upload>,
    /// Whether the surfaces it makes may be kept.
    kept: bool,
}

/// Frames decoded in software, copied into pixel buffers for the session,
/// for frames of one format, size and range, stored one way up: by
/// swscale, or, for 8-bit or 10-bit 4:2:0 already stored top down, by
/// `to_p010`.
struct Upload {
    key: (Pixel, u32, u32, bool, bool),
    context: Option<scaling::Context>,
    pool: CVPixelBufferPool,
}

struct Pool {
    pool: CVPixelBufferPool,
    width: u32,
    height: u32,
    format: u32,
}

impl Converter {
    pub fn new() -> Result<Self> {
        Ok(Self {
            session: TransferSession::new()?,
            hdr: None,
            pool: None,
            upload: None,
            kept: false,
        })
    }

    /// Whether the surfaces it makes from now on may be kept, as long as
    /// the frame cache keeps them: each then of its own, let go of as it's
    /// dropped, not one of a pool's, which holds those given back till
    /// it's asked for another, and outlives the converter for as long as
    /// any of its own are kept.
    pub fn set_kept(&mut self, kept: bool) {
        self.kept = kept;
    }

    /// Set the session up for HDR frames or SDR ones: the matrix to convert to
    /// is the one gpui's shader for that kind of surface expects.
    fn set_hdr(&mut self, hdr: bool) -> Result<()> {
        if self.hdr == Some(hdr) {
            return Ok(());
        }
        let matrix = CFString::from(if hdr {
            CVImageBufferYCbCrMatrix::ITU_R_2020
        } else {
            CVImageBufferYCbCrMatrix::ITU_R_601_4
        });
        // SAFETY: the key is a VideoToolbox constant, which takes a string.
        unsafe {
            self.session.set(
                kVTPixelTransferPropertyKey_DestinationYCbCrMatrix,
                matrix.as_CFTypeRef(),
            )
        }
        .map_err(|status| {
            anyhow!("couldn't configure the pixel transfer session (error {status})")
        })?;
        self.hdr = Some(hdr);
        Ok(())
    }

    /// Convert a VideoToolbox frame into a `width` x `height` surface.
    pub fn convert(&mut self, frame: &frame::Video, width: u32, height: u32) -> Result<Surface> {
        // SAFETY: reading fields of a valid frame, through the pointer,
        // never a reference: it holds the file's numbers, which its Rust
        // enums may have no variant for.
        let (format, source) = unsafe {
            let raw = frame.as_ptr();
            ((*raw).format, (*raw).data[3] as CVPixelBufferRef)
        };
        if format != ffi::AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX as i32 || source.is_null() {
            bail!("not a VideoToolbox frame");
        }
        self.convert_buffer(frame, source, width, height)
    }

    /// Convert a frame decoded in software into a `width` x `height`
    /// surface, as a VideoToolbox frame is: for HDR, to show as bright; for
    /// SDR, drawn where it is, with no picture made of it in memory.
    pub fn upload(&mut self, frame: &frame::Video, width: u32, height: u32) -> Result<Surface> {
        let source = self.copy(frame)?;
        self.convert_buffer(frame, source.as_concrete_TypeRef(), width, height)
    }

    /// `frame`'s samples in a 10-bit 4:2:0 pixel buffer of its size, in its
    /// own range: only copied, if it's 8-bit or 10-bit 4:2:0 already, stored
    /// top down. One stored bottom up, swscale turns the right way up. Not
    /// into an 8-bit one, even for 8-bit samples: the session converts
    /// those on the CPU, slower than making them BGRA, and 10-bit ones on
    /// the GPU. Of its own if surfaces may be kept, as it may be one.
    fn copy(&mut self, frame: &frame::Video) -> Result<CVPixelBuffer> {
        let full_range = Colors::of_frame(frame).range == color::Range::JPEG;
        let bottom_up = ffmpeg_safe::bottom_up(frame);
        let key = (
            frame.format(),
            frame.width(),
            frame.height(),
            full_range,
            bottom_up,
        );
        if self.upload.as_ref().is_none_or(|upload| upload.key != key) {
            let (format, width, height) = (key.0, key.1, key.2);
            let context = (!P010_COPIED.contains(&format) || bottom_up)
                .then(|| {
                    scaling::Context::get(
                        format,
                        width,
                        height,
                        Pixel::P010LE,
                        width,
                        height,
                        scaling::Flags::BILINEAR,
                    )
                })
                .transpose()
                .context("creating the pixel converter")?;
            self.upload = Some(Upload {
                key,
                context,
                pool: pixel_buffer_pool(width, height, upload_format(full_range))?,
            });
        }
        let upload = self.upload.as_mut().expect("made above");
        let buffer = if self.kept {
            pixel_buffer(key.1, key.2, upload_format(full_range))?
        } else {
            upload
                .pool
                .create_pixel_buffer()
                .map_err(|status| anyhow!("couldn't get a pixel buffer (error {status})"))?
        };
        let strides = [
            c_int::try_from(buffer.get_bytes_per_row_of_plane(0))?,
            c_int::try_from(buffer.get_bytes_per_row_of_plane(1))?,
            0,
            0,
        ];
        let status = buffer.lock_base_address(0);
        ensure!(status == 0, "couldn't lock a pixel buffer (error {status})");
        // SAFETY: locked, the buffer's two planes are its rows times the
        // bytes a row, the luma and chroma planes of P010 at the frame's
        // size; the context reads `frame`'s planes, as long as their
        // strides say (either way through memory), for the format and size
        // its key holds it to.
        let made = unsafe {
            let planes = [
                buffer.get_base_address_of_plane(0).cast::<u8>(),
                buffer.get_base_address_of_plane(1).cast::<u8>(),
                ptr::null_mut(),
                ptr::null_mut(),
            ];
            if planes[..2].iter().any(|plane| plane.is_null()) {
                -1
            } else if let Some(context) = &mut upload.context {
                ffi::sws_scale(
                    context.as_mut_ptr(),
                    (*frame.as_ptr()).data.as_ptr() as *const *const u8,
                    (*frame.as_ptr()).linesize.as_ptr(),
                    0,
                    frame.height() as c_int,
                    planes.as_ptr(),
                    strides.as_ptr(),
                )
            } else {
                let plane = |index: usize| {
                    let rows = buffer.get_height_of_plane(index);
                    let stride = buffer.get_bytes_per_row_of_plane(index);
                    (
                        slice::from_raw_parts_mut(planes[index], rows * stride),
                        stride,
                    )
                };
                match to_p010(frame, plane(0), plane(1)) {
                    Some(()) => frame.height() as c_int,
                    None => -1,
                }
            }
        };
        buffer.unlock_base_address(0);
        ensure!(
            made == frame.height() as c_int,
            "copying a frame made {made} rows of {}",
            frame.height()
        );
        Ok(buffer)
    }

    /// Convert `source`, `frame`'s samples, into a `width` x `height`
    /// surface.
    fn convert_buffer(
        &mut self,
        frame: &frame::Video,
        source: CVPixelBufferRef,
        width: u32,
        height: u32,
    ) -> Result<Surface> {
        let reshaping = dovi::reshaping(frame);
        let transfer = Transfer::of(frame).filter(|_| reshaping.is_none());
        let hdr = reshaping.is_some() || transfer.is_some();
        let format = if reshaping.is_some() {
            // SAFETY: the frame keeps the buffer alive.
            let format = unsafe { CVPixelBufferGetPixelFormatType(source) };
            if format != kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
                && format != kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
            {
                bail!("Dolby Vision frames came in pixel format {format:#x}");
            }
            format
        } else if hdr {
            kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
        } else {
            kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
        };
        if reshaping.is_some() {
            tag_bt2020_pq(source);
        } else {
            tag_colors(source, frame);
        }
        self.set_hdr(hdr)?;

        // SAFETY: the frame keeps the source alive, and the surface may
        // keep it longer: nothing writes to it once decoded or uploaded.
        let source = unsafe { CVPixelBuffer::wrap_under_get_rule(source) };
        // An HDR frame as the surface would be is the surface: copying an
        // 8K frame takes about as long as it shows.
        let destination = if hdr && as_drawn(&source, format, width, height) {
            source.clone()
        } else {
            let destination = if self.kept {
                pixel_buffer(width, height, format)?
            } else {
                self.pool(width, height, format)?
                    .create_pixel_buffer()
                    .map_err(|status| anyhow!("couldn't get a pixel buffer (error {status})"))?
            };
            self.session
                .transfer(&source, &destination)
                .map_err(|status| {
                    anyhow!("converting a frame on the GPU failed (error {status})")
                })?;
            destination
        };
        if let Some(reshaping) = &reshaping {
            tag_dolby_vision(&destination, reshaping);
        } else {
            tag_converted(&source, &destination, hdr);
        }
        let peak_nits = match &reshaping {
            Some(reshaping) => reshaping.peak_nits(),
            None => hdr::peak_nits(frame),
        };
        if let Some(nits) = peak_nits {
            tag_peak(&destination, nits);
        }
        let scene_curve = reshaping
            .is_none()
            .then(|| hdr::SceneCurve::of(frame))
            .flatten();
        let tone = picture::tone_mapping();
        if let Some(curve) = scene_curve.filter(|_| tone.own) {
            tag_scene_curve(&destination, Some(&curve));
        }
        // Dolby Vision's, reshaped or on HDR10, rather than HDR10+'s.
        let shot_curve = hdr::ShotCurve::of(frame);
        if let Some(curve) = shot_curve.filter(|_| tone.own) {
            tag_shot_curve(&destination, Some(&curve));
        }
        if hdr {
            tag_tone_curve(&destination, tone.curve);
        }
        picture::offer(if shot_curve.is_some() {
            picture::Offered::DolbyVision
        } else if scene_curve.is_some() {
            picture::Offered::Hdr10Plus
        } else if hdr {
            picture::Offered::Hdr
        } else {
            picture::Offered::Sdr
        });
        tag_gamma(&destination, picture::gamma(hdr));
        Ok(Surface {
            buffer: destination,
            id: next_id(),
            hdr,
            transfer,
            reshaping: reshaping.map(Arc::new),
            peak_nits,
            scene_curve,
            shot_curve: shot_curve.map(Arc::new),
            raw: None,
        })
    }

    /// Buffers for `width` x `height` surfaces in pixel format `format`,
    /// made again when any of them changes.
    fn pool(&mut self, width: u32, height: u32, format: u32) -> Result<&CVPixelBufferPool> {
        if self
            .pool
            .as_ref()
            .is_none_or(|p| (p.width, p.height, p.format) != (width, height, format))
        {
            self.pool = Some(Pool {
                pool: pixel_buffer_pool(width, height, format)?,
                width,
                height,
                format,
            });
        }
        Ok(&self.pool.as_ref().expect("pool was just created").pool)
    }
}

/// The 10-bit 4:2:0 pixel format frames decoded in software are copied
/// into, in their own range.
fn upload_format(full_range: bool) -> u32 {
    if full_range {
        kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
    } else {
        kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
    }
}

/// What makes a pixel buffer a surface Metal uses without a copy: an
/// IOSurface behind it.
fn surface_attributes() -> [(CFString, CFType); 2] {
    let no_properties = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[]);
    [
        (
            CFString::from(CVPixelBufferKeys::IOSurfaceProperties),
            no_properties.as_CFType(),
        ),
        (
            CFString::from(CVPixelBufferKeys::MetalCompatibility),
            CFBoolean::true_value().as_CFType(),
        ),
    ]
}

/// Buffers of `width` x `height` pixels in pixel format `format`, backed by
/// IOSurfaces, so Metal can use them without a copy.
fn pixel_buffer_pool(width: u32, height: u32, format: u32) -> Result<CVPixelBufferPool> {
    let number = |n: i64| CFNumber::from(n).as_CFType();
    let mut attributes = vec![
        (
            CFString::from(CVPixelBufferKeys::PixelFormatType),
            number(format.into()),
        ),
        (
            CFString::from(CVPixelBufferKeys::Width),
            number(width.into()),
        ),
        (
            CFString::from(CVPixelBufferKeys::Height),
            number(height.into()),
        ),
    ];
    attributes.extend(surface_attributes());
    CVPixelBufferPool::new(None, Some(&CFDictionary::from_CFType_pairs(&attributes)))
        .map_err(|status| anyhow!("couldn't create a pixel buffer pool (error {status})"))
}

/// A buffer of `width` x `height` pixels in pixel format `format`, backed
/// by an IOSurface, as a pool's are, but of its own: let go of as it's
/// dropped.
fn pixel_buffer(width: u32, height: u32, format: u32) -> Result<CVPixelBuffer> {
    let attributes = CFDictionary::from_CFType_pairs(&surface_attributes());
    CVPixelBuffer::new(format, width as usize, height as usize, Some(&attributes))
        .map_err(|status| anyhow!("couldn't create a pixel buffer (error {status})"))
}

/// VideoToolbox's `VTPixelTransferSession`, which converts and scales
/// pixel buffers on the GPU, run in real time where the system knows to.
pub(crate) struct TransferSession(VTPixelTransferSessionRef);

impl TransferSession {
    pub(crate) fn new() -> Result<Self> {
        let mut session = ptr::null_mut();
        // SAFETY: `session` receives a new reference or stays null.
        let status = unsafe { VTPixelTransferSessionCreate(kCFAllocatorDefault, &mut session) };
        ensure!(
            status == 0 && !session.is_null(),
            "couldn't create a pixel transfer session (error {status})"
        );
        let session = Self(session);
        // Only a hint; older systems may not know it. SAFETY: the key is a
        // VideoToolbox constant, which takes a boolean.
        let _ = unsafe {
            session.set(
                kVTPixelTransferPropertyKey_RealTime,
                CFBoolean::true_value().as_CFTypeRef(),
            )
        };
        Ok(session)
    }

    /// Set its property `key` to `value`, which it retains.
    ///
    /// # Safety
    /// `key` must be a pixel transfer property's, and `value` a live object
    /// of the type it takes.
    pub(crate) unsafe fn set(&self, key: CFStringRef, value: CFTypeRef) -> Result<(), OSStatus> {
        // SAFETY: the session is valid until dropped, and the caller vouches
        // for the rest.
        let status = unsafe { VTSessionSetProperty(self.0, key, value) };
        if status == 0 { Ok(()) } else { Err(status) }
    }

    /// Convert or scale `source` into `destination`.
    pub(crate) fn transfer(
        &self,
        source: &CVPixelBuffer,
        destination: &CVPixelBuffer,
    ) -> Result<(), OSStatus> {
        // SAFETY: both buffers are valid, and the session until dropped.
        let status = unsafe {
            VTPixelTransferSessionTransferImage(
                self.0,
                source.as_concrete_TypeRef(),
                destination.as_concrete_TypeRef(),
            )
        };
        if status == 0 { Ok(()) } else { Err(status) }
    }
}

impl Drop for TransferSession {
    fn drop(&mut self) {
        // SAFETY: the session is valid and ours.
        unsafe {
            VTPixelTransferSessionInvalidate(self.0);
            CFRelease(self.0 as CFTypeRef);
        }
    }
}

/// Give a surface the source's color tags (primaries, transfer function and
/// HDR metadata), with the matrix the session converted to. gpui's HDR
/// shader reads them; Picture in Picture shows any surface by them.
fn tag_converted(source: &CVPixelBuffer, destination: &CVPixelBuffer, hdr: bool) {
    let matrix_key = CFString::from(CVImageBufferKeys::YCbCrMatrix);
    let matrix = CFString::from(if hdr {
        CVImageBufferYCbCrMatrix::ITU_R_2020
    } else {
        CVImageBufferYCbCrMatrix::ITU_R_601_4
    });
    // SAFETY: both buffers are valid, and nothing reads the destination yet.
    unsafe {
        if source.as_concrete_TypeRef() != destination.as_concrete_TypeRef() {
            CVBufferPropagateAttachments(
                source.as_concrete_TypeRef(),
                destination.as_concrete_TypeRef(),
            );
        }
        CVBufferSetAttachment(
            destination.as_concrete_TypeRef(),
            matrix_key.as_concrete_TypeRef(),
            matrix.as_CFTypeRef(),
            kCVAttachmentMode_ShouldPropagate,
        );
    }
}

/// The formats `to_p010` copies: 4:2:0 planes of 8 or 10 bits.
const P010_COPIED: [Pixel; 3] = [Pixel::YUV420P, Pixel::YUVJ420P, Pixel::YUV420P10LE];

/// An 8-bit or 10-bit 4:2:0 frame's planes into P010's `luma` and
/// `chroma`, each a plane and the bytes a row of it: samples in the high
/// bits of 16, the two chroma planes interleaved, rows in parallel. As
/// swscale makes them, which takes one thread longer than an 8K frame
/// lasts. Nothing where a plane can't be sliced: one stored bottom up,
/// swscale takes.
fn to_p010(
    frame: &frame::Video,
    luma: (&mut [u8], usize),
    chroma: (&mut [u8], usize),
) -> Option<()> {
    match ffmpeg_safe::depth(frame)? {
        // 8-bit samples are a quarter of 10-bit ones.
        8 => into_p010(frame, luma, chroma, |&[sample]: &[u8; 1]| {
            (u16::from(sample) << 8).to_le_bytes()
        }),
        10 => into_p010(frame, luma, chroma, |sample: &[u8; 2]| {
            (u16::from_le_bytes(*sample) << 6).to_le_bytes()
        }),
        _ => None,
    }
}

/// `frame`'s planes, of samples `N` bytes each, into P010's `luma` and
/// `chroma`, each made `high`.
fn into_p010<const N: usize>(
    frame: &frame::Video,
    luma: (&mut [u8], usize),
    chroma: (&mut [u8], usize),
    high: impl Fn(&[u8; N]) -> [u8; 2] + Sync,
) -> Option<()> {
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
    let [(y, y_stride), (u, u_stride), (v, v_stride)] = [
        ffmpeg_safe::plane(frame, 0)?,
        ffmpeg_safe::plane(frame, 1)?,
        ffmpeg_safe::plane(frame, 2)?,
    ];
    luma.0
        .par_chunks_mut(luma.1)
        .zip(y.par_chunks(y_stride))
        .take(height)
        .for_each(|(out, row)| {
            let samples = row[..N * width].as_chunks::<N>().0;
            for (out, sample) in out[..2 * width]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(samples)
            {
                *out = high(sample);
            }
        });
    chroma
        .0
        .par_chunks_mut(chroma.1)
        .zip(u.par_chunks(u_stride))
        .zip(v.par_chunks(v_stride))
        .take(chroma_height)
        .for_each(|((out, u), v)| {
            let (u, v) = (
                u[..N * chroma_width].as_chunks::<N>().0,
                v[..N * chroma_width].as_chunks::<N>().0,
            );
            let out = out[..4 * chroma_width].as_chunks_mut::<4>().0;
            for (out, (u, v)) in out.iter_mut().zip(u.iter().zip(v)) {
                let ([u0, u1], [v0, v1]) = (high(u), high(v));
                *out = [u0, u1, v0, v1];
            }
        });
    Some(())
}

/// Whether `buffer` is in `format`, `width` x `height`, BT.2020's matrix
/// and on an IOSurface: as an HDR surface of it would be.
fn as_drawn(buffer: &CVPixelBuffer, format: u32, width: u32, height: u32) -> bool {
    let matrix = CFString::from(CVImageBufferKeys::YCbCrMatrix);
    let bt2020 = CFString::from(CVImageBufferYCbCrMatrix::ITU_R_2020);
    // SAFETY: reading a valid buffer.
    let (actual, on_surface) = unsafe {
        let raw = buffer.as_concrete_TypeRef();
        (
            CVPixelBufferGetPixelFormatType(raw),
            !CVPixelBufferGetIOSurface(raw).is_null(),
        )
    };
    actual == format
        && on_surface
        && (buffer.get_width(), buffer.get_height()) == (width as usize, height as usize)
        && buffer
            .as_buffer()
            .get_attachment(&matrix, None)
            .and_then(|value| value.downcast::<CFString>())
            .is_some_and(|value| value == bt2020)
}

/// Tag a Dolby Vision buffer as BT.2020 PQ. On the source, its matrix is
/// the one the session converts to, so the transfer leaves the samples be.
/// On a surface, it tells gpui to show the light that comes out of the
/// reshaping as such.
fn tag_bt2020_pq(buffer: CVPixelBufferRef) {
    let tags = [
        (
            CVImageBufferKeys::YCbCrMatrix,
            CFString::from(CVImageBufferYCbCrMatrix::ITU_R_2020),
        ),
        (
            CVImageBufferKeys::ColorPrimaries,
            CFString::from(CVImageBufferColorPrimaries::ITU_R_2020),
        ),
        (
            CVImageBufferKeys::TransferFunction,
            CFString::from(CVImageBufferTransferFunction::SMPTE_ST_2084_PQ),
        ),
    ];
    for (key, value) in tags {
        // SAFETY: the buffer is valid, and nothing reads it during this.
        unsafe {
            CVBufferSetAttachment(
                buffer,
                CFString::from(key).as_concrete_TypeRef(),
                value.as_CFTypeRef(),
                kCVAttachmentMode_ShouldPropagate,
            );
        }
    }
}

/// Give a Dolby Vision surface its tags and the frame's reshaping.
fn tag_dolby_vision(destination: &CVPixelBuffer, reshaping: &Reshaping) {
    let buffer = destination.as_concrete_TypeRef();
    tag_bt2020_pq(buffer);
    let key = CFString::from_static_string(DOLBY_VISION_ATTACHMENT);
    let params = CFData::from_buffer(reshaping.shader_params().as_bytes());
    // SAFETY: the buffer is valid, and nothing reads it yet.
    unsafe {
        CVBufferSetAttachment(
            buffer,
            key.as_concrete_TypeRef(),
            params.as_CFTypeRef(),
            kCVAttachmentMode_ShouldNotPropagate,
        );
    }
}

/// The gamma `buffer` is drawn with, if it says.
fn attached_gamma(buffer: &CVPixelBuffer) -> Option<f32> {
    let key = CFString::from_static_string(GAMMA_ATTACHMENT);
    buffer
        .as_buffer()
        .get_attachment(&key, None)
        .and_then(|value| value.downcast::<CFNumber>())
        .and_then(|number| number.to_f32())
}

/// Give a surface the gamma to draw it with: as it's made, or as it's
/// drawn on the main thread, where gpui reads it, once it changed.
fn tag_gamma(destination: &CVPixelBuffer, gamma: f32) {
    let key = CFString::from_static_string(GAMMA_ATTACHMENT);
    let gamma = CFNumber::from(gamma);
    // SAFETY: the buffer is valid, and read elsewhere only as `Surface`
    // says.
    unsafe {
        CVBufferSetAttachment(
            destination.as_concrete_TypeRef(),
            key.as_concrete_TypeRef(),
            gamma.as_CFTypeRef(),
            kCVAttachmentMode_ShouldNotPropagate,
        );
    }
}

/// The curve of Plays' an HDR surface is tone mapped by where its video's
/// own aren't, if it's tagged with one.
fn attached_tone_curve(buffer: &CVPixelBuffer) -> Option<hdr::ToneCurve> {
    let key = CFString::from_static_string(TONE_CURVE_ATTACHMENT);
    let number = buffer
        .as_buffer()
        .get_attachment(&key, None)
        .and_then(|value| value.downcast::<CFNumber>())
        .and_then(|number| number.to_i32())?;
    hdr::ToneCurve::ALL
        .into_iter()
        .find(|&curve| i32::from(hdr::gpui_tone_curve(curve).number()) == number)
}

/// Give an HDR surface the curve of Plays' gpui tone maps it by where its
/// video's own don't: as it's made, or as it's drawn on the main thread,
/// where gpui reads it, once it changed.
fn tag_tone_curve(destination: &CVPixelBuffer, curve: hdr::ToneCurve) {
    let key = CFString::from_static_string(TONE_CURVE_ATTACHMENT);
    let number = CFNumber::from(i32::from(hdr::gpui_tone_curve(curve).number()));
    // SAFETY: the buffer is valid, and read elsewhere only as `Surface`
    // says.
    unsafe {
        CVBufferSetAttachment(
            destination.as_concrete_TypeRef(),
            key.as_concrete_TypeRef(),
            number.as_CFTypeRef(),
            kCVAttachmentMode_ShouldNotPropagate,
        );
    }
}

/// Make a surface ProRes RAW's mosaic, which gpui develops by `params`.
fn tag_raw(destination: &CVPixelBuffer, params: &[u8; gpui::RAW_PARAMS_SIZE]) {
    let key = CFString::from_static_string(RAW_ATTACHMENT);
    let params = CFData::from_buffer(params);
    // SAFETY: the buffer is valid, and nothing reads it yet.
    unsafe {
        CVBufferSetAttachment(
            destination.as_concrete_TypeRef(),
            key.as_concrete_TypeRef(),
            params.as_CFTypeRef(),
            kCVAttachmentMode_ShouldNotPropagate,
        );
    }
}

/// Give an HDR surface its video's peak, for gpui to tone map to.
fn tag_peak(destination: &CVPixelBuffer, nits: f32) {
    let key = CFString::from_static_string(PEAK_ATTACHMENT);
    let peak = CFNumber::from(nits);
    // SAFETY: the buffer is valid, and nothing reads it yet.
    unsafe {
        CVBufferSetAttachment(
            destination.as_concrete_TypeRef(),
            key.as_concrete_TypeRef(),
            peak.as_CFTypeRef(),
            kCVAttachmentMode_ShouldNotPropagate,
        );
    }
}

/// Whether `buffer` carries the attachment `key`.
fn has_attachment(buffer: &CVPixelBuffer, key: &'static str) -> bool {
    let key = CFString::from_static_string(key);
    // SAFETY: the buffer is valid.
    unsafe { CVBufferHasAttachment(buffer.as_concrete_TypeRef(), key.as_concrete_TypeRef()) != 0 }
}

/// Give an HDR surface HDR10+'s curve for its scene, for gpui to tone map
/// by, or take it away: as it's made, or as it's drawn on the main thread,
/// where gpui reads it, once the setting changed.
fn tag_scene_curve(destination: &CVPixelBuffer, curve: Option<&hdr::SceneCurve>) {
    let bytes = curve.map(|curve| hdr::gpui_curve(curve).to_bytes());
    tag_data(
        destination,
        SCENE_CURVE_ATTACHMENT,
        bytes.as_ref().map(|b| &b[..]),
    );
}

/// As `tag_scene_curve`, Dolby Vision's curve for its shot.
fn tag_shot_curve(destination: &CVPixelBuffer, curve: Option<&hdr::ShotCurve>) {
    let bytes = curve.map(|curve| hdr::gpui_shot_curve(curve).to_bytes());
    tag_data(
        destination,
        SHOT_CURVE_ATTACHMENT,
        bytes.as_ref().map(|b| &b[..]),
    );
}

/// Give a surface `bytes` as its attachment `key`, or take it away.
fn tag_data(destination: &CVPixelBuffer, key: &'static str, bytes: Option<&[u8]>) {
    let buffer = destination.as_concrete_TypeRef();
    let key = CFString::from_static_string(key);
    let Some(bytes) = bytes else {
        // SAFETY: the buffer is valid, and read elsewhere only as `Surface`
        // says.
        unsafe { CVBufferRemoveAttachment(buffer, key.as_concrete_TypeRef()) };
        return;
    };
    let bytes = CFData::from_buffer(bytes);
    // SAFETY: as above.
    unsafe {
        CVBufferSetAttachment(
            buffer,
            key.as_concrete_TypeRef(),
            bytes.as_CFTypeRef(),
            kCVAttachmentMode_ShouldNotPropagate,
        );
    }
}

/// Describe the frame's colors on its pixel buffer, which is what the transfer
/// session converts from. Videos that don't say which matrix they use get the
/// same guess as in software (`decoder::set_colorspace`): BT.709 for HD.
fn tag_colors(source: CVPixelBufferRef, frame: &frame::Video) {
    let matrix_key = CFString::from(CVImageBufferKeys::YCbCrMatrix);
    // SAFETY: the buffer and frame are valid; FFmpeg only sets attachments.
    unsafe {
        ffi::av_vt_pixbuf_set_attachments(ptr::null_mut(), source.cast(), frame.as_ptr());
        if CVBufferHasAttachment(source, matrix_key.as_concrete_TypeRef()) == 0 {
            let matrix = CFString::from(if frame.height() >= 720 {
                CVImageBufferYCbCrMatrix::ITU_R_709_2
            } else {
                CVImageBufferYCbCrMatrix::ITU_R_601_4
            });
            CVBufferSetAttachment(
                source,
                matrix_key.as_concrete_TypeRef(),
                matrix.as_CFTypeRef(),
                kCVAttachmentMode_ShouldPropagate,
            );
        }
    }
}

#[cfg(test)]
#[path = "tests/videotoolbox.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "tests/videotoolbox_samples.rs"]
mod samples;
