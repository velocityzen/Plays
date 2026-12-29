//! The view controller that Quick Look asks for a preview.
//!
//! Quick Look creates one for each file, and gives it the file with
//! `preparePreviewOfFileAtURL:completionHandler:`. It shows a spinner until
//! the controller calls the completion handler.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr;
use std::time::Instant;

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{
    ClassType, DefinedClass, Encode, MainThreadOnly, define_class, extern_protocol, msg_send, sel,
};
use objc2_app_kit::{
    NSApplication, NSEventType, NSScreen, NSSlider, NSViewController, NSWindow,
    NSWindowDidChangeOcclusionStateNotification, NSWindowOcclusionState,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSBundle, NSError, NSNotification, NSNotificationCenter, NSRunLoop, NSRunLoopCommonModes,
    NSString, NSTimer, NSURL,
};

use crate::controls::plays_by_itself;
use crate::layout::wanted_size;
use crate::preview::{Content, Preview};
use crate::sound::Sound;
use crate::view::PreviewView;

/// The seconds between two looks at the player. Its frames do not wait for
/// this: the video layer draws each of them when it is due.
const TICK: f64 = 1.0 / 30.0;
/// The size of a screen, if there is none.
const NO_SCREEN: CGSize = CGSize::new(1440.0, 900.0);

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    /// Runs the program as an app extension. macOS then creates the principal
    /// class that the property list of the extension names.
    fn NSExtensionMain(argc: i32, argv: *const *const std::ffi::c_char) -> i32;
}

// The framework with the protocol.
#[link(name = "Quartz", kind = "framework")]
unsafe extern "C" {}

extern_protocol!(
    /// Quick Look's protocol for the view controller of a preview.
    ///
    /// # Safety
    ///
    /// The class must be a view controller with the method
    /// `preparePreviewOfFileAtURL:completionHandler:`.
    // SAFETY: the name is the one of the framework.
    pub unsafe trait QLPreviewingController: NSObjectProtocol {}
);

/// Runs the extension until macOS ends it.
pub fn run() -> ExitCode {
    // Registers the class, which macOS looks for by its name.
    let _ = PreviewController::class();
    // SAFETY: an app extension needs no arguments, and this is the main
    // thread, which has done nothing else yet.
    let code = unsafe { NSExtensionMain(0, ptr::null()) };
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

type Done = RcBlock<dyn Fn(*mut NSError)>;

thread_local! {
    /// The controller that played last. No other one plays.
    static PLAYS: RefCell<Weak<PreviewController>> = RefCell::default();
}

/// What the controller holds.
#[derive(Default)]
pub struct Ivars {
    file: RefCell<Option<PathBuf>>,
    preview: RefCell<Option<Playing>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    stage: Cell<Stage>,
}

/// Where the preview is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    /// Quick Look does not show it, or prepares it in advance.
    #[default]
    Away,
    /// The user sees it.
    OnScreen,
    /// Another preview plays instead. The panel can keep this one, and come
    /// back to it. The view does not disappear for AppKit.
    Behind,
}

/// The preview of a file.
struct Playing {
    preview: Preview,
    /// Stops when it goes.
    sound: Sound,
    /// Tells Quick Look that the view is ready, once.
    done: Option<Done>,
}

