//! The player's window as the screen shows it, through ScreenCaptureKit, at
//! up to 240 pictures a second: each picture of its video shrunk to a
//! thumbnail as it comes, with the host time it was shown at. Only the
//! player's windows are taken, so another app's over them can't change
//! what's matched.

use std::slice;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGDisplayCopyDisplayMode, CGDisplayMode, CGWindowLevelForKey, CGWindowLevelKey,
};
use objc2_core_media::{CMSampleBuffer, CMTime, CMTimeFlags};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVReturnSuccess,
};
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCStream, SCStreamConfiguration,
    SCStreamOutput, SCStreamOutputType, SCWindow,
};

use crate::thumb::{Rect, Thumb};

/// The fewest seconds between pictures: a 240 Hz screen's.
const EVERY: i32 = 240;
/// How long ScreenCaptureKit may take to answer.
const ANSWER: Duration = Duration::from_secs(10);
/// BGRA, as a four-character code.
const BGRA: u32 = u32::from_be_bytes(*b"BGRA");

/// What's handed from one of ScreenCaptureKit's queues to the thread
/// waiting for it.
struct Handed<T>(T);

/// What ScreenCaptureKit lists: what's on screen, or why it couldn't say.
type Listing = Result<Retained<SCShareableContent>, String>;

// SAFETY: what's handed over is a snapshot ScreenCaptureKit made and
// doesn't change again, or an error, each read on one thread at a time.
// Only that: any other object of AppKit's or ScreenCaptureKit's may have
// to stay on its thread.
unsafe impl Send for Handed<Listing> {}

/// The windows and displays on screen.
pub struct Screen {
    content: Retained<SCShareableContent>,
}

/// A window of the player's, where it is on the screen, in points from
/// the top left of the main display.
pub struct Window {
    pub frame: Rect,
    pid: i32,
    window: Retained<SCWindow>,
}

/// The handler ScreenCaptureKit lists what's on screen to.
type Listed = block2::DynBlock<dyn Fn(*mut SCShareableContent, *mut NSError)>;

impl Screen {
    /// What's on screen now.
    pub fn now() -> Result<Self, String> {
        // SAFETY: the handler takes what ScreenCaptureKit hands it as its
        // signature says.
        Self::listed(|handler| unsafe {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
                true, true, handler,
            );
        })
    }

    /// The app other than `window`'s whose window is over `area` of it,
    /// in points from the top left of the main display, if one is, by name.
    /// The pointer, a window of its own, isn't one.
    pub fn over(window: &Window, area: Rect) -> Result<Option<String>, String> {
        // SAFETY: as in `now`, of the windows over `window`'s.
        let above = Self::listed(|handler| unsafe {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnlyAboveWindow_completionHandler(
                true, &window.window, handler,
            );
        })?;
        // SAFETY: reading the snapshot's windows, and of each its owner,
        // frame and whether it shows, which ScreenCaptureKit filled in.
        let windows = unsafe { above.content.windows() };
        let pointer = CGWindowLevelForKey(CGWindowLevelKey::CursorWindowLevelKey);
        Ok(windows.iter().find_map(|other: Retained<SCWindow>| {
            // SAFETY: as above.
            let (owner, frame, shows, layer) = unsafe {
                (
                    other.owningApplication(),
                    other.frame(),
                    other.isOnScreen(),
                    other.windowLayer(),
                )
            };
            if layer >= pointer as isize {
                return None;
            }
            // SAFETY: reading the owner's process and name.
            let (pid, name) = owner.map_or((None, None), |app| unsafe {
                (
                    Some(app.processID()),
                    Some(app.applicationName().to_string()),
                )
            });
            (shows && pid != Some(window.pid) && overlap(rect_of(frame), area)).then(|| {
                name.filter(|name| !name.is_empty())
                    .unwrap_or_else(|| "macOS".to_owned())
            })
        }))
    }

    /// What `ask` has ScreenCaptureKit list to the handler it's given.
    fn listed(ask: impl FnOnce(&Listed)) -> Result<Self, String> {
        let (send, receive) = mpsc::channel();
        let handler = RcBlock::new(
            move |content: *mut SCShareableContent, error: *mut NSError| {
                // SAFETY: ScreenCaptureKit hands over a content or an error,
                // each valid for this call; retaining keeps it past it.
                let answer: Listing = unsafe {
                    Retained::retain(content).ok_or_else(|| describe(Retained::retain(error)))
                };
                let _ = send.send(Handed(answer));
            },
        );
        ask(&handler);
        let Handed(answer) = receive
            .recv_timeout(ANSWER)
            .map_err(|_| "ScreenCaptureKit didn't list what's on screen")?;
        Ok(Self { content: answer? })
    }

    /// The biggest ordinary window of the process `pid` on screen, if it
    /// has one wider than `wider_than` points.
    pub fn window_of(&self, pid: i32, wider_than: f64) -> Option<Window> {
        // SAFETY: reading the snapshot's windows, and of each its layer,
        // owner and frame, which ScreenCaptureKit filled in making it.
        let windows = unsafe { self.content.windows() };
        let found = windows.iter().filter_map(|window: Retained<SCWindow>| {
            // SAFETY: as above.
            let (layer, owner, frame) = unsafe {
                (
                    window.windowLayer(),
                    window.owningApplication().map(|app| app.processID()),
                    window.frame(),
                )
            };
            (layer == 0 && owner == Some(pid) && frame.size.width > wider_than).then(|| Window {
                frame: rect_of(frame),
                pid,
                window,
            })
        });
        found.max_by(|a, b| a.frame.width.total_cmp(&b.frame.width))
    }

    /// How many times a second the display `window` is on refreshes: 60
    /// for one that doesn't say, as Apple's built-in LCDs don't.
    pub fn refresh_rate(&self, window: &Window) -> Option<f64> {
        let display = self.display_of(window)?;
        // SAFETY: reading the display's id.
        let mode = CGDisplayCopyDisplayMode(unsafe { display.displayID() })?;
        let rate = CGDisplayMode::refresh_rate(Some(&mode));
        Some(if rate > 0.0 { rate } else { 60.0 })
    }

    /// The display the middle of `window` is on.
    fn display_of(&self, window: &Window) -> Option<Retained<SCDisplay>> {
        let middle = (
            window.frame.x + window.frame.width / 2.0,
            window.frame.y + window.frame.height / 2.0,
        );
        // SAFETY: reading the snapshot's displays and their frames.
        let displays = unsafe { self.content.displays() };
        displays.iter().find(|display| {
            // SAFETY: as above.
            let frame = rect_of(unsafe { display.frame() });
            (frame.x..frame.x + frame.width).contains(&middle.0)
                && (frame.y..frame.y + frame.height).contains(&middle.1)
        })
    }
}

