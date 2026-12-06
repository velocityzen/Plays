//! The AppKit side. The layer sits over the block in the window's layer
//! tree, where AVKit wants it; `AVPictureInPictureController` shows what it
//! is given in the floating window, and calls back a delegate of Plays' own
//! (`PlaysPictureInPictureDelegate`) for its buttons and what happens to it.
//!
//! AVKit moves the layer's video into that window (one of this app's own),
//! but at a size of its own rather than fitted to it, so while it is open
//! the video is kept filling the window; the layer stays, hidden, over the
//! block.
//!
//! Frames go over as sample buffers marked to show at once, as the block's
//! player says they are due. The layer's timebase only follows playback for
//! the window's progress bar. VideoToolbox surfaces go tagged with their
//! colors (HDR included); converted frames are copied into BGRA buffers.
//! Turned or mirrored videos are turned by VideoToolbox first, from macOS
//! 13. Frames are cropped and shaped as the block shows them, on the GPU,
//! and once the window is open scaled to its size in pixels, subtitles or
//! not; then, in one pass on the GPU (`compose`), Dolby Vision is reshaped
//! into plain HDR10, a surface's gamma bent into them, the subtitles
//! showing laid over, and, before macOS 13, they're turned. Each time
//! their size changes, AVKit lays the video out anew, zoomed, until
//! `follow_window` puts it back.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::{self, NonNull};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use block2::DynBlock;
use core_foundation::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation::base::{
    CFAllocatorRef, CFRelease, CFType, CFTypeRef, OSStatus, TCFType, kCFAllocatorDefault,
};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionarySetValue, CFMutableDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_video::buffer::{
    CVBufferGetAttachment, CVBufferPropagateAttachments, CVBufferSetAttachment, TCVBuffer,
    kCVAttachmentMode_ShouldNotPropagate, kCVAttachmentMode_ShouldPropagate,
};
use core_video::image_buffer::{
    CVImageBufferColorPrimaries, CVImageBufferKeys, kCVImageBufferCleanApertureHeightKey,
    kCVImageBufferCleanApertureHorizontalOffsetKey, kCVImageBufferCleanApertureVerticalOffsetKey,
    kCVImageBufferCleanApertureWidthKey, kCVImageBufferTransferFunction_ITU_R_2100_HLG,
    kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ, kCVImageBufferTransferFunction_sRGB,
    kCVImageBufferYCbCrMatrix_ITU_R_709_2, kCVImageBufferYCbCrMatrix_ITU_R_2020,
};
use core_video::pixel_buffer::{
    CVPixelBuffer, CVPixelBufferKeys, CVPixelBufferRef, kCVPixelFormatType_32BGRA,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
};
use core_video::pixel_buffer_pool::CVPixelBufferPool;
use futures::channel::mpsc::UnboundedSender;
use gpui::{Bounds, OffscreenRenderer, Pixels, RenderImage, Window};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, Message, define_class, msg_send};
use objc2_app_kit::{NSView, NSWindow};
use objc2_av_foundation::{
    AVLayerVideoGravityResizeAspect, AVQueuedSampleBufferRenderingStatus,
    AVSampleBufferDisplayLayer,
};
use objc2_av_kit::{
    AVPictureInPictureController, AVPictureInPictureControllerContentSource,
    AVPictureInPictureControllerDelegate, AVPictureInPictureSampleBufferPlaybackDelegate,
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_media::{
    CMFormatDescription, CMSampleBuffer, CMSampleTimingInfo, CMTime, CMTimeRange, CMTimebase,
    CMVideoDimensions, kCMTimeInvalid, kCMTimeNegativeInfinity, kCMTimePositiveInfinity,
    kCMTimeZero,
};
use objc2_foundation::NSError;
use objc2_quartz_core::{CALayer, CATransaction, CATransform3DIdentity};
use parking_lot::Mutex;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use subtitles::render::{paint_cues, picture_painter};

use super::compose::{Composer, Layout, Work, Ycc};
use super::{PipEvent, Playback, Subtitles};
use crate::block::framing::Framing;
use crate::media::dovi::Reshaping;
use crate::media::hdr::Transfer;
use crate::media::picture::{Frame as Surface, PictureId};
use crate::media::{Orientation, Picture, videotoolbox};

/// The same, give or take rounding.
fn close(a: CGRect, b: CGRect) -> bool {
    [
        (a.origin.x, b.origin.x),
        (a.origin.y, b.origin.y),
        (a.size.width, b.size.width),
        (a.size.height, b.size.height),
    ]
    .iter()
    .all(|(a, b)| (a - b).abs() < 0.5)
}

type CMClockRef = *const c_void;

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMVideoFormatDescriptionCreateForImageBuffer(
        allocator: CFAllocatorRef,
        image: CVPixelBufferRef,
        description: *mut *const CMFormatDescription,
    ) -> OSStatus;
    fn CMVideoFormatDescriptionMatchesImageBuffer(
        description: &CMFormatDescription,
        image: CVPixelBufferRef,
    ) -> u8;
    fn CMSampleBufferCreateReadyWithImageBuffer(
        allocator: CFAllocatorRef,
        image: CVPixelBufferRef,
        description: &CMFormatDescription,
        timing: *const CMSampleTimingInfo,
        sample: *mut *const CMSampleBuffer,
    ) -> OSStatus;
    fn CMSampleBufferGetSampleAttachmentsArray(
        sample: &CMSampleBuffer,
        create_if_necessary: u8,
    ) -> CFArrayRef;
    fn CMClockGetHostTimeClock() -> CMClockRef;
    fn CMTimebaseGetTime(timebase: &CMTimebase) -> CMTime;
    fn CMTimebaseSetTime(timebase: &CMTimebase, time: CMTime) -> OSStatus;
    fn CMTimebaseSetRate(timebase: &CMTimebase, rate: f64) -> OSStatus;
    fn CMTimeMakeWithSeconds(seconds: f64, timescale: i32) -> CMTime;
    fn CMTimeGetSeconds(time: CMTime) -> f64;

    static kCMSampleAttachmentKey_DisplayImmediately: CFStringRef;
}

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    fn VTSessionSetProperty(session: CFTypeRef, key: CFStringRef, value: CFTypeRef) -> OSStatus;
    fn VTPixelTransferSessionCreate(
        allocator: CFAllocatorRef,
        session: *mut *mut c_void,
    ) -> OSStatus;
    fn VTPixelTransferSessionTransferImage(
        session: *mut c_void,
        source: CVPixelBufferRef,
        destination: CVPixelBufferRef,
    ) -> OSStatus;
    fn VTPixelTransferSessionInvalidate(session: *mut c_void);

    static kVTPixelTransferPropertyKey_RealTime: CFStringRef;
    static kVTPixelTransferPropertyKey_ScalingMode: CFStringRef;
    static kVTScalingMode_CropSourceToCleanAperture: CFStringRef;
}

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// `RTLD_DEFAULT`: every image loaded.
const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

