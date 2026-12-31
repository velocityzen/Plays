use gpui::{point, px, size};
use objc2_core_graphics::CGColor;

use super::*;

#[test]
fn the_layers_are_looked_through_when_the_video_moves_and_now_and_then() {
    let mut lookout = Lookout::default();
    let start = Instant::now();
    let here = [0.0, 0.0, 480.0, 270.0, 480.0, 270.0, 2.0];
    assert!(lookout.due(here, start), "the first time");
    assert!(!lookout.due(here, start + Duration::from_millis(16)));
    assert!(!lookout.due(here, start + Duration::from_millis(400)));
    let bigger = [0.0, 0.0, 640.0, 360.0, 640.0, 360.0, 2.0];
    assert!(
        lookout.due(bigger, start + Duration::from_millis(420)),
        "resized"
    );
    assert!(!lookout.due(bigger, start + Duration::from_millis(440)));
    assert!(
        lookout.due(bigger, start + Duration::from_millis(920)),
        "a while on"
    );
}

unsafe extern "C" {
    fn CMTimebaseGetRate(timebase: &CMTimebase) -> f64;
}

#[test]
fn the_progress_runs_as_playback_does_whichever_buttons_play_it() {
    let timebase = make_timebase().expect("a timebase on the host clock");
    // SAFETY: a timebase, asked its rate.
    let rate = || unsafe { CMTimebaseGetRate(&timebase) };
    let told = Cell::new(Playback::default());
    let mut running = None;
    let mut keep = |playing, position| {
        let duration = Some(10.0);
        let playback = Playback {
            playing,
            position,
            duration,
        };
        keep_up(
            Some(&timebase),
            &mut running,
            told.replace(playback),
            playback,
        );
    };
    keep(true, 0.0);
    assert_eq!(rate(), 1.0, "running with playback");
    // Paused from the window, which says so first, then the block.
    told.set(Playback {
        playing: false,
        ..told.get()
    });
    keep(false, 0.1);
    assert_eq!(rate(), 0.0, "stopped with playback");
    // Played and paused from the block, then played from the window.
    keep(true, 0.1);
    keep(false, 0.2);
    told.set(Playback {
        playing: true,
        ..told.get()
    });
    keep(true, 0.2);
    assert_eq!(rate(), 1.0, "running again");
}

#[test]
fn the_layer_goes_where_the_block_is_from_the_windows_top_left_either_way_up() {
    let window = CALayer::new();
    window.setBounds(CGRect::new(CGPoint::ZERO, CGSize::new(800.0, 600.0)));
    let layer = CALayer::new();
    let block = Bounds::new(point(px(100.0), px(50.0)), size(px(320.0), px(180.0)));
    place(&layer, &window, block);
    let size = CGSize::new(320.0, 180.0);
    assert_eq!(layer.frame(), CGRect::new(CGPoint::new(100.0, 370.0), size));
    window.setGeometryFlipped(true);
    place(&layer, &window, block);
    assert_eq!(layer.frame(), CGRect::new(CGPoint::new(100.0, 50.0), size));
}

#[test]
fn whats_filled_and_showing_over_the_video_is_what_covers_it() {
    let black = CGColor::new_generic_gray(0.0, 1.0);
    let filled = || {
        let layer = CALayer::new();
        layer.setBackgroundColor(Some(&black));
        layer
    };
    let (holder, video) = (CALayer::new(), CALayer::new());
    let (under, over, clear, hidden) = (filled(), filled(), CALayer::new(), filled());
    hidden.setHidden(true);
    for layer in [&under, &video, &over, &clear, &hidden] {
        holder.addSublayer(layer);
    }
    let covers = covering(&holder, &video);
    assert!(
        matches!(&covers[..], [Cover::Layer(layer)] if ptr::eq(&**layer, &*over)),
        "only what's over it"
    );
    covers[0].hide();
    assert!(over.isHidden());
    assert!(covering(&holder, &video).is_empty());
    // No view draws these, so they're in no window.
    assert!(hosting_window(&video).is_none());
}

#[test]
fn picture_in_picture_is_there_from_macos_26() {
    for major in [12, 14, 15] {
        assert!(!shows_its_own_frames(major), "macOS {major}");
    }
    // 16 is what 26 says it is to apps built for the ones before.
    for major in [16, 26, 27] {
        assert!(shows_its_own_frames(major), "macOS {major}");
    }
}

#[test]
fn the_system_is_named_as_apple_names_it() {
    assert_eq!(named(15, 7, 5), "macOS 15.7.5");
    assert_eq!(named(15, 7, 0), "macOS 15.7");
    assert_eq!(named(26, 0, 0), "macOS 26");
    assert_eq!(named(26, 0, 1), "macOS 26.0.1");
    assert!(system().starts_with("macOS "), "{}", system());
}