define_class!(
    /// The principal class of the extension.
    // SAFETY: NSViewController's methods below may all be overridden, and the
    // controller has no `Drop`.
    #[unsafe(super(NSViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "PlaysPreviewController"]
    #[ivars = Ivars]
    pub struct PreviewController;

    unsafe impl NSObjectProtocol for PreviewController {}

    // SAFETY: the method that Quick Look calls is below.
    unsafe impl QLPreviewingController for PreviewController {}

    impl PreviewController {
        /// The initializer that `init` calls too.
        #[unsafe(method_id(initWithNibName:bundle:))]
        fn init_with_nib(
            this: objc2::rc::Allocated<Self>,
            name: Option<&NSString>,
            bundle: Option<&NSBundle>,
        ) -> Option<Retained<Self>> {
            let this = this.set_ivars(Ivars::default());
            // SAFETY: NSViewController's own initializer.
            unsafe { msg_send![super(this), initWithNibName: name, bundle: bundle] }
        }

        #[unsafe(method(loadView))]
        fn load_view(&self) {
            let size = wanted_size(&Content::Opening, self.screen_size());
            let frame = CGRect::new(CGPoint::ZERO, size);
            let (toggle, move_to) = (sel!(togglePlaying:), sel!(moveTo:));
            let view = PreviewView::new(frame, self, toggle, move_to, self.mtm());
            self.setView(&view);
            self.setPreferredContentSize(size);
            // SAFETY: the method is below. The notification center lets go of
            // the controller when the controller goes.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                    self,
                    sel!(windowSeen:),
                    Some(NSWindowDidChangeOcclusionStateNotification),
                    None,
                );
            }
        }

        #[unsafe(method(preparePreviewOfFileAtURL:completionHandler:))]
        fn prepare(&self, url: &NSURL, done: &DynBlock<dyn Fn(*mut NSError)>) {
            self.open(url, done.copy());
        }

        #[unsafe(method(viewDidAppear))]
        fn view_did_appear(&self) {
            // SAFETY: NSViewController's own.
            let _: () = unsafe { msg_send![super(self), viewDidAppear] };
            self.appear();
        }

        #[unsafe(method(viewWillDisappear))]
        fn view_will_disappear(&self) {
            // SAFETY: NSViewController's own.
            let _: () = unsafe { msg_send![super(self), viewWillDisappear] };
            self.ivars().stage.set(Stage::Away);
            self.close();
        }

        /// The panel shows a preview again that it kept. This is all that it
        /// tells the preview.
        #[unsafe(method(windowSeen:))]
        fn window_seen(&self, notification: &NSNotification) {
            if self.ivars().stage.get() != Stage::Behind {
                return;
            }
            let Some(window) = self.view().window() else {
                return;
            };
            let sender = notification.object();
            if sender.is_some_and(|sender| ptr::eq(&*sender, (&raw const *window).cast()))
                && is_seen(&window)
            {
                self.appear();
            }
        }

        #[unsafe(method(togglePlaying:))]
        fn toggle_playing(&self, _sender: &NSObject) {
            let plays = (self.ivars().preview.borrow().as_ref())
                .is_some_and(|playing| playing.preview.is_playing());
            if plays {
                self.pause();
            } else {
                self.play();
            }
            self.tick();
        }

        #[unsafe(method(moveTo:))]
        fn move_to(&self, slider: &NSSlider) {
            let to = slider.doubleValue();
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            let drags = event.is_some_and(|event| {
                matches!(event.r#type(), NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged)
            });
            if let Some(playing) = self.ivars().preview.borrow_mut().as_mut() {
                if drags {
                    playing.preview.scrub(to);
                } else {
                    playing.preview.seek(to);
                }
            }
            self.tick();
        }
    }
);

impl PreviewController {
    /// Opens the file at `url`, instead of the one before it.
    fn open(&self, url: &NSURL, done: Done) {
        self.close();
        let Some(path) = url.to_file_path() else {
            // Quick Look previews files only.
            done.call((ptr::null_mut(),));
            return;
        };
        self.start(&path, Some(done));
        self.ivars().file.replace(Some(path));
    }

    /// Starts a player for the file at `path`. It waits on its first frame.
    fn start(&self, path: &Path, done: Option<Done>) {
        let sound = Sound::new();
        let preview = Preview::open(path, sound.mixer(), Instant::now());
        self.ivars().preview.replace(Some(Playing {
            preview,
            sound,
            done,
        }));
        self.start_ticking();
    }

    /// The user sees the preview now. In the panel, the file plays.
    fn appear(&self) {
        self.ivars().stage.set(Stage::OnScreen);
        let file = self.ivars().file.borrow().clone();
        if let Some(path) = file
            && self.ivars().preview.borrow().is_none()
        {
            self.start(&path, None);
        }
        self.start_ticking();
        if plays_by_itself(self.mode(), self.view().bounds().size.width) {
            self.play();
        }
    }