/// A function or variable newer systems have, found as the app runs, so the
/// app still starts on systems without it.
fn symbol(name: &CStr) -> Option<*mut c_void> {
    // SAFETY: looking a name up has no other effect.
    let found = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
    (!found.is_null()).then_some(found)
}

/// A Core Foundation object made for the caller, as a function named
/// "Create" makes one, if one was.
///
/// # Safety
/// `made` must be such an object, or null.
unsafe fn owned<T: objc2_core_foundation::Type>(made: *const T) -> Option<CFRetained<T>> {
    // SAFETY: as the caller promises, it is the caller's to release.
    NonNull::new(made.cast_mut()).map(|made| unsafe { CFRetained::from_raw(made) })
}

/// Whether this Mac can show Picture in Picture of sample buffers: macOS 12
/// and later.
pub fn supported() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        AnyClass::get(c"AVPictureInPictureControllerContentSource").is_some()
            // SAFETY: a class method without arguments.
            && unsafe { AVPictureInPictureController::isPictureInPictureSupported() }
    })
}

/// What the delegate shares with the block.
struct Shared {
    playback: Mutex<Playback>,
    events: UnboundedSender<PipEvent>,
}

impl Shared {
    fn send(&self, event: PipEvent) {
        let _ = self.events.unbounded_send(event);
    }
}

/// How often the layers over the video are looked through for one AVKit
/// put there, while where the video goes stays the same.
const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// When to look through the layers over the video for one AVKit put there:
/// when where the video goes changes, and now and then besides.
#[derive(Default)]
struct Lookout {
    /// When it last looked, and where the video went then: the rectangle
    /// it fills, and the window's size and scale.
    last: Option<(Instant, [f64; 7])>,
}

impl Lookout {
    fn due(&mut self, place: [f64; 7], now: Instant) -> bool {
        if let Some((at, last)) = self.last
            && last == place
            && now.saturating_duration_since(at) < LOOK_AGAIN
        {
            return false;
        }
        self.last = Some((now, place));
        true
    }
}

fn seconds(time: CMTime) -> f64 {
    // SAFETY: a pure function of its argument.
    unsafe { CMTimeGetSeconds(time) }
}

