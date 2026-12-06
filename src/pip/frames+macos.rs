//! Frames made for the Picture in Picture window: turned by VideoToolbox
//! where it can, and cropped, shaped and scaled to the window on the GPU,
//! into pixel buffers of their own.

use std::ffi::{CStr, c_void};
use std::ptr;
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use core_foundation::base::{
    CFAllocatorRef, CFRelease, CFType, CFTypeRef, OSStatus, TCFType, kCFAllocatorDefault,
};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_video::buffer::{
    CVBufferGetAttachment, CVBufferPropagateAttachments, TCVBuffer,
    kCVAttachmentMode_ShouldNotPropagate, kCVAttachmentMode_ShouldPropagate,
};
use core_video::image_buffer::{
    CVImageBufferKeys, kCVImageBufferCleanApertureHeightKey,
    kCVImageBufferCleanApertureHorizontalOffsetKey, kCVImageBufferCleanApertureVerticalOffsetKey,
    kCVImageBufferCleanApertureWidthKey, kCVImageBufferTransferFunction_ITU_R_2100_HLG,
    kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ, kCVImageBufferYCbCrMatrix_ITU_R_709_2,
    kCVImageBufferYCbCrMatrix_ITU_R_2020,
};
use core_video::pixel_buffer::{
    CVPixelBuffer, CVPixelBufferKeys, CVPixelBufferRef, kCVPixelFormatType_32BGRA,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
};
use core_video::pixel_buffer_pool::CVPixelBufferPool;
use gpui::{OffscreenRenderer, RenderImage};
use subtitles::render::{paint_cues, picture_painter};

use super::ffi::{
    VTPixelTransferSessionCreate, VTPixelTransferSessionInvalidate,
    VTPixelTransferSessionTransferImage, VTSessionSetProperty,
    kVTPixelTransferPropertyKey_RealTime, kVTPixelTransferPropertyKey_ScalingMode,
    kVTScalingMode_CropSourceToCleanAperture, symbol,
};
use crate::block::framing::Framing;
use crate::media::Orientation;
use crate::media::dovi::Reshaping;
use crate::media::hdr::Transfer;
use crate::pip::Subtitles;
use crate::pip::compose::{Composer, Layout, Work, Ycc};

/// A buffer's color tag under `key`, if it has one.
fn tag(buffer: &CVPixelBuffer, key: CVImageBufferKeys) -> Option<CFString> {
    let key = CFString::from(key);
    // SAFETY: the buffer is valid; an attachment is got, not copied, and
    // these tags are strings.
    unsafe {
        let value = CVBufferGetAttachment(
            buffer.as_concrete_TypeRef(),
            key.as_concrete_TypeRef(),
            ptr::null_mut(),
        );
        (!value.is_null()).then(|| CFString::wrap_under_get_rule(value.cast()))
    }
}

/// The HDR signal a buffer is tagged with, if any.
fn transfer_of(buffer: &CVPixelBuffer) -> Option<Transfer> {
    let transfer = tag(buffer, CVImageBufferKeys::TransferFunction)?;
    // SAFETY: reading CoreVideo's constants.
    let (pq, hlg) = unsafe {
        (
            CFString::wrap_under_get_rule(kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ),
            CFString::wrap_under_get_rule(kCVImageBufferTransferFunction_ITU_R_2100_HLG),
        )
    };
    if transfer == pq {
        Some(Transfer::Pq)
    } else if transfer == hlg {
        Some(Transfer::Hlg)
    } else {
        None
    }
}

