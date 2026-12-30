//! The view controller that Quick Look asks for a preview.
//!
//! Quick Look creates one for each file, and gives it the file with
//! `preparePreviewOfFileAtURL:completionHandler:`. It shows a spinner until
//! the controller calls the completion handler.
//!
//! Finder loads a preview again when the file changes, also if only an attribute
//! of it does, as just after the user opened it. Quick Look then prepares a
//! second controller for the file while the first one still shows. It closes the
//! first one, and shows the second one, which continues where the first one
//! stopped.
//!
//! If the user closes the panel and opens it again, Quick Look closes the first
//! controller before it prepares the second one. The file then starts again.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::Instant;

use block2::{DynBlock, RcBlock};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{
    ClassType, DefinedClass, Encode, MainThreadOnly, define_class, extern_protocol, msg_send, sel,
};
use objc2_app_kit::{
    NSApplication, NSButton, NSEventType, NSMenu, NSMenuItem, NSScreen, NSSlider, NSViewController,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSBundle, NSError, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer, NSURL,
};

use crate::controls::{Move, Place, plays_by_itself};
use crate::layout::wanted_size;
use crate::menus::{Menu, Pick};
use crate::popup;
use crate::preview::{Content, Preview, Stop};
use crate::sound::Sound;
use crate::view::{Actions, PreviewView};
use crate::volume;

/// The seconds between two looks at the player. Its frames do not wait for
/// this: the video layer draws each of them when it is due.
const TICK: f64 = 1.0 / 30.0;
/// The seconds that the buttons skip back and forward.
const SKIP: f64 = 15.0;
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