fn time(seconds: f64) -> CMTime {
    // SAFETY: a pure function of its arguments.
    unsafe { CMTimeMakeWithSeconds(seconds, 600) }
}

/// The delegate's `Shared`, until the block is done with it.
struct Ivars {
    shared: Mutex<Option<Arc<Shared>>>,
}

define_class!(
    /// AVKit's delegate for the window's buttons and what happens to it,
    /// whose methods AVKit calls on the main thread; their types are
    /// checked against AVKit's protocols as the class is made, in debug
    /// builds.
    // SAFETY: NSObject has nothing a subclass must do, and the delegate
    // has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "PlaysPictureInPictureDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: each method is the protocol's, as its bindings declare it.
    unsafe impl AVPictureInPictureSampleBufferPlaybackDelegate for Delegate {
        #[unsafe(method(pictureInPictureController:setPlaying:))]
        fn set_playing(&self, _: &AVPictureInPictureController, playing: bool) {
            if let Some(shared) = self.shared() {
                shared.playback.lock().playing = playing;
                shared.send(PipEvent::SetPlaying(playing));
            }
        }

        #[unsafe(method(pictureInPictureControllerTimeRangeForPlayback:))]
        fn time_range(&self, _: &AVPictureInPictureController) -> CMTimeRange {
            match self
                .shared()
                .and_then(|shared| shared.playback.lock().duration)
            {
                Some(duration) => CMTimeRange {
                    // SAFETY: reading CoreMedia's constant.
                    start: unsafe { kCMTimeZero },
                    duration: time(duration),
                },
                // Live: no end, and nothing to skip through.
                // SAFETY: reading CoreMedia's constants.
                None => unsafe {
                    CMTimeRange {
                        start: kCMTimeNegativeInfinity,
                        duration: kCMTimePositiveInfinity,
                    }
                },
            }
        }

        #[unsafe(method(pictureInPictureControllerIsPlaybackPaused:))]
        fn is_paused(&self, _: &AVPictureInPictureController) -> bool {
            !self
                .shared()
                .is_some_and(|shared| shared.playback.lock().playing)
        }

        /// The window's size in pixels, which `Pip::follow_window` reads
        /// itself.
        #[unsafe(method(pictureInPictureController:didTransitionToRenderSize:))]
        fn render_size(&self, _: &AVPictureInPictureController, _: CMVideoDimensions) {}

        #[unsafe(method(pictureInPictureController:skipByInterval:completionHandler:))]
        fn skip(
            &self,
            _: &AVPictureInPictureController,
            interval: CMTime,
            done: &DynBlock<dyn Fn()>,
        ) {
            if let Some(shared) = self.shared() {
                shared.send(PipEvent::Skip(seconds(interval)));
            }
            done.call(());
        }
    }

    // SAFETY: as for the other protocol.
    unsafe impl AVPictureInPictureControllerDelegate for Delegate {
        #[unsafe(method(pictureInPictureControllerDidStartPictureInPicture:))]
        fn did_start(&self, _: &AVPictureInPictureController) {
            if let Some(shared) = self.shared() {
                shared.send(PipEvent::Started);
            }
        }

        #[unsafe(method(pictureInPictureControllerDidStopPictureInPicture:))]
        fn did_stop(&self, _: &AVPictureInPictureController) {
            if let Some(shared) = self.shared() {
                shared.send(PipEvent::Stopped);
            }
        }

        #[unsafe(method(pictureInPictureController:failedToStartPictureInPictureWithError:))]
        fn failed(&self, _: &AVPictureInPictureController, error: &NSError) {
            if let Some(shared) = self.shared() {
                shared.send(PipEvent::Failed(describe(Some(error))));
            }
        }

        #[unsafe(method(pictureInPictureController:restoreUserInterfaceForPictureInPictureStopWithCompletionHandler:))]
        fn restore(&self, _: &AVPictureInPictureController, done: &DynBlock<dyn Fn(Bool)>) {
            if let Some(shared) = self.shared() {
                shared.send(PipEvent::Restore);
            }
            done.call((Bool::YES,));
        }
    }
);

impl Delegate {
    fn new(shared: Arc<Shared>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars {
            shared: Mutex::new(Some(shared)),
        });
        // SAFETY: NSObject's own initializer.
        unsafe { msg_send![super(this), init] }
    }

    /// Its `Shared`, while the block has it.
    fn shared(&self) -> Option<Arc<Shared>> {
        self.ivars().shared.lock().clone()
    }

    /// Let go of the block's `Shared`: AVKit may keep the delegate, and
    /// call it, after the block is gone.
    fn forget(&self) {
        self.ivars().shared.lock().take();
    }
}