impl Layout {
    /// How `buffer`'s samples lie, if the GPU can make frames of it.
    fn of(buffer: &CVPixelBuffer) -> Option<Self> {
        let matrix = tag(buffer, CVImageBufferKeys::YCbCrMatrix);
        // SAFETY: reading CoreVideo's constants.
        let (bt709, bt2020) = unsafe {
            (
                CFString::wrap_under_get_rule(kCVImageBufferYCbCrMatrix_ITU_R_709_2),
                CFString::wrap_under_get_rule(kCVImageBufferYCbCrMatrix_ITU_R_2020),
            )
        };
        let weights = |default| match &matrix {
            Some(matrix) if *matrix == bt709 => Ycc::BT709,
            Some(matrix) if *matrix == bt2020 => Ycc::BT2020,
            Some(_) => Ycc::BT601,
            None => default,
        };
        let ycc = |bits, full_range, default| {
            let (kr, kb) = weights(default);
            Ycc {
                kr,
                kb,
                bits,
                full_range,
                shift: if bits > 8 { 16 - bits } else { 0 },
            }
        };
        #[allow(non_upper_case_globals)]
        match buffer.get_pixel_format() {
            kCVPixelFormatType_32BGRA => Some(Self::Bgra),
            kCVPixelFormatType_420YpCbCr8BiPlanarFullRange => {
                Some(Self::Planes8(ycc(8, true, Ycc::BT601)))
            }
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange => {
                Some(Self::Planes8(ycc(8, false, Ycc::BT709)))
            }
            kCVPixelFormatType_420YpCbCr10BiPlanarFullRange => {
                Some(Self::Planes16(ycc(10, true, Ycc::BT2020)))
            }
            kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange => {
                Some(Self::Planes16(ycc(10, false, Ycc::BT2020)))
            }
            _ => None,
        }
    }
}

/// Turning frames with VideoToolbox, once it's known whether it can.
pub(super) enum Turning {
    Unknown,
    Gpu(Turner),
    /// It can't (before macOS 13): frames turn as they're made (`compose`).
    AsMade,
}

/// `pair` as it is, or the other way round if `orientation` is sideways.
fn across<T>(orientation: Orientation, (a, b): (T, T)) -> (T, T) {
    if orientation.sideways() {
        (b, a)
    } else {
        (a, b)
    }
}

/// Frames made to show in the Picture in Picture window as the block shows
/// them: cropped and at its shape, scaled to the window's size in pixels
/// once it is open, Dolby Vision reshaped, with gamma bent and the
/// subtitles showing laid over.
#[derive(Default)]
pub(super) struct Fitting {
    /// The window's content width and height in points, and its scale.
    pub(super) window: Option<(f64, f64, f64)>,
    /// The size the subtitles showing are drawn at, if any are.
    subtitles: Option<(u32, u32)>,
    /// Where frames are made, once one is.
    gpu: Option<Gpu>,
    /// Frames scaled to fit.
    scaled: Buffers,
    /// Frames made from them, to hand over.
    made: Buffers,
    scaler: Option<Scaler>,
}

/// The GPU frames are made on: gpui's renderer, drawing the subtitles off
/// screen, and a composer laying them over frames with the rest.
struct Gpu {
    renderer: OffscreenRenderer,
    composer: Composer,
    /// The bitmaps of the subtitles last drawn, which the renderer keeps
    /// until they're let go of.
    images: Vec<Arc<RenderImage>>,
}

impl Fitting {
    /// The size frames of `picture` size (as they show, turned) go at,
    /// framed so: at the shape the block shows them, as big as the window
    /// shows them, in pixels, so they are as sharp; until it is open, as
    /// tall as what is kept of them.
    pub(super) fn size(&self, picture: (u32, u32), framing: &Framing) -> (u32, u32) {
        let (width, height) = framing.size;
        if picture.0 == 0 || picture.1 == 0 || width <= 0.0 || height <= 0.0 {
            return picture;
        }
        let (width, height) = (f64::from(width), f64::from(height));
        let fit = match self.window {
            Some((across, down, scale)) => (across * scale / width).min(down * scale / height),
            None => f64::from(picture.1) * f64::from(framing.kept().1) / height,
        };
        let side = |length: f64| (length * fit).round().max(1.0) as u32;
        (side(width), side(height))
    }

