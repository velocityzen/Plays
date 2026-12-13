use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::media::picture::PictureId;

#[hegel::test]
fn any_time_is_waited_for(tc: TestCase) {
    let seconds = tc.draw(gs::floats::<f64>());
    let waited = wait_for(seconds);
    if seconds.is_nan() || seconds <= 0.0 {
        assert_eq!(waited, Duration::ZERO);
    } else if seconds < 1e9 {
        assert!((waited.as_secs_f64() - seconds).abs() < 1e-6);
    } else {
        assert!(waited >= Duration::from_secs(999_999_999));
    }
}

/// A frame at `pts`, its picture a single pixel of its own.
fn frame_at(pts: f64) -> VideoFrame {
    let pixel = image::RgbaImage::new(1, 1);
    let image = RenderImage::new(vec![image::Frame::new(pixel)]);
    VideoFrame {
        pts,
        timestamp: None,
        serial: 1,
        picture: Picture::Image(Arc::new(image)),
        lead: false,
    }
}

/// However ticks and a video's layer take turns moving the frame on
/// screen on, as the clock runs: frames show in order, none before it's
/// due; each one taken off the queue goes, once, to the screen, passed
/// over, back to a tick or let go of; and a tick gets back the first frame
/// taken off screen since the last, nothing else.
#[hegel::test]
fn frames_moved_on_by_ticks_and_between_them_show_in_order_each_handed_back_once(tc: TestCase) {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(20));
    let shared = Shared::new(None, 1.0);
    shared.queue((0..count).map(|n| frame_at(n as f64 * 0.04)));
    shared.clock().set(0.0);
    let mut on_screen = OnScreen {
        running: true,
        ..OnScreen::default()
    };
    let on = |on_screen: &OnScreen| on_screen.current().map(|frame| frame.picture.id());
    let start = Instant::now();
    let mut handed: Vec<PictureId> = Vec::new();
    let mut first_off: Option<PictureId> = None;
    let mut shown_at = f64::NEG_INFINITY;
    let mut clock = 0.0;
    let steps = tc.draw(gs::integers::<usize>().max_value(40));
    for step in 0..steps {
        clock += tc.draw(gs::floats::<f64>().min_value(0.0).max_value(0.1));
        shared.clock().set(clock);
        let at = start + Duration::from_millis(step as u64 * 20);
        let mut passed = Vec::new();
        let before = on(&on_screen);
        if tc.draw(gs::booleans()) {
            let ticked = on_screen.tick(&shared, &mut passed, at);
            let taken_off = before.filter(|_| on(&on_screen) != before);
            let retired = ticked.retired.as_ref().map(Picture::id);
            assert_eq!(retired, first_off.or(taken_off));
            handed.extend(retired);
            handed.extend(ticked.gone.iter().map(Picture::id));
            first_off = None;
        } else {
            let moved = on_screen.move_on(&shared, &mut passed, None);
            on_screen.note_between_ticks(moved, at);
            if on(&on_screen) != before {
                first_off = first_off.or(before);
            }
            handed.extend(on_screen.let_go_of_gone(at).iter().map(Picture::id));
        }
        handed.extend(passed.iter().map(|frame| frame.picture.id()));
        if let Some(pts) = on_screen.current().map(|frame| frame.pts) {
            assert!(pts >= shown_at, "{pts} after {shown_at}");
            assert!(pts <= clock + 1e-9, "{pts} shown at {clock}");
            shown_at = pts;
        }
    }
    let held = on(&on_screen)
        .into_iter()
        .chain(on_screen.retired.as_ref().map(Picture::id))
        .chain(on_screen.gone.iter().map(|(picture, _)| picture.id()));
    handed.extend(held);
    let queued = shared.frames().map_or(0, |frames| frames.len());
    let mut each = handed.clone();
    each.sort_by_key(|id| format!("{id:?}"));
    each.dedup();
    assert_eq!(each.len(), handed.len(), "one handed back twice");
    assert_eq!(handed.len() + queued, count, "one lost");
}