/// An `NSError`'s description.
fn describe(error: Option<&NSError>) -> String {
    error.map_or_else(
        || "no reason given".into(),
        |error| error.localizedDescription().to_string(),
    )
}

/// A block in Picture in Picture: the layer its frames go to, and AVKit's
/// controller showing it. Closes the window when dropped.
pub struct Pip {
    layer: Retained<AVSampleBufferDisplayLayer>,
    controller: Retained<AVPictureInPictureController>,
    delegate: Retained<Delegate>,
    shared: Arc<Shared>,
    /// Follows playback, for the window's progress bar, if it could be
    /// made.
    timebase: Option<CFRetained<CMTimebase>>,
    /// Whether the timebase was last set to run, if it has been.
    running: Option<bool>,
    /// The last frame's format, for the next of the same.
    format: Option<CFRetained<CMFormatDescription>>,
    /// The last frame handed over, how it was framed, the gamma bent into
    /// it (as bits), and with which subtitles (`revision`).
    shown: Option<(PictureId, Framing, u32, u64)>,
    /// BGRA buffers for converted frames.
    images: Buffers,
    /// ProRes RAW's frames, developed on the CPU: AVKit shows no mosaic.
    developing: Option<videotoolbox::Converter>,
    turning: Turning,
    /// `startPictureInPicture` was called.
    asked: bool,
    /// The layer's own layer showing the video, kept once AVKit is asked
    /// to start: it moves to the window, and back.
    video: Option<Retained<CALayer>>,
    lookout: Lookout,
    /// Frames made to fit the window, with the subtitles showing.
    fitting: Fitting,
    /// Counts each time the subtitles change.
    revision: u64,
}

impl Pip {
    /// Picture in Picture for a block whose picture shows at `frame` in
    /// `window`, which plays a live stream if `live`. It shows once it has
    /// frames (`show`) and AVKit is ready (`start_when_possible`); what
    /// happens then comes through `events`.
    pub fn new(
        window: &Window,
        frame: Bounds<Pixels>,
        live: bool,
        events: UnboundedSender<PipEvent>,
    ) -> Result<Self> {
        ensure!(supported(), "Picture in Picture needs macOS 12 or later");
        let view = ns_view(window).context("the window has no view")?;
        let superlayer = view.layer().context("the window's view has no layer")?;
        // SAFETY: made on the main thread, as AVFoundation's layers are.
        let layer = unsafe { AVSampleBufferDisplayLayer::new() };
        let timebase = make_timebase();
        let shared = Arc::new(Shared {
            playback: Mutex::new(Playback::default()),
            events,
        });
        let delegate = Delegate::new(Arc::clone(&shared));
        // SAFETY: AVFoundation's and AVKit's objects, made and set up on the
        // main thread; the controller keeps the source, and `Pip` the rest.
        let controller = unsafe {
            if let Some(gravity) = AVLayerVideoGravityResizeAspect {
                layer.setVideoGravity(gravity);
            }
            layer.setControlTimebase(timebase.as_deref());
            let source =
                AVPictureInPictureControllerContentSource::initWithSampleBufferDisplayLayer_playbackDelegate(
                    AVPictureInPictureControllerContentSource::alloc(),
                    &layer,
                    ProtocolObject::from_ref(&*delegate),
                );
            let controller: Option<Retained<AVPictureInPictureController>> = msg_send![
                AVPictureInPictureController::alloc(),
                initWithContentSource: &*source
            ];
            let controller = controller.context("couldn't make a Picture in Picture controller")?;
            controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            if live {
                controller.setRequiresLinearPlayback(true);
            }
            controller
        };
        place(&layer, &superlayer, frame);
        superlayer.addSublayer(&layer);
        Ok(Self {
            layer,
            controller,
            delegate,
            shared,
            timebase,
            running: None,
            format: None,
            shown: None,
            images: Buffers::default(),
            developing: None,
            turning: Turning::Unknown,
            asked: false,
            video: None,
            lookout: Lookout::default(),
            fitting: Fitting::default(),
            revision: 0,
        })
    }

