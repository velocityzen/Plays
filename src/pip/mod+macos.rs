//! Picture in Picture with AppKit and AVKit.
//!
//! A layer lies over the block in the layer tree of its window, as AVKit
//! requires. An `AVPictureInPictureController` shows the content of this layer
//! in the floating window. It reports the buttons and the state of that window
//! to a delegate, `PlaysPictureInPictureDelegate`.
//!
//! AVKit moves the video of the layer into the floating window, but at a size
//! of its own. Plays therefore makes the video fill the window while it is
//! open. The layer stays over the block, hidden.
//!
//! The player decides when each frame is due, and its sample buffer is marked
//! to show immediately. The timebase of the layer is only for the progress bar
//! of the window. A timebase is a clock that Core Media can follow.
//!
//! Each frame goes through these steps:
//!
//! - VideoToolbox surfaces keep their color tags, and HDR stays HDR. Converted
//!   frames are copied into BGRA buffers.
//! - VideoToolbox rotates and mirrors the frame. If it cannot, `compose` does
//!   this later.
//! - The GPU crops the frame, and scales it to the size of the window in
//!   pixels.
//! - One pass on the GPU (`compose`) changes Dolby Vision into plain HDR10,
//!   applies the gamma, and draws the subtitles.
//!
//! When the size of the frames changes, AVKit lays out the video again, too
//! large. `follow_window` corrects this.

use std::cell::Cell;
use std::ptr;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use core_foundation::array::{CFArrayGetCount, CFArrayGetValueAtIndex};
use core_foundation::base::{CFAllocatorRef, OSStatus, TCFType, kCFAllocatorDefault};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionarySetValue, CFMutableDictionaryRef};
use core_foundation::string::CFString;
use core_video::buffer::{CVBufferSetAttachment, kCVAttachmentMode_ShouldPropagate};
use core_video::image_buffer::{
    CVImageBufferColorPrimaries, CVImageBufferKeys, kCVImageBufferTransferFunction_sRGB,
};
use core_video::pixel_buffer::{CVPixelBuffer, kCVPixelFormatType_32BGRA};
use futures::channel::mpsc::UnboundedSender;
use gpui::{Bounds, Pixels, RenderImage, Window};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2::{AllocAnyThread, Message, msg_send};
use objc2_app_kit::{NSView, NSWindow};
use objc2_av_foundation::{
    AVLayerVideoGravityResizeAspect, AVQueuedSampleBufferRenderingStatus,
    AVSampleBufferDisplayLayer,
};
use objc2_av_kit::{AVPictureInPictureController, AVPictureInPictureControllerContentSource};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_media::{
    CMFormatDescription, CMSampleTimingInfo, CMTimebase, kCMTimeInvalid, kCMTimeZero,
};
use objc2_foundation::{NSError, NSProcessInfo};
use objc2_quartz_core::{CALayer, CATransaction, CATransform3DIdentity};
use ui::appkit::ns_view;

use super::{PipEvent, Playback, Subtitles};
use delegate::Delegate;
use ffi::{
    CMClockGetHostTimeClock, CMClockRef, CMSampleBufferCreateReadyWithImageBuffer,
    CMSampleBufferGetSampleAttachmentsArray, CMTimebaseGetTime, CMTimebaseSetRate,
    CMTimebaseSetTime, CMVideoFormatDescriptionCreateForImageBuffer,
    CMVideoFormatDescriptionMatchesImageBuffer, kCMSampleAttachmentKey_DisplayImmediately, owned,
    seconds, symbol, time,
};
use frames::{Fitting, Turner, Turning};
use media::framing::Framing;
use media::picture::{Frame as Surface, Look, PictureId};
use media::{Orientation, Picture, videotoolbox};

#[path = "delegate+macos.rs"]
mod delegate;
#[path = "ffi+macos.rs"]
mod ffi;
#[path = "frames+macos.rs"]
mod frames;

pub(super) use frames::Buffers;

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

/// Returns `true` if this Mac can show frames that Plays decodes in Picture in
/// Picture.
///
/// This needs macOS 26 or later. AVKit reports support from macOS 12, but on a
/// Mac it never becomes ready before macOS 26.
pub fn supported() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        let major = NSProcessInfo::processInfo()
            .operatingSystemVersion()
            .majorVersion;
        shows_its_own_frames(major)
            && AnyClass::get(c"AVPictureInPictureControllerContentSource").is_some()
            // SAFETY: a class method without arguments.
            && unsafe { AVPictureInPictureController::isPictureInPictureSupported() }
    })
}

/// Whether macOS `major` shows Picture in Picture of sample buffers: 26 and
/// later, which says it's 16 to apps built for the ones before.
fn shows_its_own_frames(major: isize) -> bool {
    major >= 26 || major == 16
}

/// Returns the name and version of the system for a note, such as "macOS
/// 15.7.5".
pub fn system() -> String {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    let (major, minor, patch) = (
        version.majorVersion,
        version.minorVersion,
        version.patchVersion,
    );
    named(major, minor, patch)
}