/// The window's pictures, each shrunk as it comes.
pub struct Capture {
    stream: Retained<SCStream>,
    pictures: Arc<Pictures>,
    // Kept for as long as the stream may call it.
    _output: Retained<Output>,
}

impl Capture {
    /// `window`'s pictures, at its size in points, each its part `video`
    /// shrunk, `video` in points from the window's top left.
    pub fn start(screen: &Screen, window: &Window, video: Rect) -> Result<Self, String> {
        let display = screen
            .display_of(window)
            .ok_or("the window isn't on a display")?;
        // SAFETY: reading the display's frame.
        let on = rect_of(unsafe { display.frame() });
        let config = configuration(window.frame, on);
        let pictures = Arc::new(Pictures {
            video,
            taken: Mutex::new(Vec::new()),
        });
        let output = Output::new(pictures.clone());
        // SAFETY: reading the window's owner.
        let app = unsafe { window.window.owningApplication() }.ok_or("the window has no app")?;
        // SAFETY: a filter of the player's windows on the display, a
        // stream of it as configured, and the output added for its screen
        // pictures, called on a queue of its own.
        let stream = unsafe {
            let filter = SCContentFilter::initWithDisplay_includingApplications_exceptingWindows(
                SCContentFilter::alloc(),
                &display,
                &NSArray::from_retained_slice(&[app]),
                &NSArray::new(),
            );
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &config,
                None,
            );
            let queue = DispatchQueue::new("test-screen-bench.capture", None);
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*output),
                    SCStreamOutputType::Screen,
                    Some(&queue),
                )
                .map_err(|error| describe(Some(error)))?;
            stream
        };
        // SAFETY: the stream is set up; the handler is called once.
        answered(|handler| unsafe { stream.startCaptureWithCompletionHandler(Some(handler)) })?;
        Ok(Self {
            stream,
            pictures,
            _output: output,
        })
    }

    /// The last picture taken, if one has been.
    pub fn latest(&self) -> Option<Thumb> {
        let taken = self
            .pictures
            .taken
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        taken.last().map(|(_, thumb)| thumb.clone())
    }

    /// Stop, and the pictures taken: when each was shown, and it shrunk.
    pub fn stop(self) -> Vec<(f64, Thumb)> {
        // SAFETY: the stream is capturing; the handler is called once.
        let _ = answered(|handler| unsafe {
            self.stream.stopCaptureWithCompletionHandler(Some(handler))
        });
        let mut taken = self
            .pictures
            .taken
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *taken)
    }
}