    /// Hand over `picture` as the block shows it, `framing` it so, unless
    /// it is already showing so.
    pub fn show(&mut self, picture: &Picture, framing: &Framing) {
        // Converted frames have it already; surfaces get it as drawn.
        let gamma = match picture {
            Picture::Frame(surface) => surface.gamma(),
            Picture::Image(_) => 1.0,
        };
        let shown = (picture.id(), *framing, gamma.to_bits(), self.revision);
        if self.shown == Some(shown) {
            return;
        }
        self.shown = Some(shown);
        let (buffer, reshaping) = match picture {
            Picture::Frame(surface) if surface.is_raw() => match self.develop(surface) {
                Ok(buffer) => (buffer, None),
                Err(err) => {
                    log::warn!("Picture in Picture: {err:#}");
                    return;
                }
            },
            Picture::Frame(surface) => (surface.buffer().clone(), surface.reshaping()),
            Picture::Image(image) => match self.copy_image(image) {
                Ok(buffer) => (buffer, None),
                Err(err) => {
                    log::warn!("Picture in Picture: {err:#}");
                    return;
                }
            },
        };
        let (buffer, left) = self.turn(buffer, framing.orientation());
        let buffer = match self.fitting.fit(&buffer, framing, gamma, left, reshaping) {
            Ok(Some(fitted)) => fitted,
            Ok(None) => buffer,
            // As it is, it would show green and purple.
            Err(err) if reshaping.is_some() => {
                log::warn!("Picture in Picture can't show a Dolby Vision frame: {err:#}");
                return;
            }
            Err(err) => {
                log::warn!("Picture in Picture shows frames as they are, no subtitles: {err:#}");
                buffer
            }
        };
        if let Err(err) = self.enqueue(&buffer) {
            log::warn!("Picture in Picture: {err:#}");
        }
    }

    /// Keep the window's buttons and progress with playback.
    pub fn update(&mut self, playback: Playback) {
        let told = &self.shared.playback;
        let changed = keep_up(self.timebase.as_deref(), &mut self.running, told, playback);
        if changed {
            // SAFETY: on the main thread, as AVKit's controller is used.
            unsafe { self.controller.invalidatePlaybackState() };
        }
    }

    /// Open the window once AVKit can (it needs a frame in the layer first).
    /// Whether it was asked to.
    pub fn start_when_possible(&mut self) -> bool {
        // SAFETY: on the main thread, as AVKit's controller is used; the
        // layer's sublayers are layers.
        if !self.asked && unsafe { self.controller.isPictureInPicturePossible() } {
            if self.video.is_none() {
                // SAFETY: a layer's sublayers are layers.
                let layers = unsafe { self.layer.sublayers() };
                self.video = layers.and_then(|layers| layers.firstObject());
            }
            // SAFETY: as above.
            unsafe { self.controller.startPictureInPicture() };
            self.asked = true;
        }
        self.asked
    }

    /// While the window is open, keep the video filling it. AVKit moves the
    /// layer's video into it at a size and scale of its own, bigger than the
    /// window, which then shows only part of the picture, and puts an opaque
    /// view over part of it.
    pub fn follow_window(&mut self) {
        let Some(video) = &self.video else {
            return;
        };
        let layer: &CALayer = &self.layer;
        let Some(holder) = video
            .superlayer()
            .filter(|holder| !ptr::eq(&**holder, layer))
        else {
            return;
        };
        let Some((window, content)) = hosting_window(&holder) else {
            return;
        };
        let bounds = content.bounds();
        let scale = window.backingScaleFactor();
        let size = (bounds.size.width, bounds.size.height, scale.max(1.0));
        if self.fitting.window != Some(size) {
            log::debug!(
                "Picture in Picture window: {} x {} at {}x",
                size.0,
                size.1,
                size.2
            );
            self.fitting.window = Some(size);
        }
        let fill = holder.convertRect_fromLayer(bounds, Some(&content));
        let placed = close(video.frame(), fill) && video.sublayerTransform().is_identity();
        let place = [
            fill.origin.x,
            fill.origin.y,
            fill.size.width,
            fill.size.height,
            size.0,
            size.1,
            size.2,
        ];
        if !self.lookout.due(place, Instant::now()) && placed {
            return;
        }
        let covers = covering(&holder, video);
        if placed && covers.is_empty() {
            return;
        }
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        video.setFrame(fill);
        // AVKit scales the video within for its own size.
        // SAFETY: reading Core Animation's constant.
        video.setSublayerTransform(unsafe { CATransform3DIdentity });
        let inside = CGRect::new(CGPoint::ZERO, fill.size);
        // SAFETY: a layer's sublayers are layers.
        for sublayer in unsafe { video.sublayers() }
            .iter()
            .flat_map(|layers| layers.iter())
        {
            sublayer.setFrame(inside);
        }
        for cover in covers {
            cover.hide();
        }
        CATransaction::commit();
    }

