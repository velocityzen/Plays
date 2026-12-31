//! Video frames on macOS that stay in the memory of the GPU.
//!
//! VideoToolbox is the video decoder of macOS. Its frames go to gpui without a
//! copy to main memory, and gpui draws them with its `surface()` element. A
//! [`Surface`] is such a frame, and a [`Converter`] creates it:
//!
//! - SDR video keeps the samples of the decoder, in 8 or 10 bits, with their
//!   own range and matrix. gpui converts the colors when it draws them, so no
//!   sample is rounded on the way.
//! - HDR video (PQ or HLG) becomes a 10-bit surface in BT.2020. The gpui fork
//!   of Plays draws it brighter than SDR white if the screen can show that.
//! - Dolby Vision without a compatible base layer (profiles 5 and 20) is only
//!   scaled. gpui converts its colors with the metadata of each frame.
//!
//! If a frame already has a format that gpui draws and the correct size, it is
//! used directly. Otherwise it is converted and scaled on the GPU. Frames that the CPU decoded
//! are first copied into a buffer of the GPU, and then follow the same way.
//!
//! ProRes RAW video is not converted here. [`Mosaics`] passes its sensor
//! samples to gpui, which develops them.

use std::ffi::{c_int, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{ptr, slice};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use core_foundation::base::{CFRelease, CFType, CFTypeRef, OSStatus, TCFType, kCFAllocatorDefault};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::CFData;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::{CFString, CFStringRef};
use core_video::buffer::{
    CVBufferHasAttachment, CVBufferPropagateAttachments, CVBufferSetAttachment, TCVBuffer,
    kCVAttachmentMode_ShouldNotPropagate, kCVAttachmentMode_ShouldPropagate,
};
use core_video::image_buffer::{
    CVImageBufferColorPrimaries, CVImageBufferKeys, CVImageBufferTransferFunction,
    CVImageBufferYCbCrMatrix,
};
use core_video::pixel_buffer::{
    CVPixelBuffer, CVPixelBufferGetPixelFormatType, CVPixelBufferKeys, CVPixelBufferRef,
    kCVPixelBufferLock_ReadOnly, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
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
use super::hdr::{self, Primaries, Transfer};
use super::picture::Look;
use super::raw::{self, ForGpu};
use super::still;
use ffmpeg_safe::Colors;

/// The name of the attachment that marks a pixel buffer as a ProRes RAW
/// mosaic.
///
/// Its value is a `CFData` with the parameters from [`ForGpu::params`]. The
/// name must be the same as `RAW_ATTACHMENT` in the Metal renderer of gpui.
pub const RAW_ATTACHMENT: &str = "PlaysRaw";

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
    /// Sets a property of a VideoToolbox session. This is a function of the
    /// VideoToolbox framework.
    ///
    /// # Safety
    ///
    /// `session` must be a valid VideoToolbox session. `key` must be a
    /// property of it, and `value` must be a valid object of the type of that
    /// property.
    pub fn VTSessionSetProperty(session: CFTypeRef, key: CFStringRef, value: CFTypeRef)
    -> OSStatus;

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

/// A decoded picture in the memory of the GPU, which the `surface()` element
/// of gpui can draw.
#[derive(Clone)]
pub struct Surface {
    buffer: CVPixelBuffer,
    id: u64,
    hdr: bool,
    /// How an HDR frame's samples encode light; none for Dolby Vision.
    transfer: Option<Transfer>,
    /// An HDR frame's primaries, as its buffer is tagged.
    primaries: Primaries,
    /// Dolby Vision's reshaping, and as gpui's own shader takes it, which
    /// does it as it draws.
    reshaping: Option<(Arc<Reshaping>, Arc<[u8; gpui::DOVI_PARAMS_SIZE]>)>,
    /// The brightest its video gets, in nits, if anything says.
    peak_nits: Option<f32>,
    /// HDR10+'s curve for its scene, if it gives one.
    scene_curve: Option<hdr::SceneCurve>,
    /// Dolby Vision's curve for its shot, if its RPU gives one: shared, as
    /// it's big for a surface cloned to be drawn.
    pub(crate) shot_curve: Option<Arc<hdr::ShotCurve>>,
    /// ProRes RAW's frame, if the buffer is its mosaic, which gpui
    /// develops as it draws it, kept to develop on the CPU for a
    /// screenshot.
    raw: Option<Arc<raw::Kept>>,
}

// SAFETY: CoreVideo buffers are reference counted thread-safely, and nothing
// writes to the pixels once they're decoded, uploaded or transferred, nor
// anything of a frame's own to their attachments, as a buffer may be
// another frame's too, shared already: how it's drawn is handed to gpui
// with the buffer (`for_drawing`), as gpui reads attachments off the main
// thread without retaining them. What a frame attaches is its colors'
// tags, CoreVideo's own constants, which live as long as the process, the
// same each time but where the user picked another color format in between,
// as which a draw may then show it. The one written later is the clean aperture, by
// Picture in Picture's scaler (`Scaler::scale` in src/pip/frames+macos.rs),
// for as long as it scales the buffer, then put back: gpui doesn't read it,
// and CoreVideo locks attachments.
unsafe impl Send for Surface {}
// SAFETY: as for `Send`.
unsafe impl Sync for Surface {}

impl Surface {
    /// Returns the id of the surface, which is unique in this process. The
    /// address of the buffer is not unique, because buffers are used again.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Returns the width and height in pixels. For ProRes RAW, this is the
    /// size of the developed picture.
    pub fn size(&self) -> (u32, u32) {
        if let Some(raw) = &self.raw {
            return raw.size;
        }
        (
            self.buffer.get_width() as u32,
            self.buffer.get_height() as u32,
        )
    }

    /// Returns the pixel buffer, with its colors as attachments.
    ///
    /// For ProRes RAW, the buffer contains the sensor samples, and only gpui
    /// can develop them.
    pub fn buffer(&self) -> &CVPixelBuffer {
        &self.buffer
    }

    /// Returns the size of the surface in memory, in bytes.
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

    /// Returns `true` if the surface contains the sensor samples of ProRes
    /// RAW, which only gpui can develop.
    pub fn is_raw(&self) -> bool {
        self.raw.is_some()
    }

    /// Returns the color conversion of a Dolby Vision frame, which gpui
    /// applies when it draws the frame. Returns `None` for other video.
    pub fn reshaping(&self) -> Option<&Reshaping> {
        self.reshaping.as_ref().map(|(reshaping, _)| &**reshaping)
    }

    /// Returns the gamma that `look` has for the surface.
    pub fn gamma(&self, look: Look) -> f32 {
        look.gamma_of(self.hdr)
    }

    /// Returns the pixel buffer, and the settings to draw it with as `look`
    /// says.
    ///
    /// The settings contain the gamma, the Dolby Vision conversion and the peak
    /// brightness of the video. If the tone mapping follows the curves in the
    /// video, they also contain the curve of the scene or the shot.
    ///
    /// Get the settings again for each drawing. A change then shows at once,
    /// also in a paused video.
    pub fn for_drawing(&self, look: Look) -> (CVPixelBuffer, gpui::SurfaceLook) {
        let tone = look.tone;
        let on = tone.own;
        let look = gpui::SurfaceLook {
            gamma: self.gamma(look),
            reshaping: self.reshaping.as_ref().map(|(_, drawn)| Arc::clone(drawn)),
            peak_nits: self.peak_nits,
            scene_curve: self.scene_curve.filter(|_| on),
            shot_curve: self.shot_curve.as_deref().filter(|_| on).copied(),
            tone_curve: tone.curve,
        };
        (self.buffer.clone(), look)
    }

    /// Copies the picture from the GPU into a frame in main memory, with its
    /// colors.
    ///
    /// The samples of Dolby Vision are returned as decoded, before the color
    /// conversion. ProRes RAW is developed on the CPU.
    ///
    /// # Errors
    ///
    /// Returns an error if the pixel format is not known, if the buffer cannot
    /// be read, or if there is not enough memory.
    pub fn read(&self) -> Result<frame::Video> {
        // ProRes RAW's, developed on the CPU, as the GPU develops it.
        if let Some(raw) = &self.raw {
            return raw.developed();
        }
        let buffer = &self.buffer;
        // CoreVideo's names, as they are.
        #[allow(non_upper_case_globals)]
        let (format, range) = match buffer.get_pixel_format() {
            kCVPixelFormatType_420YpCbCr8BiPlanarFullRange => (Pixel::NV12, color::Range::JPEG),
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange => (Pixel::NV12, color::Range::MPEG),
            kCVPixelFormatType_420YpCbCr10BiPlanarFullRange => (Pixel::P010LE, color::Range::JPEG),
            kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange => (Pixel::P010LE, color::Range::MPEG),
            format => bail!("a surface in pixel format {format:#x}"),
        };
        let matrix = DrawnMatrix::of(buffer).context("a surface has no matrix that gpui draws")?;
        let colors = Colors {
            range,
            space: matrix.space(),
            // SDR is shown as it is, whatever its primaries and curve.
            primaries: match self.primaries {
                _ if !self.hdr => color::Primaries::Unspecified,
                Primaries::DisplayP3 => color::Primaries::SMPTE432,
                Primaries::Bt709 => color::Primaries::BT709,
                Primaries::Bt2020 => color::Primaries::BT2020,
            },
            transfer: match self.transfer {
                Some(Transfer::Pq) => color::TransferCharacteristic::SMPTE2084,
                Some(Transfer::Hlg) => color::TransferCharacteristic::ARIB_STD_B67,
                None => color::TransferCharacteristic::Unspecified,
            },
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

/// Creates surfaces from ProRes RAW frames, which gpui develops when it draws
/// them. Use one for each decoder.
#[derive(Default)]
pub struct Mosaics {
    /// Buffers for mosaics of one size.
    pool: Option<((u32, u32), CVPixelBufferPool)>,
    /// Whether the surfaces it makes may be kept.
    kept: bool,
}

impl Mosaics {
    /// Sets whether the next surfaces are kept for a long time, as in the
    /// frame cache.
    ///
    /// Each of them then has its own buffer, which is released with the
    /// surface. Otherwise the buffers come from a pool, which uses them again.
    pub fn set_kept(&mut self, kept: bool) {
        self.kept = kept;
    }

    /// Copies the sensor samples of `frame` into a surface. gpui develops them
    /// with the values in `raw`.
    ///
    /// # Errors
    ///
    /// Returns an error if the samples of the frame are not complete, or if a
    /// buffer cannot be created or written.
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
        Ok(Surface {
            buffer,
            id: next_id(),
            hdr: true,
            transfer: None,
            primaries: Primaries::Bt2020,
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

/// Creates surfaces from the frames of VideoToolbox, and from frames that the
/// CPU decoded. Use one for each decoder.
pub struct Converter {
    session: TransferSession,
    /// The matrix the session converts to, once it's set.
    matrix: Option<DrawnMatrix>,
    pool: Option<Pool>,
    upload: Option<Upload>,
    /// Whether the surfaces it makes may be kept.
    kept: bool,
}

/// Frames decoded in software, copied into pixel buffers for the session,
/// for frames of one format, size and range, stored one way up: by
/// swscale, or, for 8-bit or 10-bit 4:2:0 already stored top down, by
/// `to_nv12` or `to_p010`.
struct Upload {
    key: UploadKey,
    context: Option<scaling::Context>,
    pool: CVPixelBufferPool,
}

/// The frames' format, width and height, their samples once copied, and
/// whether they're stored bottom up.
type UploadKey = (Pixel, u32, u32, Samples, bool);

impl Upload {
    fn new(key: UploadKey) -> Result<Self> {
        let (format, width, height, samples, bottom_up) = key;
        let made = if samples.deep {
            Pixel::P010LE
        } else {
            Pixel::NV12
        };
        let context = (!COPIED.contains(&format) || bottom_up)
            .then(|| {
                scaling::Context::get(
                    format,
                    width,
                    height,
                    made,
                    width,
                    height,
                    scaling::Flags::BILINEAR,
                )
            })
            .transpose()
            .context("creating the pixel converter")?;
        Ok(Self {
            key,
            context,
            pool: pixel_buffer_pool(width, height, samples.format())?,
        })
    }
}

/// How the samples of a 4:2:0 pixel buffer in two planes code a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Samples {
    /// 10 bits, in the high ones of 16, not 8.
    deep: bool,
    full_range: bool,
}

impl Samples {
    /// The pixel format of a buffer of such samples.
    fn format(self) -> u32 {
        match (self.deep, self.full_range) {
            (false, false) => kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            (false, true) => kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
            (true, false) => kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
            (true, true) => kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
        }
    }

    /// Those as near as they come to a buffer's in the pixel format
    /// `source`, of any chroma: the session then stretches no code to fit
    /// others, which would leave uneven steps between them.
    fn nearest(source: u32) -> Self {
        let any_of = |formats: [&[u8; 4]; 3]| formats.contains(&&source.to_be_bytes());
        let eight_bit_full = any_of([b"420f", b"422f", b"444f"]);
        Self {
            deep: !eight_bit_full && !any_of([b"420v", b"422v", b"444v"]),
            full_range: eight_bit_full || any_of([b"xf20", b"xf22", b"xf44"]),
        }
    }
}

/// Whose a frame's pixel buffer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    /// The decoder's, which uses it again once it's let go of.
    Decoder,
    /// The converter's, that a frame in memory was copied into.
    Converter,
}

struct Pool {
    pool: CVPixelBufferPool,
    width: u32,
    height: u32,
    format: u32,
}

impl Converter {
    /// Creates a converter.
    ///
    /// # Errors
    ///
    /// Returns an error if the system cannot create the session that converts
    /// on the GPU.
    pub fn new() -> Result<Self> {
        Ok(Self {
            session: TransferSession::new()?,
            matrix: None,
            pool: None,
            upload: None,
            kept: false,
        })
    }

    /// Sets whether the next surfaces are kept for a long time, as in the
    /// frame cache.
    ///
    /// Each of them then has its own buffer, which is released with the
    /// surface. Otherwise the buffers come from a pool. The pool uses them
    /// again, and stays in memory as long as one of them is in use.
    pub fn set_kept(&mut self, kept: bool) {
        self.kept = kept;
    }

    /// Have the session convert to `matrix`.
    fn set_matrix(&mut self, matrix: DrawnMatrix) -> Result<()> {
        if self.matrix == Some(matrix) {
            return Ok(());
        }
        // SAFETY: the key is a VideoToolbox constant, which takes a string.
        unsafe {
            self.session.set(
                kVTPixelTransferPropertyKey_DestinationYCbCrMatrix,
                matrix.tag().as_CFTypeRef(),
            )
        }
        .map_err(|status| {
            anyhow!("couldn't configure the pixel transfer session (error {status})")
        })?;
        self.matrix = Some(matrix);
        Ok(())
    }

    /// Converts a frame of VideoToolbox into a surface with this width and
    /// height in pixels.
    ///
    /// # Errors
    ///
    /// Returns an error if the frame does not come from VideoToolbox, or if
    /// the conversion fails.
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
        self.convert_buffer(frame, (source, Holder::Decoder), width, height)
    }

    /// Converts a frame that the CPU decoded into a surface with this width
    /// and height in pixels.
    ///
    /// HDR video is then as bright as the video from VideoToolbox, and SDR
    /// video needs no BGRA picture in main memory.
    ///
    /// # Errors
    ///
    /// Returns an error if the frame cannot be copied to a buffer of the GPU,
    /// or if the conversion fails.
    pub fn upload(&mut self, frame: &frame::Video, width: u32, height: u32) -> Result<Surface> {
        let source = self.copy(frame)?;
        let source = (source.as_concrete_TypeRef(), Holder::Converter);
        self.convert_buffer(frame, source, width, height)
    }

    /// `frame`'s samples in a 4:2:0 pixel buffer of its size, in its own
    /// range, of 8 bits for SDR of 8 bits, else of 10: only copied, if it's
    /// 8-bit or 10-bit 4:2:0 already, stored top down. One stored bottom up,
    /// swscale turns the right way up. Of its own if surfaces may be kept,
    /// as it may be one.
    fn copy(&mut self, frame: &frame::Video) -> Result<CVPixelBuffer> {
        let hdr = Transfer::of(frame).is_some() || dovi::reshaping(frame).is_some();
        let samples = Samples {
            deep: hdr || ffmpeg_safe::depth(frame) != Some(8),
            full_range: Colors::of_frame(frame).range == color::Range::JPEG,
        };
        let bottom_up = ffmpeg_safe::bottom_up(frame);
        let key = (
            frame.format(),
            frame.width(),
            frame.height(),
            samples,
            bottom_up,
        );
        if self.upload.as_ref().is_none_or(|upload| upload.key != key) {
            self.upload = Some(Upload::new(key)?);
        }
        let upload = self.upload.as_mut().expect("made above");
        let buffer = if self.kept {
            pixel_buffer(key.1, key.2, samples.format())?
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
        // bytes a row, the luma and chroma planes of NV12 or P010 at the
        // frame's size; the context reads `frame`'s planes, as long as their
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
                let copied = if samples.deep {
                    to_p010(frame, plane(0), plane(1))
                } else {
                    to_nv12(frame, plane(0), plane(1))
                };
                match copied {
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

    /// Convert `source`, a buffer with `frame`'s samples and whose it is,
    /// into a `width` x `height` surface.
    fn convert_buffer(
        &mut self,
        frame: &frame::Video,
        (source, holder): (CVPixelBufferRef, Holder),
        width: u32,
        height: u32,
    ) -> Result<Surface> {
        let reshaping = dovi::reshaping(frame);
        let transfer = Transfer::of(frame).filter(|_| reshaping.is_none());
        let hdr = reshaping.is_some() || transfer.is_some();
        // SAFETY: the frame keeps the buffer alive.
        let source_format = unsafe { CVPixelBufferGetPixelFormatType(source) };
        // What it's converted to where it isn't drawn as it is.
        let format = if reshaping.is_some() {
            if source_format != kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
                && source_format != kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
            {
                bail!("Dolby Vision frames came in pixel format {source_format:#x}");
            }
            source_format
        } else if hdr {
            kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
        } else {
            Samples::nearest(source_format).format()
        };
        if reshaping.is_some() {
            tag_bt2020_pq(source);
        } else {
            tag_colors(source, frame);
        }

        // SAFETY: the frame keeps the source alive, and the surface may
        // keep it longer: nothing writes to it once decoded or uploaded.
        let source = unsafe { CVPixelBuffer::wrap_under_get_rule(source) };
        // A frame as the surface would be is the surface: copying an 8K
        // frame takes about as long as it shows. Not an SDR one that may be
        // kept, which the decoder's pool would hold on to once it's let go
        // of: a copy of it is.
        let drawn = as_drawn(&source, format, width, height)
            .filter(|matrix| !hdr || *matrix == DrawnMatrix::Bt2020);
        let copied = !hdr && self.kept && holder == Holder::Decoder;
        let destination = if let Some(matrix) = drawn {
            if copied {
                let destination = pixel_buffer(width, height, format)?;
                copy_planes(&source, &destination)?;
                tag_converted(&source, &destination, matrix);
                destination
            } else {
                source.clone()
            }
        } else {
            let matrix = if hdr {
                DrawnMatrix::Bt2020
            } else {
                DrawnMatrix::of(&source).unwrap_or(DrawnMatrix::Bt709)
            };
            self.set_matrix(matrix)?;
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
            if reshaping.is_some() {
                tag_bt2020_pq(destination.as_concrete_TypeRef());
            } else {
                tag_converted(&source, &destination, matrix);
            }
            destination
        };
        let peak_nits = match &reshaping {
            Some(reshaping) => reshaping.peak_nits(),
            None => hdr::peak_nits(frame),
        };
        let scene_curve = reshaping
            .is_none()
            .then(|| hdr::SceneCurve::of(frame))
            .flatten();
        // Dolby Vision's, reshaped or on HDR10, rather than HDR10+'s.
        let shot_curve = hdr::ShotCurve::of(frame);
        Ok(Surface {
            buffer: destination,
            id: next_id(),
            hdr,
            transfer,
            primaries: if reshaping.is_some() {
                Primaries::Bt2020
            } else {
                Primaries::of(frame)
            },
            reshaping: reshaping.map(|reshaping| {
                let params = reshaping.shader_params();
                let drawn = params.as_bytes().try_into().expect("as long, always");
                (Arc::new(reshaping), Arc::new(drawn))
            }),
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

/// Buffers of `width` x `height` pixels in pixel format `format`, backed by
/// IOSurfaces, so Metal can use them without a copy.
fn pixel_buffer_pool(width: u32, height: u32, format: u32) -> Result<CVPixelBufferPool> {
    filters::pixel_buffer_pool((format, width as usize, height as usize))
        .map_err(|err| anyhow!(err))
}

/// A buffer of `width` x `height` pixels in pixel format `format`, backed
/// by an IOSurface, as a pool's are, but of its own: let go of as it's
/// dropped.
fn pixel_buffer(width: u32, height: u32, format: u32) -> Result<CVPixelBuffer> {
    let no_properties = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[]);
    let attributes = CFDictionary::from_CFType_pairs(&[
        (
            CFString::from(CVPixelBufferKeys::IOSurfaceProperties),
            no_properties.as_CFType(),
        ),
        (
            CFString::from(CVPixelBufferKeys::MetalCompatibility),
            CFBoolean::true_value().as_CFType(),
        ),
    ]);
    CVPixelBuffer::new(format, width as usize, height as usize, Some(&attributes))
        .map_err(|status| anyhow!("couldn't create a pixel buffer (error {status})"))
}

/// A `VTPixelTransferSession` of VideoToolbox, which converts and scales pixel
/// buffers on the GPU.
pub struct TransferSession(VTPixelTransferSessionRef);

impl TransferSession {
    /// Creates a session, and requests that it works in real time.
    ///
    /// # Errors
    ///
    /// Returns an error if the system cannot create the session.
    pub fn new() -> Result<Self> {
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

    /// Sets the property `key` of the session to `value`. The session keeps a
    /// reference to the value.
    ///
    /// # Errors
    ///
    /// Returns the status of VideoToolbox if it does not accept the property.
    ///
    /// # Safety
    ///
    /// `key` must be a property of a pixel transfer session. `value` must be a
    /// valid object of the type of that property.
    pub unsafe fn set(&self, key: CFStringRef, value: CFTypeRef) -> Result<(), OSStatus> {
        // SAFETY: the session is valid until dropped, and the caller vouches
        // for the rest.
        let status = unsafe { VTSessionSetProperty(self.0, key, value) };
        if status == 0 { Ok(()) } else { Err(status) }
    }

    /// Copies `source` into `destination`, and converts and scales it to the
    /// format and size of `destination`.
    ///
    /// # Errors
    ///
    /// Returns the status of VideoToolbox if the conversion fails.
    pub fn transfer(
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

/// The matrices gpui draws a surface by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DrawnMatrix {
    Bt601,
    Bt709,
    Bt2020,
}

impl DrawnMatrix {
    /// The one `buffer` is tagged with; none for any other, or none.
    fn of(buffer: &CVPixelBuffer) -> Option<Self> {
        let key = CFString::from(CVImageBufferKeys::YCbCrMatrix);
        let tagged = (buffer.as_buffer())
            .get_attachment(&key, None)
            .and_then(|value| value.downcast::<CFString>())?;
        [Self::Bt601, Self::Bt709, Self::Bt2020]
            .into_iter()
            .find(|matrix| matrix.tag() == tagged)
    }

    /// CoreVideo's name for it.
    fn tag(self) -> CFString {
        CFString::from(match self {
            Self::Bt601 => CVImageBufferYCbCrMatrix::ITU_R_601_4,
            Self::Bt709 => CVImageBufferYCbCrMatrix::ITU_R_709_2,
            Self::Bt2020 => CVImageBufferYCbCrMatrix::ITU_R_2020,
        })
    }

    /// FFmpeg's.
    fn space(self) -> color::Space {
        match self {
            Self::Bt601 => color::Space::SMPTE170M,
            Self::Bt709 => color::Space::BT709,
            Self::Bt2020 => color::Space::BT2020NCL,
        }
    }
}

/// Copies the planes of `source` into `destination`, a buffer of the same
/// format and size, byte for byte, rows in parallel. A transfer session
/// takes longer, and leaves other bits below the 10 of a sample than the
/// source has: without a hardware scaler, as in a virtual machine, it fills
/// them. gpui draws by all 16, so a grey would get a tint.
fn copy_planes(source: &CVPixelBuffer, destination: &CVPixelBuffer) -> Result<()> {
    let status = source.lock_base_address(kCVPixelBufferLock_ReadOnly);
    ensure!(status == 0, "couldn't lock a pixel buffer (error {status})");
    let status = destination.lock_base_address(0);
    if status != 0 {
        source.unlock_base_address(kCVPixelBufferLock_ReadOnly);
        bail!("couldn't lock a pixel buffer (error {status})");
    }
    let copied = (0..source.get_plane_count()).try_for_each(|plane| {
        let (stride, into_stride) = (
            source.get_bytes_per_row_of_plane(plane),
            destination.get_bytes_per_row_of_plane(plane),
        );
        let rows = source.get_height_of_plane(plane);
        // SAFETY: locked, both planes are their rows, as many, times the
        // bytes a row. Nothing writes to the source once it's decoded, and
        // nothing else has the destination yet.
        let (from, into) = unsafe {
            let from = source.get_base_address_of_plane(plane).cast::<u8>();
            let into = destination.get_base_address_of_plane(plane).cast::<u8>();
            if from.is_null() || into.is_null() {
                return None;
            }
            (
                slice::from_raw_parts(from, stride * rows),
                slice::from_raw_parts_mut(into, into_stride * rows),
            )
        };
        // A row of either holds the picture's, and may be longer.
        let row = stride.min(into_stride);
        into.par_chunks_mut(into_stride)
            .zip(from.par_chunks(stride))
            .for_each(|(into, from)| into[..row].copy_from_slice(&from[..row]));
        Some(())
    });
    destination.unlock_base_address(0);
    source.unlock_base_address(kCVPixelBufferLock_ReadOnly);
    copied.context("a pixel buffer has no memory")
}

/// Give a surface the source's color tags (primaries, transfer function and
/// HDR metadata), with the `matrix` the session converted to. gpui draws it
/// by them, and Picture in Picture shows it by them.
fn tag_converted(source: &CVPixelBuffer, destination: &CVPixelBuffer, matrix: DrawnMatrix) {
    let matrix_key = CFString::from(CVImageBufferKeys::YCbCrMatrix);
    // SAFETY: both buffers are valid, and nothing reads the destination yet.
    unsafe {
        CVBufferPropagateAttachments(
            source.as_concrete_TypeRef(),
            destination.as_concrete_TypeRef(),
        );
        CVBufferSetAttachment(
            destination.as_concrete_TypeRef(),
            matrix_key.as_concrete_TypeRef(),
            matrix.tag().as_CFTypeRef(),
            kCVAttachmentMode_ShouldPropagate,
        );
    }
}

/// The formats `to_p010` copies: 4:2:0 planes of 8 or 10 bits.
const COPIED: [Pixel; 3] = [Pixel::YUV420P, Pixel::YUVJ420P, Pixel::YUV420P10LE];

/// An 8-bit 4:2:0 frame's planes into NV12's `luma` and `chroma`, as
/// `to_p010` does.
fn to_nv12(
    frame: &frame::Video,
    luma: (&mut [u8], usize),
    chroma: (&mut [u8], usize),
) -> Option<()> {
    (ffmpeg_safe::depth(frame)? == 8)
        .then(|| interleaved(frame, luma, chroma, |&sample: &[u8; 1]| sample))?
}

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
        8 => interleaved(frame, luma, chroma, |&[sample]: &[u8; 1]| {
            (u16::from(sample) << 8).to_le_bytes()
        }),
        10 => interleaved(frame, luma, chroma, |sample: &[u8; 2]| {
            (u16::from_le_bytes(*sample) << 6).to_le_bytes()
        }),
        _ => None,
    }
}

/// `frame`'s planes, of samples `N` bytes each, into `luma` and `chroma`,
/// the two chroma planes interleaved, each sample `made` one of `M` bytes.
fn interleaved<const N: usize, const M: usize>(
    frame: &frame::Video,
    luma: (&mut [u8], usize),
    chroma: (&mut [u8], usize),
    made: impl Fn(&[u8; N]) -> [u8; M] + Sync,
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
            let out = out[..M * width].as_chunks_mut::<M>().0;
            for (out, sample) in out.iter_mut().zip(samples) {
                *out = made(sample);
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
            let out = out[..2 * M * chroma_width].as_chunks_mut::<M>().0;
            let pairs = out.as_chunks_mut::<2>().0;
            for (out, (u, v)) in pairs.iter_mut().zip(u.iter().zip(v)) {
                *out = [made(u), made(v)];
            }
        });
    Some(())
}

/// The matrix gpui would draw `buffer` by as it is, if it can be a surface
/// of `width` x `height` in the pixel format `format` itself: it's one, on
/// an IOSurface and tagged with a matrix gpui has.
fn as_drawn(buffer: &CVPixelBuffer, format: u32, width: u32, height: u32) -> Option<DrawnMatrix> {
    // SAFETY: reading a valid buffer.
    let (its_format, on_surface) = unsafe {
        let raw = buffer.as_concrete_TypeRef();
        (
            CVPixelBufferGetPixelFormatType(raw),
            !CVPixelBufferGetIOSurface(raw).is_null(),
        )
    };
    let fits = its_format == format
        && on_surface
        && (buffer.get_width(), buffer.get_height()) == (width as usize, height as usize);
    DrawnMatrix::of(buffer).filter(|_| fits)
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
pub mod tests;

#[cfg(test)]
#[path = "tests/videotoolbox_samples.rs"]
mod samples;