    /// Lay these subtitles, drawn at the size frames go at, over them from
    /// now on, or none.
    pub(super) fn set_subtitles(&mut self, subtitles: Option<Subtitles>) {
        self.subtitles = None;
        let Some(subtitles) = subtitles else {
            if let Some(gpu) = &mut self.gpu {
                gpu.keep_images(Vec::new());
            }
            return;
        };
        match self.draw(subtitles) {
            Ok(size) => self.subtitles = Some(size),
            Err(err) => log::warn!("Picture in Picture shows no subtitles: {err:#}"),
        }
    }

    /// Draw `subtitles` with gpui's renderer, as the player paints them;
    /// the size they're drawn at.
    fn draw(&mut self, subtitles: Subtitles) -> Result<(u32, u32)> {
        let gpu = self.gpu()?;
        let mut painter = picture_painter(&gpu.renderer, subtitles.fonts, subtitles.size);
        paint_cues(
            subtitles.cues,
            subtitles.style,
            subtitles.font,
            Some(subtitles.framing),
            subtitles.places,
            subtitles.text_system,
            &mut painter,
        );
        gpu.renderer.render(painter)?;
        let images = subtitles.cues.iter().flat_map(|cue| &cue.bitmaps);
        gpu.keep_images(images.map(|bitmap| bitmap.image.render_image()).collect());
        Ok(subtitles.size)
    }

    /// The GPU, made the first time a frame or the subtitles need it.
    fn gpu(&mut self) -> Result<&mut Gpu> {
        if self.gpu.is_none() {
            let renderer = OffscreenRenderer::new().context("there's no GPU to make frames on")?;
            let composer = Composer::new(renderer.metal_device())?;
            self.gpu = Some(Gpu {
                renderer,
                composer,
                images: Vec::new(),
            });
        }
        Ok(self.gpu.as_mut().expect("made above"))
    }

    /// `buffer`, still to be turned by `left`, framed as `framing` has it,
    /// at the size frames go at, reshaped by `reshaping` if it is Dolby
    /// Vision, with `gamma` bent into it and the subtitles showing laid
    /// over; `None` if it goes as it is. They keep
    /// that size as subtitles come and go: each time it changes, AVKit lays
    /// the video out anew, bigger than the window, which shows part of the
    /// picture, zoomed, until `Pip::follow_window` puts it back a frame or
    /// two later.
    pub(super) fn fit(
        &mut self,
        buffer: &CVPixelBuffer,
        framing: &Framing,
        gamma: f32,
        left: Orientation,
        reshaping: Option<&Reshaping>,
    ) -> Result<Option<CVPixelBuffer>> {
        let decoded = (buffer.get_width() as u32, buffer.get_height() as u32);
        let own = across(left, decoded);
        let size = match self.subtitles {
            Some(size) => size,
            None => self.size(own, framing),
        };
        let whole = framing.kept() == (1.0, 1.0);
        let upright = left == Orientation::UPRIGHT;
        let plain = gamma == 1.0 && reshaping.is_none() && self.subtitles.is_none();
        if size == own && whole && upright && plain {
            return Ok(None);
        }
        let scaled = self.scale(buffer, size, framing.kept(), left)?;
        if plain && upright {
            return Ok(Some(scaled));
        }
        let format = buffer.get_pixel_format();
        let layout = Layout::of(buffer).with_context(|| format!("frames in format {format:#x}"))?;
        let made = self.made.get(format, size.0 as usize, size.1 as usize)?;
        // SAFETY: both buffers are valid.
        unsafe {
            CVBufferPropagateAttachments(scaled.as_concrete_TypeRef(), made.as_concrete_TypeRef());
        }
        let drawn = self.subtitles.is_some();
        let gpu = self.gpu()?;
        let work = Work {
            reshaping,
            gamma,
            // Dolby Vision is tagged PQ, as it is once reshaped.
            transfer: transfer_of(buffer),
            subtitles: drawn.then(|| gpu.renderer.metal_texture()).flatten(),
            orientation: left,
        };
        gpu.composer.compose(&scaled, &made, layout, &work)?;
        Ok(Some(made))
    }