    /// The size frames of `picture` size (as they show, turned) go at,
    /// framed so, which the subtitles are laid out for (`Fitting::size`).
    pub fn subtitle_size(&self, picture: (u32, u32), framing: &Framing) -> (u32, u32) {
        self.fitting.size(picture, framing)
    }

    /// Draw these subtitles into the frames from now on, or none.
    pub fn set_subtitles(&mut self, subtitles: Option<Subtitles>) {
        self.fitting.set_subtitles(subtitles);
        self.revision += 1;
    }

    /// Show or hide the layer over the block; hidden while the video is in
    /// its own window.
    pub fn set_layer_visible(&self, visible: bool) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.layer.setHidden(!visible);
        CATransaction::commit();
    }

    /// ProRes RAW's frame `surface` is the mosaic of, developed on the CPU,
    /// as gpui develops it on the GPU.
    fn develop(&mut self, surface: &Surface) -> Result<CVPixelBuffer> {
        let frame = surface.read()?;
        let converter = match &mut self.developing {
            Some(converter) => converter,
            None => self.developing.insert(videotoolbox::Converter::new()?),
        };
        let (width, height) = surface.size();
        Ok(converter.upload(&frame, width, height)?.buffer().clone())
    }

    /// A BGRA buffer with `image`'s pixels, tagged as sRGB, as gpui shows it.
    fn copy_image(&mut self, image: &RenderImage) -> Result<CVPixelBuffer> {
        let size = image.size(0);
        let (width, height) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
        let bytes = image.as_bytes(0).context("the frame has no pixels")?;
        ensure!(bytes.len() >= width * height * 4, "the frame is short");
        let buffer = self.images.get(kCVPixelFormatType_32BGRA, width, height)?;
        // SAFETY: the buffer is locked while its memory is written, row by
        // row within its stride.
        unsafe {
            let status = buffer.lock_base_address(0);
            ensure!(status == 0, "couldn't lock a pixel buffer (error {status})");
            let base = buffer.get_base_address().cast::<u8>();
            let stride = buffer.get_bytes_per_row();
            let row = width * 4;
            for y in 0..height {
                ptr::copy_nonoverlapping(bytes[y * row..].as_ptr(), base.add(y * stride), row);
            }
            buffer.unlock_base_address(0);
            for (key, value) in [
                (
                    CFString::from(CVImageBufferKeys::ColorPrimaries),
                    CFString::from(CVImageBufferColorPrimaries::ITU_R_709_2),
                ),
                (
                    CFString::from(CVImageBufferKeys::TransferFunction),
                    CFString::wrap_under_get_rule(kCVImageBufferTransferFunction_sRGB),
                ),
            ] {
                CVBufferSetAttachment(
                    buffer.as_concrete_TypeRef(),
                    key.as_concrete_TypeRef(),
                    value.as_CFTypeRef(),
                    kCVAttachmentMode_ShouldPropagate,
                );
            }
        }
        Ok(buffer)
    }

    /// `buffer` turned to `orientation` by VideoToolbox, and how it is
    /// still to be turned: upright, or all of it where VideoToolbox can't,
    /// which `Fitting` does once it is scaled down.
    fn turn(
        &mut self,
        buffer: CVPixelBuffer,
        orientation: Orientation,
    ) -> (CVPixelBuffer, Orientation) {
        if orientation == Orientation::UPRIGHT {
            return (buffer, orientation);
        }
        if let Turning::Unknown = self.turning {
            self.turning = match Turner::new() {
                Ok(turner) => Turning::Gpu(turner),
                Err(err) => {
                    log::info!("Picture in Picture turns videos as it makes frames: {err:#}");
                    Turning::AsMade
                }
            };
        }
        let Turning::Gpu(turner) = &mut self.turning else {
            return (buffer, orientation);
        };
        match turner.turn(&buffer, orientation) {
            Ok(turned) => (turned, Orientation::UPRIGHT),
            Err(err) => {
                log::warn!("Picture in Picture turns a frame as it makes it: {err:#}");
                (buffer, orientation)
            }
        }
    }

    /// Put `buffer` in the layer, to show at once.
    #[allow(deprecated, reason = "the layer's own, which macOS 12 has")]
    fn enqueue(&mut self, buffer: &CVPixelBuffer) -> Result<()> {
        let image = buffer.as_concrete_TypeRef();
        // SAFETY: CoreMedia's objects, made here and released as they go;
        // the layer used on the main thread, as AVFoundation's are.
        unsafe {
            let matches = self.format.as_deref().is_some_and(|format| {
                CMVideoFormatDescriptionMatchesImageBuffer(format, image) != 0
            });
            if !matches {
                self.format = None;
                let mut format = ptr::null();
                let status = CMVideoFormatDescriptionCreateForImageBuffer(
                    kCFAllocatorDefault,
                    image,
                    &mut format,
                );
                ensure!(status == 0, "couldn't describe a frame (error {status})");
                self.format = owned(format);
            }
            let format = self.format.as_deref().context("no frame description")?;
            let presentation = self
                .timebase
                .as_deref()
                .map_or(kCMTimeZero, |timebase| CMTimebaseGetTime(timebase));
            let timing = CMSampleTimingInfo {
                duration: kCMTimeInvalid,
                presentationTimeStamp: presentation,
                decodeTimeStamp: kCMTimeInvalid,
            };
            let mut sample = ptr::null();
            let status = CMSampleBufferCreateReadyWithImageBuffer(
                kCFAllocatorDefault,
                image,
                format,
                &timing,
                &mut sample,
            );
            ensure!(
                status == 0,
                "couldn't make a sample buffer (error {status})"
            );
            let sample = owned(sample).context("no sample buffer")?;
            let attachments = CMSampleBufferGetSampleAttachmentsArray(&sample, 1);
            if !attachments.is_null() && CFArrayGetCount(attachments) > 0 {
                let attachments = CFArrayGetValueAtIndex(attachments, 0) as CFMutableDictionaryRef;
                CFDictionarySetValue(
                    attachments,
                    kCMSampleAttachmentKey_DisplayImmediately.cast(),
                    CFBoolean::true_value().as_CFTypeRef(),
                );
            }
            if self.layer.status() == AVQueuedSampleBufferRenderingStatus::Failed {
                let error = self.layer.error();
                log::warn!(
                    "Picture in Picture's layer failed: {}",
                    describe(error.as_deref())
                );
                self.layer.flush();
            }
            self.layer.enqueueSampleBuffer(&sample);
        }
        Ok(())
    }
}