/// A stream of `window`, on the display at `on`, at its size in points,
/// in BGRA, as often as a 240 Hz screen shows pictures, without the
/// pointer.
fn configuration(window: Rect, on: Rect) -> Retained<SCStreamConfiguration> {
    // SAFETY: a configuration made and set before any stream uses it.
    unsafe {
        let config = SCStreamConfiguration::new();
        config.setSourceRect(CGRect::new(
            CGPoint::new(window.x - on.x, window.y - on.y),
            CGSize::new(window.width, window.height),
        ));
        config.setWidth(window.width.round() as usize);
        config.setHeight(window.height.round() as usize);
        config.setMinimumFrameInterval(CMTime {
            value: 1,
            timescale: EVERY,
            flags: CMTimeFlags::Valid,
            epoch: 0,
        });
        config.setQueueDepth(8);
        config.setShowsCursor(false);
        config.setPixelFormat(BGRA);
        config
    }
}

/// What `call` starts finished, as the handler it's given says: an error
/// if it failed or didn't say.
fn answered(call: impl FnOnce(&block2::DynBlock<dyn Fn(*mut NSError)>)) -> Result<(), String> {
    let (send, receive) = mpsc::channel();
    let handler = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: the error ScreenCaptureKit hands over, if any, valid for
        // this call; retaining keeps it past it.
        let error = unsafe { Retained::retain(error) };
        let _ = send.send(error.map(|error| describe(Some(error))));
    });
    call(&handler);
    match receive.recv_timeout(ANSWER) {
        Ok(None) => Ok(()),
        Ok(Some(error)) => Err(error),
        Err(_) => Err("ScreenCaptureKit didn't answer".to_owned()),
    }
}

/// What `error` says, or that there wasn't one.
fn describe(error: Option<Retained<NSError>>) -> String {
    error.map_or_else(
        || "ScreenCaptureKit failed without saying why".to_owned(),
        |error| error.localizedDescription().to_string(),
    )
}

/// Whether `a` and `b` share any of their area.
fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

fn rect_of(rect: CGRect) -> Rect {
    Rect {
        x: rect.origin.x,
        y: rect.origin.y,
        width: rect.size.width,
        height: rect.size.height,
    }
}

/// The pictures taken so far, and the part of each that's the video.
struct Pictures {
    video: Rect,
    taken: Mutex<Vec<(f64, Thumb)>>,
}

impl Pictures {
    /// `buffer`'s picture, if it has one, shrunk and kept with its time.
    fn take(&self, buffer: &CMSampleBuffer) {
        // SAFETY: reading the buffer ScreenCaptureKit hands over, valid for
        // the call this is in.
        let (Some(image), time) = (unsafe { buffer.image_buffer() }, unsafe {
            buffer.presentation_time_stamp().seconds()
        }) else {
            return;
        };
        // SAFETY: the picture is locked for reading while it's read.
        if unsafe { CVPixelBufferLockBaseAddress(&image, CVPixelBufferLockFlags::ReadOnly) }
            != kCVReturnSuccess
        {
            return;
        }
        let (width, height) = (
            CVPixelBufferGetWidth(&image),
            CVPixelBufferGetHeight(&image),
        );
        let stride = CVPixelBufferGetBytesPerRow(&image);
        let base = CVPixelBufferGetBaseAddress(&image).cast::<u8>();
        let thumb = (!base.is_null()).then(|| {
            // SAFETY: a locked BGRA picture of `height` rows `stride` bytes
            // apart starts at `base`.
            let pixels = unsafe { slice::from_raw_parts(base, stride * height) };
            Thumb::of_bgra(pixels, stride, width, height, self.video)
        });
        // SAFETY: unlocking what was locked above.
        unsafe { CVPixelBufferUnlockBaseAddress(&image, CVPixelBufferLockFlags::ReadOnly) };
        if let Some(Some(thumb)) = thumb {
            let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
            taken.push((time, thumb));
        }
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Output has no
    // Drop of its own.
    #[unsafe(super(NSObject))]
    #[name = "ScreenBenchOutput"]
    #[ivars = Arc<Pictures>]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        unsafe fn stream_did_output(
            &self,
            _stream: &SCStream,
            buffer: &CMSampleBuffer,
            kind: SCStreamOutputType,
        ) {
            if kind == SCStreamOutputType::Screen {
                self.ivars().take(buffer);
            }
        }
    }
);

impl Output {
    fn new(pictures: Arc<Pictures>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(pictures);
        // SAFETY: NSObject's init, on an object just allocated.
        unsafe { msg_send![super(this), init] }
    }
}

#[cfg(test)]
#[path = "tests/capture+macos.rs"]
mod tests;
