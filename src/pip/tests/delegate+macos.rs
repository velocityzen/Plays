use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use futures::channel::mpsc::{self, UnboundedReceiver};
use objc2::runtime::ProtocolObject;
use objc2_av_foundation::AVSampleBufferDisplayLayer;
use objc2_av_kit::AVPictureInPictureControllerContentSource;
use objc2_core_media::{kCMTimeIndefinite, kCMTimeInvalid};
use objc2_foundation::ns_string;

use super::*;
use crate::pip::Playback;
use crate::pip::os::supported;

/// A delegate sharing `playback` with the block, the block's side, and
/// what it's sent.
fn delegate(playback: Playback) -> (Retained<Delegate>, Arc<Shared>, UnboundedReceiver<PipEvent>) {
    let (events, sent) = mpsc::unbounded();
    let shared = Arc::new(Shared {
        playback: Mutex::new(playback),
        events,
    });
    (Delegate::new(Arc::clone(&shared)), shared, sent)
}

/// A controller of a layer of its own, showing for `delegate`, as
/// `Pip::new` makes one.
fn controller(delegate: &Delegate) -> Retained<AVPictureInPictureController> {
    // SAFETY: AVFoundation's and AVKit's objects, made as `Pip::new` makes
    // them.
    unsafe {
        let layer = AVSampleBufferDisplayLayer::new();
        let source =
            AVPictureInPictureControllerContentSource::initWithSampleBufferDisplayLayer_playbackDelegate(
                AVPictureInPictureControllerContentSource::alloc(),
                &layer,
                ProtocolObject::from_ref(delegate),
            );
        msg_send![AVPictureInPictureController::alloc(), initWithContentSource: &*source]
    }
}

/// Press `controller`'s skip button for `interval`, as AVKit sends it to
/// `delegate`, which is done with it at once.
fn skip(delegate: &Delegate, controller: &AVPictureInPictureController, interval: CMTime) {
    let skipped = Arc::new(AtomicBool::new(false));
    let done = RcBlock::new({
        let skipped = Arc::clone(&skipped);
        move || skipped.store(true, Ordering::Relaxed)
    });
    // SAFETY: sent as AVKit's protocol declares it.
    let _: () = unsafe {
        msg_send![
            delegate,
            pictureInPictureController: controller,
            skipByInterval: interval,
            completionHandler: &*done
        ]
    };
    assert!(skipped.load(Ordering::Relaxed), "done");
}

// Sent each method as AVKit sends it, through the runtime, which checks
// the types sent and answered against those the class was made with,
// which were checked against AVKit's protocols.
#[test]
fn the_delegate_answers_for_the_block_and_tells_it_what_the_window_asks() {
    assert!(supported(), "Picture in Picture of sample buffers");
    let playback = Playback {
        playing: false,
        position: 0.0,
        duration: Some(90.0),
    };
    let (delegate, shared, mut sent) = delegate(playback);
    let controller = controller(&delegate);
    let controller = &*controller;
    let mut next = || sent.try_recv().ok();
    // SAFETY: each sent as AVKit's protocols declare it.
    unsafe {
        let paused: bool =
            msg_send![&delegate, pictureInPictureControllerIsPlaybackPaused: controller];
        assert!(paused);
        let _: () = msg_send![&delegate, pictureInPictureController: controller, setPlaying: true];
        assert!(shared.playback.lock().playing);
        assert!(matches!(next(), Some(PipEvent::SetPlaying(true))));
        let paused: bool =
            msg_send![&delegate, pictureInPictureControllerIsPlaybackPaused: controller];
        assert!(!paused);

        let range: CMTimeRange =
            msg_send![&delegate, pictureInPictureControllerTimeRangeForPlayback: controller];
        assert_eq!((seconds(range.start), seconds(range.duration)), (0.0, 90.0));
        shared.playback.lock().duration = None;
        let range: CMTimeRange =
            msg_send![&delegate, pictureInPictureControllerTimeRangeForPlayback: controller];
        assert_eq!(
            (seconds(range.start), seconds(range.duration)),
            (f64::NEG_INFINITY, f64::INFINITY),
            "live"
        );

        skip(&delegate, controller, time(-15.0));
        assert!(matches!(next(), Some(PipEvent::Skip(Seconds(-15.0)))));

        let restored = Arc::new(Mutex::new(None));
        let done = RcBlock::new({
            let restored = Arc::clone(&restored);
            move |answer: Bool| *restored.lock() = Some(answer.as_bool())
        });
        let _: () = msg_send![
            &delegate,
            pictureInPictureController: controller,
            restoreUserInterfaceForPictureInPictureStopWithCompletionHandler: &*done
        ];
        assert_eq!(*restored.lock(), Some(true));
        assert!(matches!(next(), Some(PipEvent::Restore)));

        let _: () =
            msg_send![&delegate, pictureInPictureControllerDidStartPictureInPicture: controller];
        assert!(matches!(next(), Some(PipEvent::Started)));
        let _: () =
            msg_send![&delegate, pictureInPictureControllerDidStopPictureInPicture: controller];
        assert!(matches!(next(), Some(PipEvent::Stopped)));
        let error = NSError::new(42, ns_string!("PlaysTests"));
        let _: () = msg_send![
            &delegate,
            pictureInPictureController: controller,
            failedToStartPictureInPictureWithError: &*error
        ];
        assert!(
            matches!(next(), Some(PipEvent::Failed(why)) if why.contains("42")),
            "said why"
        );

        // The block gone, it's told nothing, but the window's answered.
        delegate.forget();
        let _: () = msg_send![&delegate, pictureInPictureController: controller, setPlaying: false];
        assert!(shared.playback.lock().playing, "as it was");
        let paused: bool =
            msg_send![&delegate, pictureInPictureControllerIsPlaybackPaused: controller];
        assert!(paused);
        skip(&delegate, controller, time(15.0));
    }
    assert!(next().is_none(), "nothing more");
}

#[test]
fn a_skip_by_an_interval_that_isnt_a_number_of_seconds_goes_nowhere() {
    assert!(supported(), "Picture in Picture of sample buffers");
    let playback = Playback {
        playing: false,
        position: 0.0,
        duration: Some(90.0),
    };
    let (delegate, _shared, mut sent) = delegate(playback);
    let controller = controller(&delegate);
    skip(&delegate, &controller, time(15.0));
    assert!(matches!(
        sent.try_recv().ok(),
        Some(PipEvent::Skip(Seconds(15.0)))
    ));
    // SAFETY: reading CoreMedia's constants.
    let intervals = unsafe {
        [
            kCMTimeInvalid,
            kCMTimeIndefinite,
            kCMTimePositiveInfinity,
            kCMTimeNegativeInfinity,
        ]
    };
    for interval in intervals {
        skip(&delegate, &controller, interval);
        assert!(sent.try_recv().is_err(), "skipped by {}", seconds(interval));
    }
}