impl Drop for Pip {
    #[allow(deprecated, reason = "the layer's own, which macOS 12 has")]
    fn drop(&mut self) {
        // SAFETY: on the main thread, as AVKit's and AVFoundation's objects
        // are used.
        unsafe {
            if self.controller.isPictureInPictureActive() {
                self.controller.stopPictureInPicture();
            }
            self.controller.setDelegate(None);
            self.layer.flushAndRemoveImage();
        }
        self.delegate.forget();
        self.layer.removeFromSuperlayer();
    }
}

/// The window's content view.
fn ns_view(window: &Window) -> Option<Retained<NSView>> {
    // gpui's own `Window::window_handle` returns something else.
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: AppKit's handle is to the window's view, an NSView.
    unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) }
}

/// The view `layer` is the layer of, if it's a view's.
fn view_of(layer: &CALayer) -> Option<Retained<NSView>> {
    let delegate = layer.delegate()?;
    let delegate: &AnyObject = (*delegate).as_ref();
    delegate.downcast_ref::<NSView>().map(NSView::retain)
}

/// What AVKit puts over the video that hides part of it: a view, or a
/// layer.
enum Cover {
    View(Retained<NSView>),
    Layer(Retained<CALayer>),
}

impl Cover {
    fn hidden(&self) -> bool {
        match self {
            Self::View(view) => view.isHidden(),
            Self::Layer(layer) => layer.isHidden(),
        }
    }

    fn hide(&self) {
        match self {
            Self::View(view) => view.setHidden(true),
            Self::Layer(layer) => layer.setHidden(true),
        }
    }
}

/// What AVKit puts over `video` in `holder` that hides part of it: views
/// (or layers) drawn after it, filled, and not hidden yet.
fn covering(holder: &CALayer, video: &CALayer) -> Vec<Cover> {
    // SAFETY: a layer's sublayers are layers.
    let Some(layers) = (unsafe { holder.sublayers() }) else {
        return Vec::new();
    };
    let mut over = false;
    let mut covers = Vec::new();
    for layer in layers.iter() {
        if ptr::eq(&*layer, video) {
            over = true;
            continue;
        }
        if !over || layer.backgroundColor().is_none() {
            continue;
        }
        // A view's layer is hidden through the view, or AppKit shows it
        // again.
        let cover = match view_of(&layer) {
            Some(view) => Cover::View(view),
            None => Cover::Layer(layer),
        };
        if !cover.hidden() {
            covers.push(cover);
        }
    }
    covers
}

