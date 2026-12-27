//! The delegate of the AVKit controller, the class
//! `PlaysPictureInPictureDelegate`.
//!
//! It answers the questions of the floating window for the block, and tells
//! the block about the buttons and the state of the window.

use std::sync::Arc;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_av_kit::{
    AVPictureInPictureController, AVPictureInPictureControllerDelegate,
    AVPictureInPictureSampleBufferPlaybackDelegate,
};
use objc2_core_media::{
    CMTime, CMTimeRange, CMVideoDimensions, kCMTimeNegativeInfinity, kCMTimePositiveInfinity,
    kCMTimeZero,
};
use objc2_foundation::NSError;
use parking_lot::Mutex;

use super::ffi::{seconds, time};
use super::{Shared, describe};
use crate::pip::PipEvent;
use crate::time::Seconds;

/// The delegate's `Shared`, until the block is done with it.
pub(super) struct Ivars {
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
    pub(super) struct Delegate;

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
            // One that isn't a number of seconds goes nowhere.
            let skip = Seconds::finite(seconds(interval));
            if let Some((shared, skip)) = self.shared().zip(skip) {
                shared.send(PipEvent::Skip(skip));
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
    pub(super) fn new(shared: Arc<Shared>) -> Retained<Self> {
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
    pub(super) fn forget(&self) {
        self.ivars().shared.lock().take();
    }
}

#[cfg(test)]
#[path = "tests/delegate+macos.rs"]
mod tests;