/// macOS `major`.`minor`.`patch`, as Apple names it: no ".0" at the end.
fn named(major: isize, minor: isize, patch: isize) -> String {
    match (minor, patch) {
        (0, 0) => format!("macOS {major}"),
        (_, 0) => format!("macOS {major}.{minor}"),
        _ => format!("macOS {major}.{minor}.{patch}"),
    }
}

/// What the delegate shares with the block, on the main thread.
struct Shared {
    /// What the window was last told, which its own buttons change first.
    playback: Cell<Playback>,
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

/// An `NSError`'s description.
fn describe(error: Option<&NSError>) -> String {
    error.map_or_else(
        || "no reason given".into(),
        |error| error.localizedDescription().to_string(),
    )
}

/// A block in Picture in Picture.
///
/// It has the layer for the frames, and the controller of AVKit that shows the
/// layer. When it is dropped, the floating window closes.
pub struct Pip {
    layer: Retained<AVSampleBufferDisplayLayer>,
    controller: Retained<AVPictureInPictureController>,
    delegate: Retained<Delegate>,
    shared: Rc<Shared>,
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
    /// A frame went to the layer, as AVKit needs before it can open the
    /// window.
    has_shown: bool,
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
    /// Creates Picture in Picture for a block.
    ///
    /// `frame` is the area of the picture in `window`, and `live` is `true`
    /// for a live stream. The floating window does not open yet. First pass a
    /// frame to [`show`](Self::show), and then call
    /// [`start_when_possible`](Self::start_when_possible). Everything that
    /// happens to the window comes through `events`.
    ///
    /// # Errors
    ///
    /// Returns an error if the system does not support Picture in Picture, or
    /// if AVKit does not create a controller.
    pub fn new(
        window: &Window,
        frame: Bounds<Pixels>,
        live: bool,
        events: UnboundedSender<PipEvent>,
    ) -> Result<Self> {
        ensure!(supported(), "Picture in Picture needs macOS 26 or later");
        let view = ns_view(window).context("the window has no view")?;
        let superlayer = view.layer().context("the window's view has no layer")?;
        // SAFETY: made on the main thread, as AVFoundation's layers are.
        let layer = unsafe { AVSampleBufferDisplayLayer::new() };
        let timebase = make_timebase();
        let shared = Rc::new(Shared {
            playback: Cell::default(),
            events,
        });
        let delegate = Delegate::new(Rc::clone(&shared));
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
            has_shown: false,
            video: None,
            lookout: Lookout::default(),
            fitting: Fitting::default(),
            revision: 0,
        })
    }

    /// Shows `picture` with the crop, the shape and the rotation of `framing`,
    /// and the gamma of `look`.
    ///
    /// If the window already shows the same picture in the same way, the
    /// method does nothing.
    pub fn show(&mut self, picture: &Picture, framing: &Framing, look: Look) {
        // Converted frames have it already; surfaces get it as drawn.
        let gamma = match picture {
            Picture::Frame(surface) => surface.gamma(look),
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
        match self.enqueue(&buffer) {
            Ok(()) => self.has_shown = true,
            Err(err) => log::warn!("Picture in Picture: {err:#}"),
        }
    }

    /// Returns `true` if at least one frame was given to the layer.
    pub fn has_shown(&self) -> bool {
        self.has_shown
    }

    /// Updates the buttons and the progress bar of the window with the state
    /// of playback.
    pub fn update(&mut self, playback: Playback) {
        let told = self.shared.playback.replace(playback);
        let changed = keep_up(self.timebase.as_deref(), &mut self.running, told, playback);
        if changed {
            // SAFETY: on the main thread, as AVKit's controller is used.
            unsafe { self.controller.invalidatePlaybackState() };
        }
    }

    /// Opens the window if AVKit is ready. AVKit needs a frame in the layer
    /// first.
    ///
    /// Returns `true` if the window was asked to open, now or earlier.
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

    /// Makes the video fill the open window. Call it regularly.
    ///
    /// AVKit gives the video a size that is larger than the window, so that
    /// only a part of the picture shows. It also covers a part of the video
    /// with an opaque view, which this method hides.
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

    /// Returns the size in pixels at which the subtitles must be laid out.
    ///
    /// `picture` is the size of the frames after they are rotated, and
    /// `framing` is how the block shows them.
    pub fn subtitle_size(&self, picture: (u32, u32), framing: &Framing) -> (u32, u32) {
        self.fitting.size(picture, framing)
    }

    /// Sets the subtitles to draw into the next frames. `None` removes them.
    pub fn set_subtitles(&mut self, subtitles: Option<Subtitles>) {
        self.fitting.set_subtitles(subtitles);
        self.revision += 1;
    }

    /// Shows or hides the layer over the block. Hide it while the video is in
    /// the floating window.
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
    told: Playback,
    playback: Playback,
) -> bool {
    let mut changed = told.playing != playback.playing
        || told.duration.is_some() != playback.duration.is_some()
        || told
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

#[cfg(test)]
#[path = "tests/mod+macos.rs"]
mod tests;