    /// Plays the file. The preview that played before pauses.
    fn play(&self) {
        let before = PLAYS.replace(Weak::from(self)).load();
        if let Some(before) = before
            && !ptr::eq(&*before, self)
        {
            before.pause();
            before.ivars().stage.set(Stage::Behind);
        }
        self.ivars().stage.set(Stage::OnScreen);
        if let Some(playing) = self.ivars().preview.borrow_mut().as_mut() {
            playing.sound.play();
            playing.preview.play();
        }
    }

    fn pause(&self) {
        if let Some(playing) = self.ivars().preview.borrow_mut().as_mut() {
            playing.preview.pause();
        }
    }

    /// Returns the mode of the preview, or `None` if this version of macOS
    /// does not tell it.
    ///
    /// Quick Look gives it to the controller around this one, which is
    /// private, as is the method.
    fn mode(&self) -> Option<i32> {
        let around = self.parentViewController()?;
        let method = around.class().instance_method(sel!(previewMode))?;
        let returned = method.return_type();
        if !i32::ENCODING.equivalent_to_str(returned.to_str().ok()?) {
            return None;
        }
        // SAFETY: the method takes nothing, and returns such a number.
        Some(unsafe { msg_send![&*around, previewMode] })
    }

    /// Ends the player, its sound and the timer.
    fn close(&self) {
        self.stop_ticking();
        let Some(mut playing) = self.ivars().preview.take() else {
            return;
        };
        if let Some(view) = self.preview_view() {
            view.clear();
        }
        // Without this, Quick Look waits.
        if let Some(done) = playing.done.take() {
            done.call((ptr::null_mut(),));
        }
    }

    fn start_ticking(&self) {
        let this = Weak::from(self);
        let tick = RcBlock::new(move |timer: ptr::NonNull<NSTimer>| match this.load() {
            Some(this) => this.tick(),
            // SAFETY: the run loop hands over its own timer.
            None => unsafe { timer.as_ref() }.invalidate(),
        });
        // SAFETY: the block stays on the main thread, whose run loop has the
        // timer.
        let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(TICK, true, &tick) };
        // Also while the user holds the slider.
        // SAFETY: the mode is a constant of Foundation.
        unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        self.stop_ticking();
        self.ivars().timer.replace(Some(timer));
    }

    fn stop_ticking(&self) {
        if let Some(timer) = self.ivars().timer.take() {
            timer.invalidate();
        }
    }

    /// Moves the player on, and shows its state.
    fn tick(&self) {
        let Some(view) = self.preview_view() else {
            return;
        };
        let now = Instant::now();
        let done = {
            let mut playing = self.ivars().preview.borrow_mut();
            let Some(playing) = playing.as_mut() else {
                return;
            };
            playing.preview.tick();
            let ready = playing.done.is_some() && playing.preview.is_ready(now);
            if ready {
                let size = wanted_size(&playing.preview.content(), self.screen_size());
                self.setPreferredContentSize(size);
            }
            view.update(&playing.preview, now);
            playing.done.take_if(|_| ready)
        };
        if let Some(done) = done {
            done.call((ptr::null_mut(),));
            if self.ivars().stage.get() == Stage::Away {
                // Prepared in advance: its first picture stays.
                self.stop_ticking();
            }
        }
    }

    fn preview_view(&self) -> Option<Retained<PreviewView>> {
        self.isViewLoaded()
            .then(|| self.view())
            .and_then(|view| view.downcast().ok())
    }

    /// The part of the screen that windows can use.
    fn screen_size(&self) -> CGSize {
        NSScreen::mainScreen(self.mtm()).map_or(NO_SCREEN, |screen| screen.visibleFrame().size)
    }
}

/// Returns `true` if the user sees `window`, which has the view of a preview.
/// While the panel keeps a preview behind another one, that window waits in the
/// corner of the panel.
fn is_seen(window: &NSWindow) -> bool {
    window
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible)
        && window.frame().origin != CGPoint::ZERO
}