    /// The part `kept` of `buffer` as it shows (across and down, centered)
    /// scaled on the GPU to `size` once it's turned by `left`, in a buffer
    /// of its own.
    fn scale(
        &mut self,
        buffer: &CVPixelBuffer,
        size: (u32, u32),
        kept: (f32, f32),
        left: Orientation,
    ) -> Result<CVPixelBuffer> {
        let format = buffer.get_pixel_format();
        let (width, height) = across(left, size);
        let scaled = self.scaled.get(format, width as usize, height as usize)?;
        let scaler = match &mut self.scaler {
            Some(scaler) => scaler,
            None => self.scaler.insert(Scaler::new()?),
        };
        scaler.scale(buffer, across(left, kept), &scaled)?;
        Ok(scaled)
    }
}

impl Gpu {
    /// Keep `images` in the renderer, and let go of the others it has.
    fn keep_images(&mut self, images: Vec<Arc<RenderImage>>) {
        for gone in &self.images {
            if !images.iter().any(|kept| Arc::ptr_eq(kept, gone)) {
                self.renderer.drop_image(gone);
            }
        }
        self.images = images;
    }
}

/// Scales pixel buffers on the GPU, into buffers of their own format, with
/// VideoToolbox's `VTPixelTransferSession`: a part of each, centered, to the
/// whole of the other, stretched to its shape.
struct Scaler {
    session: *mut c_void,
}

impl Scaler {
    fn new() -> Result<Self> {
        let mut session = ptr::null_mut();
        // SAFETY: the session is ours; the values are retained by it.
        unsafe {
            let status = VTPixelTransferSessionCreate(kCFAllocatorDefault, &mut session);
            ensure!(
                status == 0 && !session.is_null(),
                "couldn't make a pixel transfer session (error {status})"
            );
            VTSessionSetProperty(
                session,
                kVTPixelTransferPropertyKey_RealTime,
                CFBoolean::true_value().as_CFTypeRef(),
            );
            // The source's clean aperture to the whole destination, its
            // pixels square.
            let status = VTSessionSetProperty(
                session,
                kVTPixelTransferPropertyKey_ScalingMode,
                kVTScalingMode_CropSourceToCleanAperture.cast(),
            );
            if status != 0 {
                VTPixelTransferSessionInvalidate(session);
                CFRelease(session as CFTypeRef);
                bail!("frames can't be cropped as they are scaled (error {status})");
            }
        }
        Ok(Self { session })
    }

    /// Scale the part `kept` of `source` (across and down, centered) into
    /// `destination`, of the same format. It gets the source's color tags
    /// first, so the colors are left as they are. The part goes as the
    /// source's clean aperture while it is scaled, then its own (if it has
    /// one) is put back, as the source may be the block's.
    fn scale(
        &mut self,
        source: &CVPixelBuffer,
        kept: (f32, f32),
        destination: &CVPixelBuffer,
    ) -> Result<()> {
        let key = CFString::from(CVImageBufferKeys::CleanAperture);
        let side = |length: usize, kept: f32| {
            let part = (length as f64 * f64::from(kept))
                .round()
                .clamp(1.0, length as f64);
            CFNumber::from(part).as_CFType()
        };
        // SAFETY: CoreVideo's constants.
        let aperture = unsafe {
            CFDictionary::from_CFType_pairs(&[
                (
                    CFString::wrap_under_get_rule(kCVImageBufferCleanApertureWidthKey),
                    side(source.get_width(), kept.0),
                ),
                (
                    CFString::wrap_under_get_rule(kCVImageBufferCleanApertureHeightKey),
                    side(source.get_height(), kept.1),
                ),
                (
                    CFString::wrap_under_get_rule(kCVImageBufferCleanApertureHorizontalOffsetKey),
                    CFNumber::from(0).as_CFType(),
                ),
                (
                    CFString::wrap_under_get_rule(kCVImageBufferCleanApertureVerticalOffsetKey),
                    CFNumber::from(0).as_CFType(),
                ),
            ])
        };
        let source_buffer = source.as_buffer();
        let mut mode = kCVAttachmentMode_ShouldPropagate;
        let own = source_buffer.get_attachment(&key, Some(&mut mode));
        source_buffer.set_attachment(
            &key,
            &aperture.as_CFType(),
            kCVAttachmentMode_ShouldNotPropagate,
        );
        // SAFETY: both buffers are valid; the session lives until dropped.
        let status = unsafe {
            CVBufferPropagateAttachments(
                source.as_concrete_TypeRef(),
                destination.as_concrete_TypeRef(),
            );
            VTPixelTransferSessionTransferImage(
                self.session,
                source.as_concrete_TypeRef(),
                destination.as_concrete_TypeRef(),
            )
        };
        match own {
            Some(own) => source_buffer.set_attachment(&key, &own, mode),
            None => source_buffer.remove_attachment(&key),
        }
        ensure!(status == 0, "scaling a frame failed (error {status})");
        Ok(())
    }
}