/// Runs the program as an extension until macOS ends it, and returns the exit
/// status. Only `main.c` calls it, on the main thread.
// SAFETY: nothing else in the program has this name.
#[unsafe(no_mangle)]
pub extern "C" fn plays_preview_main() -> i32 {
    // Registers the class, which macOS looks for by its name.
    let _ = PreviewController::class();
    // SAFETY: an app extension needs no arguments, and this is the main
    // thread, which has done nothing else yet.
    unsafe { NSExtensionMain(0, ptr::null()) }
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
    place: Cell<Place>,
    /// Where the controller before it stopped, if Quick Look loaded the file
    /// again.
    stop: RefCell<Option<Stop>>,
    /// The controller that Quick Look prepared for the same file since.
    next: RefCell<Weak<PreviewController>>,
    /// The open menu, and what each of its items changes.
    menu: RefCell<Option<Retained<NSMenu>>>,
    picks: RefCell<Vec<Pick>>,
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
            let actions = Actions {
                toggle: sel!(togglePlaying:),
                skips: [sel!(skipBack:), sel!(skipForward:)],
                move_to: sel!(moveTo:),
                open_menu: sel!(openMenu:),
                toggle_volume: sel!(toggleVolume:),
                set_volume: sel!(setVolume:),
            };
            let view = PreviewView::new(frame, self, &actions, self.mtm());
            self.setView(&view);
            self.setPreferredContentSize(size);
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
            self.ivars().place.set(Place::Away);
            self.close();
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

        #[unsafe(method(skipBack:))]
        fn skip_back(&self, _sender: &NSObject) {
            self.skip(-SKIP);
        }

        #[unsafe(method(skipForward:))]
        fn skip_forward(&self, _sender: &NSObject) {
            self.skip(SKIP);
        }

        #[unsafe(method(toggleVolume:))]
        fn toggle_volume(&self, _sender: &NSObject) {
            if let Some(view) = self.preview_view() {
                view.toggle_volume(Instant::now());
            }
        }

        #[unsafe(method(setVolume:))]
        fn set_volume(&self, slider: &NSSlider) {
            let volume = slider.doubleValue() as f32;
            if let Some(playing) = self.ivars().preview.borrow_mut().as_mut() {
                playing.preview.set_volume(volume);
            }
            volume::keep(volume);
            if let Some(view) = self.preview_view() {
                view.volume_changed(Instant::now());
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

        #[unsafe(method(openMenu:))]
        fn open_menu(&self, button: &NSButton) {
            if let Some(&menu) = usize::try_from(button.tag()).ok().and_then(|at| Menu::ALL.get(at)) {
                self.show_menu(menu, button);
            }
        }

        #[unsafe(method(pick:))]
        fn pick(&self, item: &NSMenuItem) {
            let at = usize::try_from(item.tag()).ok();
            let pick = at.and_then(|at| self.ivars().picks.borrow().get(at).copied());
            if let Some(pick) = pick
                && let Some(playing) = self.ivars().preview.borrow_mut().as_mut()
            {
                playing.preview.pick(pick);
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
        self.take_over();
    }

    /// Follows the controller that shows the same file now, if there is one, as
    /// Quick Look loads the file again. One that closed, or that the panel left,
    /// does not count: the user then opens the file again.
    fn take_over(&self) {
        let Some(before) = PLAYS.with_borrow(Weak::load) else {
            return;
        };
        if ptr::eq(&*before, self)
            || before.ivars().file != self.ivars().file
            || !matches!(before.ivars().place.get(), Place::Shown | Place::Panel)
        {
            return;
        }
        before.ivars().next.replace(Weak::from(self));
        // Its first picture is near the last one of the other.
        if let Some(before) = before.ivars().preview.borrow().as_ref()
            && let Some(playing) = self.ivars().preview.borrow_mut().as_mut()
        {
            playing.preview.seek(before.preview.stop().position);
        }
    }

    /// Tells the next controller for the file, if there is one, where this one is
    /// now. Only the first call does, as this one pauses and closes afterwards.
    fn hand_over(&self) {
        let Some(next) = self.ivars().next.take().load() else {
            return;
        };
        if let Some(playing) = self.ivars().preview.borrow().as_ref()
            && next.ivars().place.get() == Place::Away
        {
            next.ivars().stop.replace(Some(playing.preview.stop()));
        }
    }

    /// Starts the preview at the place where it shows now, as the controller
    /// before it stopped, if there is one.
    fn begin(&self) {
        let stop = self.ivars().stop.take();
        if let Some(stop) = &stop
            && let Some(playing) = self.ivars().preview.borrow_mut().as_mut()
        {
            playing.preview.continue_from(stop);
        }
        if stop.map_or_else(|| self.plays_by_itself(), |stop| stop.is_playing) {
            self.play();
        }
    }

    /// Whether a preview plays by itself where this one is.
    fn plays_by_itself(&self) -> bool {
        plays_by_itself(self.mode(), self.view().bounds().size.width)
    }

    /// Starts a player for the file at `path`. It waits on its first frame.
    fn start(&self, path: &Path, done: Option<Done>) {
        let sound = Sound::new();
        let preview = Preview::open(path, sound.mixer(), volume::last(), Instant::now());
        self.ivars().preview.replace(Some(Playing {
            preview,
            sound,
            done,
        }));
        self.start_ticking();
    }

    /// Quick Look shows the preview. In the panel, the file plays once its
    /// window is there, as the panel can move on before that.
    fn appear(&self) {
        self.ivars().place.set(Place::Shown);
        let file = self.ivars().file.borrow().clone();
        if let Some(path) = file
            && self.ivars().preview.borrow().is_none()
        {
            self.start(&path, None);
        }
        self.start_ticking();
        if !self.plays_by_itself() {
            self.begin();
        }
    }

    /// Plays or pauses if the preview came into the panel, or left it. Quick
    /// Look does not tell the preview that the panel shows another file.
    fn follow_panel(&self) {
        let level = self.view().window().map_or(0, |window| window.level());
        let (place, moved) = self.ivars().place.get().at_level(level);
        self.ivars().place.set(place);
        match moved {
            Some(Move::In) if self.plays_by_itself() => self.begin(),
            Some(Move::Out) => {
                self.close_menu();
                // It can leave the panel just before it closes.
                self.hand_over();
                self.pause();
            }
            Some(Move::In) | None => {}
        }
    }

    /// Plays the file. The preview that played before pauses.
    fn play(&self) {
        let before = PLAYS.replace(Weak::from(self)).load();
        if let Some(before) = before
            && !ptr::eq(&*before, self)
        {
            before.pause();
        }
        if let Some(playing) = self.ivars().preview.borrow_mut().as_mut() {
            playing.sound.play();
            playing.preview.play();
        }
    }

    /// Shows the items of `menu` over its `button`, until the menu closes.
    fn show_menu(&self, menu: Menu, button: &NSButton) {
        let items = (self.ivars().preview.borrow().as_ref())
            .map_or(Vec::new(), |playing| playing.preview.items(menu));
        let Some(view) = self.preview_view().filter(|_| !items.is_empty()) else {
            return;
        };
        let menu = popup::menu(&items, self, sel!(pick:), self.mtm());
        (self.ivars().picks).replace(items.into_iter().map(|item| item.pick).collect());
        self.ivars().menu.replace(Some(menu.clone()));
        view.menu_opened();
        popup::open(&menu, button);
        view.menu_closed(Instant::now());
        self.ivars().menu.take();
    }

    /// Closes the menu that is open.
    fn close_menu(&self) {
        if let Some(menu) = self.ivars().menu.take() {
            menu.cancelTrackingWithoutAnimation();
        }
    }

    fn skip(&self, seconds: f64) {
        if let Some(playing) = self.ivars().preview.borrow_mut().as_mut() {
            playing.preview.skip(seconds);
        }
        self.tick();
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

    /// Ends the player, its sound and the timer. The next controller for the
    /// file continues from there.
    fn close(&self) {
        self.stop_ticking();
        self.close_menu();
        self.hand_over();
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
        self.follow_panel();
        if self.ivars().place.get() == Place::Left {
            return;
        }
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
            if self.ivars().place.get() == Place::Away {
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