/// The window `layer` is in, and its content view's layer: from the first
/// layer up that a view draws.
fn hosting_window(layer: &CALayer) -> Option<(Retained<NSWindow>, Retained<CALayer>)> {
    let mut layer = layer.retain();
    loop {
        if let Some(view) = view_of(&layer) {
            let window = view.window()?;
            let content = window.contentView()?.layer()?;
            return Some((window, content));
        }
        layer = layer.superlayer()?;
    }
}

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
enum Turning {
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
struct Fitting {
    /// The window's content width and height in points, and its scale.
    window: Option<(f64, f64, f64)>,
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
    fn size(&self, picture: (u32, u32), framing: &Framing) -> (u32, u32) {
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
    fn set_subtitles(&mut self, subtitles: Option<Subtitles>) {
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
    fn fit(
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

/// Put `layer` over `frame` (in the window's points, from its top left) in
/// `superlayer`, at once.
fn place(layer: &CALayer, superlayer: &CALayer, frame: Bounds<Pixels>) {
    let bounds = superlayer.bounds();
    let (x, top) = (
        f64::from(f32::from(frame.origin.x)),
        f64::from(f32::from(frame.origin.y)),
    );
    let size = CGSize::new(
        f64::from(f32::from(frame.size.width)),
        f64::from(f32::from(frame.size.height)),
    );
    let y = if superlayer.isGeometryFlipped() {
        top
    } else {
        bounds.size.height - top - size.height
    };
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    layer.setFrame(CGRect::new(CGPoint::new(x, y), size));
    CATransaction::commit();
}

/// Keep `timebase`, the window's progress, with `playback`: `told` is
/// what the window was last told, which its own buttons change first, and
/// `running` whether the timebase was last set to run. Whether the window
/// must be told playback changed.
fn keep_up(
    timebase: Option<&CMTimebase>,
    running: &mut Option<bool>,
    told: &Mutex<Playback>,
    playback: Playback,
) -> bool {
    let previous = std::mem::replace(&mut *told.lock(), playback);
    let mut changed = previous.playing != playback.playing
        || previous.duration.is_some() != playback.duration.is_some()
        || previous
            .duration
            .zip(playback.duration)
            .is_some_and(|(a, b)| (a - b).abs() > 0.5);
    if let Some(timebase) = timebase {
        // SAFETY: the caller's timebase, alive while it's used.
        unsafe {
            // By what it was last set to, not what the window was told:
            // its own buttons change that first.
            if *running != Some(playback.playing) {
                CMTimebaseSetRate(timebase, if playback.playing { 1.0 } else { 0.0 });
                *running = Some(playback.playing);
            }
            let now = seconds(CMTimebaseGetTime(timebase));
            // A seek, or drift from the clock: catch up.
            if !now.is_finite() || (now - playback.position).abs() > 0.25 {
                CMTimebaseSetTime(timebase, time(playback.position));
                changed = true;
            }
        }
    }
    changed
}

/// A timebase on the host clock, stopped at zero, if one can be made.
fn make_timebase() -> Option<CFRetained<CMTimebase>> {
    type Create =
        unsafe extern "C" fn(CFAllocatorRef, CMClockRef, *mut *const CMTimebase) -> OSStatus;
    // The second is the first's older name, deprecated since macOS 12.
    let create = symbol(c"CMTimebaseCreateWithSourceClock")
        .or_else(|| symbol(c"CMTimebaseCreateWithMasterClock"))?;
    // SAFETY: both functions take these arguments, and make a timebase
    // that's ours.
    unsafe {
        let create: Create = std::mem::transmute(create);
        let mut timebase = ptr::null();
        if create(
            kCFAllocatorDefault,
            CMClockGetHostTimeClock(),
            &mut timebase,
        ) != 0
        {
            return None;
        }
        let timebase = owned(timebase)?;
        CMTimebaseSetTime(&timebase, kCMTimeZero);
        CMTimebaseSetRate(&timebase, 0.0);
        Some(timebase)
    }
}

/// IOSurface-backed pixel buffers of one format and size, made again when
/// either changes.
#[derive(Default)]
pub(super) struct Buffers {
    pool: Option<(CVPixelBufferPool, (u32, usize, usize))>,
}

impl Buffers {
    pub(super) fn get(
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
struct Turner {
    session: *mut c_void,
    rotate: Rotate,
    invalidate: unsafe extern "C" fn(*mut c_void),
    /// What the session is set to.
    set_to: Option<Orientation>,
    buffers: Buffers,
}

impl Turner {
    fn new() -> Result<Self> {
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

    fn turn(&mut self, buffer: &CVPixelBuffer, orientation: Orientation) -> Result<CVPixelBuffer> {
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
#[path = "tests/mod+macos.rs"]
mod tests;