impl Drop for Scaler {
    fn drop(&mut self) {
        // SAFETY: the session is ours.
        unsafe {
            VTPixelTransferSessionInvalidate(self.session);
            CFRelease(self.session as CFTypeRef);
        }
    }
}

/// IOSurface-backed pixel buffers of one format and size, made again when
/// either changes.
#[derive(Default)]
pub(in crate::pip) struct Buffers {
    pool: Option<(CVPixelBufferPool, (u32, usize, usize))>,
}

impl Buffers {
    pub(in crate::pip) fn get(
        &mut self,
        format: u32,
        width: usize,
        height: usize,
    ) -> Result<CVPixelBuffer> {
        let key = (format, width, height);
        if self.pool.as_ref().is_none_or(|(_, k)| *k != key) {
            let number = |n: i64| CFNumber::from(n).as_CFType();
            let no_properties = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[]);
            let attributes = CFDictionary::from_CFType_pairs(&[
                (
                    CFString::from(CVPixelBufferKeys::PixelFormatType),
                    number(format.into()),
                ),
                (
                    CFString::from(CVPixelBufferKeys::Width),
                    number(width as i64),
                ),
                (
                    CFString::from(CVPixelBufferKeys::Height),
                    number(height as i64),
                ),
                (
                    CFString::from(CVPixelBufferKeys::IOSurfaceProperties),
                    no_properties.as_CFType(),
                ),
                // Metal reads and writes them (`compose`).
                (
                    CFString::from(CVPixelBufferKeys::MetalCompatibility),
                    CFBoolean::true_value().as_CFType(),
                ),
            ]);
            let pool = CVPixelBufferPool::new(None, Some(&attributes))
                .map_err(|status| anyhow!("couldn't make a pixel buffer pool (error {status})"))?;
            self.pool = Some((pool, key));
        }
        let (pool, _) = self.pool.as_ref().expect("made above");
        pool.create_pixel_buffer()
            .map_err(|status| anyhow!("couldn't get a pixel buffer (error {status})"))
    }
}

/// `VTPixelRotationSessionRotateImage`.
type Rotate = unsafe extern "C" fn(*mut c_void, CVPixelBufferRef, CVPixelBufferRef) -> OSStatus;

/// Turns and mirrors pixel buffers on the GPU, with VideoToolbox's
/// `VTPixelRotationSession` (macOS 13 and later).
pub(super) struct Turner {
    session: *mut c_void,
    rotate: Rotate,
    invalidate: unsafe extern "C" fn(*mut c_void),
    /// What the session is set to.
    set_to: Option<Orientation>,
    buffers: Buffers,
}

