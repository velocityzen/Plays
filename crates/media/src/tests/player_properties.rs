use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::clock::Time;
use crate::picture::PictureId;

#[hegel::test]
fn any_time_is_waited_for(tc: TestCase) {
    let seconds = tc.draw(gs::floats::<f64>());
    let waited = wait_for(seconds);
    if seconds.is_nan() || seconds <= 0.0 {
        assert_eq!(waited, Duration::ZERO);
    } else {
        // The time to the nanosecond, or the longest wait there is for one
        // further off than a `Duration` holds.
        let exact = Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX);
        assert_eq!(waited, exact, "{seconds}");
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
        second_field: false,
        lead: false,
    }
}

/// However ticks and a video's layer take turns moving the frame on
/// screen on, as the clock runs or not: frames show in order, none before
/// it's due when it shows, and none due then is left queued; paused, the
/// first shows and no other; each one taken off the queue goes, once, to
/// the screen, passed over, back to a tick or let go of; and a tick gets
/// back the first frame taken off screen since the last, nothing else.
#[hegel::test]
fn frames_moved_on_by_ticks_and_between_them_show_in_order_each_handed_back_once(tc: TestCase) {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(20));
    let start = Instant::now();
    let time = Time::stepped(start);
    let shared = Shared::on(None, 1.0, time.clone());
    shared.queue((0..count).map(|n| frame_at(n as f64 * 0.04)));
    let running = tc.draw(gs::booleans());
    if running {
        shared.clock().start();
    }
    shared.clock().set(0.0);
    let mut on_screen = OnScreen {
        moves: if running { Moves::On } else { Moves::Still },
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
        let at = start + Duration::from_millis(step as u64 * 20);
        time.step_to(at);
        shared.clock().set(clock);
        let mut passed = Vec::new();
        let before = on(&on_screen);
        // The clock's time when the frame moved on to shows: at a tick,
        // now; between them, when what the layer draws goes on screen, if
        // it's known, up to a tenth of a second later.
        let mut due = clock;
        if tc.draw(gs::booleans()) {
            let ticked = on_screen.tick(&shared, &mut passed, at);
            let taken_off = before.filter(|_| on(&on_screen) != before);
            let retired = ticked.retired.as_ref().map(Picture::id);
            assert_eq!(retired, first_off.or(taken_off));
            handed.extend(retired);
            handed.extend(ticked.gone.iter().map(Picture::id));
            first_off = None;
        } else {
            let later = tc.draw(gs::optional(gs::integers::<u64>().max_value(100_000_000)));
            let shows_at = later.map(|later| at + Duration::from_nanos(later));
            if let Some(shows_at) = shows_at {
                due = shared.clock().at(shows_at);
            }
            let moved = on_screen.move_on(&shared, &mut passed, shows_at);
            on_screen.note_between_ticks(moved, at);
            if on(&on_screen) != before {
                first_off = first_off.or(before);
            }
            handed.extend(on_screen.let_go_of_gone(at).iter().map(Picture::id));
        }
        handed.extend(passed.iter().map(|frame| frame.picture.id()));
        if let Some(pts) = on_screen.current().map(|frame| frame.pts) {
            assert!(pts >= shown_at, "{pts} after {shown_at}");
            // Due when it went on screen, which may be later than now.
            if on(&on_screen) != before {
                assert!(pts <= due, "{pts} shown at {due}");
            }
            shown_at = pts;
        }
        let next = shared
            .frames()
            .and_then(|frames| frames.front().map(|f| f.pts));
        if running {
            assert!(next.is_none_or(|pts| pts > due), "{next:?} left at {due}");
        } else {
            assert_eq!(shown_at, 0.0, "paused, a later frame shown");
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