impl Turner {
    pub(super) fn new() -> Result<Self> {
        type Create = unsafe extern "C" fn(CFAllocatorRef, *mut *mut c_void) -> OSStatus;
        let (Some(create), Some(rotate), Some(invalidate)) = (
            symbol(c"VTPixelRotationSessionCreate"),
            symbol(c"VTPixelRotationSessionRotateImage"),
            symbol(c"VTPixelRotationSessionInvalidate"),
        ) else {
            bail!("turning frames needs macOS 13 or later");
        };
        // SAFETY: VideoToolbox's functions, with their signatures.
        unsafe {
            let create: Create = std::mem::transmute(create);
            let mut session = ptr::null_mut();
            let status = create(kCFAllocatorDefault, &mut session);
            ensure!(
                status == 0 && !session.is_null(),
                "couldn't make a rotation session (error {status})"
            );
            Ok(Self {
                session,
                rotate: std::mem::transmute::<*mut c_void, Rotate>(rotate),
                invalidate: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void)>(
                    invalidate,
                ),
                set_to: None,
                buffers: Buffers::default(),
            })
        }
    }

    pub(super) fn turn(
        &mut self,
        buffer: &CVPixelBuffer,
        orientation: Orientation,
    ) -> Result<CVPixelBuffer> {
        if self.set_to != Some(orientation) {
            self.set(orientation)?;
            self.set_to = Some(orientation);
        }
        let (width, height) = (buffer.get_width(), buffer.get_height());
        let (width, height) = if orientation.sideways() {
            (height, width)
        } else {
            (width, height)
        };
        let turned = self.buffers.get(buffer.get_pixel_format(), width, height)?;
        // SAFETY: both buffers are valid; the session lives until dropped.
        unsafe {
            let status = (self.rotate)(
                self.session,
                buffer.as_concrete_TypeRef(),
                turned.as_concrete_TypeRef(),
            );
            ensure!(status == 0, "turning a frame failed (error {status})");
            CVBufferPropagateAttachments(
                buffer.as_concrete_TypeRef(),
                turned.as_concrete_TypeRef(),
            );
        }
        Ok(turned)
    }

    /// Set the session to turn pictures to `orientation`: mirrored, then
    /// turned clockwise. VideoToolbox turns first and flips after, and
    /// mirroring then turning one way is turning the other way then
    /// mirroring.
    fn set(&self, orientation: Orientation) -> Result<()> {
        let property = |name: &CStr| -> Result<CFStringRef> {
            let found = symbol(name).with_context(|| format!("no {name:?}"))?;
            // SAFETY: the symbol is a CFStringRef variable.
            Ok(unsafe { *found.cast::<CFStringRef>() })
        };
        let turns = orientation.clockwise_turns();
        let turns = if orientation.is_mirrored() {
            (4 - turns) % 4
        } else {
            turns
        };
        let rotation = property(match turns {
            0 => c"kVTRotation_0",
            1 => c"kVTRotation_CW90",
            2 => c"kVTRotation_180",
            _ => c"kVTRotation_CCW90",
        })?;
        let settings = [
            (
                property(c"kVTPixelRotationPropertyKey_Rotation")?,
                rotation as CFTypeRef,
            ),
            (
                property(c"kVTPixelRotationPropertyKey_FlipHorizontalOrientation")?,
                CFBoolean::from(orientation.is_mirrored()).as_CFTypeRef(),
            ),
        ];
        for (key, value) in settings {
            // SAFETY: the session is valid; it retains the value.
            let status = unsafe { VTSessionSetProperty(self.session, key, value) };
            ensure!(
                status == 0,
                "couldn't set up turning frames (error {status})"
            );
        }
        Ok(())
    }
}

impl Drop for Turner {
    fn drop(&mut self) {
        // SAFETY: the session is ours.
        unsafe {
            (self.invalidate)(self.session);
            CFRelease(self.session as CFTypeRef);
        }
    }
}

#[cfg(test)]
#[path = "tests/frames+macos.rs"]
mod tests;
