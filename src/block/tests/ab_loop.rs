//! The part of a file between two points that repeats: how its points are
//! set, and how a block plays it, here and on a device.

use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::{AbLoop, LoopPoint, MIN_PART, Refused};
use crate::api::{self, Error, Invocation, Target};
use crate::block::Block;
use crate::cast::fake::{Call, FakeTarget};
use crate::cast::target::State;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings, SeveralFiles};
use crate::testing::{self, fixture};
use crate::time::Seconds;
use media::Source;

const PART: AbLoop = AbLoop::Repeats { a: 1.0, b: 2.0 };
const PASSED: AbLoop = AbLoop::Passed { a: 1.0, b: 2.0 };

/// A block playing `files`, a playlist where there are more than one, in a
/// window of the test's own.
fn playing(
    files: &[&str],
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    cx.update(|_, cx| {
        Settings::update(cx, Save::Later, |s| {
            s.several_files = SeveralFiles::Playlist
        });
    });
    let paths = files.iter().map(|file| fixture(file)).collect();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(paths, cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    (window, block, cx)
}

fn run(command: &str, args: Value, cx: &mut VisualTestContext) -> Result<Value, Error> {
    let command = Invocation::new(command).with_args(args);
    TestAppContext::update(cx, |cx| api::run(command, cx))
}

/// Set the part from `a` to `b` to repeat.
fn repeat(a: f64, b: f64, cx: &mut VisualTestContext) {
    run("block.playback.ab_loop.set_a", json!({"time": a}), cx).unwrap();
    run("block.playback.ab_loop.set_b", json!({"time": b}), cx).unwrap();
}

fn position(block: &Entity<Block>, cx: &VisualTestContext) -> f64 {
    block.read_with(cx, |block, _| block.position())
}

fn ab_loop(block: &Entity<Block>, cx: &VisualTestContext) -> AbLoop {
    block.read_with(cx, |block, _| block.ab_loop())
}

fn noted(block: &Entity<Block>, cx: &VisualTestContext) -> Option<String> {
    block.read_with(cx, |block, _| block.noted())
}

/// How often `block` goes back over `steps` steps of play, and the least and
/// the most of where it is in them.
fn played(block: &Entity<Block>, steps: usize, cx: &mut VisualTestContext) -> (usize, f64, f64) {
    let mut at = position(block, cx);
    let (mut back, mut least, mut most) = (0, f64::INFINITY, 0.0_f64);
    for _ in 0..steps {
        testing::step_clock(cx, testing::STEP);
        let now = position(block, cx);
        back += usize::from(now < at);
        (least, most) = (least.min(now), most.max(now));
        at = now;
    }
    (back, least, most)
}

/// Two steps past B, at the most, is where a block can be as a test looks.
const LATE: f64 = 0.2 + 1e-6;

#[test]
fn marks_set_a_then_b_then_clear_both() {
    let a = AbLoop::Off.marked(1.0);
    assert_eq!(a, AbLoop::Starts(1.0));
    assert_eq!(a.marked(2.0), PART);
    assert_eq!(PART.marked(5.0), AbLoop::Off);
    assert_eq!(PASSED.marked(5.0), AbLoop::Off);
    // Nothing to repeat up to there: A goes there instead.
    assert_eq!(a.marked(0.5), AbLoop::Starts(0.5));
    assert_eq!(a.marked(1.0), AbLoop::Starts(1.0));
}

#[test]
fn a_point_set_keeps_the_other_only_if_b_stays_after_a() {
    assert_eq!(PART.with_a(1.5), AbLoop::Repeats { a: 1.5, b: 2.0 });
    assert_eq!(PART.with_a(2.0), AbLoop::Starts(2.0), "B is let go of");
    assert_eq!(PART.with_a(1.95), AbLoop::Starts(1.95), "too short");
    assert_eq!(PART.with_b(1.5), Some(AbLoop::Repeats { a: 1.0, b: 1.5 }));
    assert_eq!(PART.with_b(1.0), None);
    assert_eq!(PART.with_b(1.0 + MIN_PART / 2.0), None, "too short");
    let from_the_start = AbLoop::Repeats { a: 0.0, b: 2.0 };
    assert_eq!(AbLoop::Off.with_b(2.0), Some(from_the_start));
    assert_eq!(AbLoop::Off.with_b(0.0), None);
}

#[test]
fn a_part_repeats_at_b_till_its_sought_past() {
    assert_eq!(PART.played(1.9, false), (PART, None));
    assert_eq!(PART.played(2.0, false), (PART, Some(1.0)));
    assert_eq!(PART.played(1.9, true), (PART, Some(1.0)), "the end is B");
    assert_eq!(PART.sought(1.9), PART);
    assert_eq!(PART.sought(0.0), PART, "before A, it plays up to B");
    assert_eq!(PART.sought(2.0), PART, "B is a part of it");
    assert_eq!(PART.sought(2.1), PASSED);
    assert_eq!(PASSED.played(5.0, false), (PASSED, None));
    assert_eq!(PASSED.played(5.0, true), (PASSED, None));
    assert_eq!(PASSED.sought(3.0), PASSED);
    assert_eq!(PASSED.sought(1.5), PART);
    assert_eq!(PASSED.sought(2.0), PART);
    assert_eq!(PASSED.played(0.0, false), (PART, None), "round again");
    for never in [AbLoop::Off, AbLoop::Starts(1.0)] {
        assert_eq!(never.played(5.0, true), (never, None));
        assert_eq!(never.sought(5.0), never);
    }
}

#[test]
fn a_point_moves_up_to_the_other_and_no_further() {
    let (a, b) = (LoopPoint::A, LoopPoint::B);
    assert_eq!(PART.moved(a, 0.5), AbLoop::Repeats { a: 0.5, b: 2.0 });
    assert_eq!(PART.moved(b, 3.0), AbLoop::Repeats { a: 1.0, b: 3.0 });
    assert_eq!(
        PASSED.moved(b, 3.0),
        AbLoop::Passed { a: 1.0, b: 3.0 },
        "past B till it's played"
    );
    for (point, to) in [(a, 1.95), (a, 5.0), (b, 1.05), (b, 0.0)] {
        for before in [PART, PASSED] {
            let (Some(a), Some(b)) = before.moved(point, to).points() else {
                panic!("both stay")
            };
            assert!((MIN_PART..MIN_PART + 1e-9).contains(&(b - a)), "{a} to {b}");
        }
    }
    // What isn't set isn't there to move.
    assert_eq!(AbLoop::Starts(1.0).moved(a, 3.0), AbLoop::Starts(3.0));
    assert_eq!(AbLoop::Starts(1.0).moved(b, 3.0), AbLoop::Starts(1.0));
    assert_eq!(AbLoop::Off.moved(a, 3.0), AbLoop::Off);
    assert_eq!(AbLoop::Off.moved(b, 3.0), AbLoop::Off);
}

#[gpui::test]
fn a_seek_to_b_itself_goes_back_to_a(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    repeat(1.0, 2.0, &mut cx);
    run("block.playback.seek", json!({ "time": 2.0 }), &mut cx).unwrap();
    let (_, least, most) = played(&block, 10, &mut cx);
    assert_eq!(ab_loop(&block, &cx), PART);
    assert!(least >= 1.0 && most <= 2.0 + LATE, "{least} to {most}");
}

#[gpui::test]
fn a_point_dragged_is_noted_once_let_go(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    repeat(1.0, 2.0, &mut cx);
    let before = noted(&block, &cx);
    block.update(&mut cx, |block, cx| {
        block.drag_point(LoopPoint::B, Seconds(3.0), cx);
        block.drag_point(LoopPoint::B, Seconds(4.0), cx);
    });
    assert_eq!(noted(&block, &cx), before);
    assert_eq!(ab_loop(&block, &cx).points(), (Some(1.0), Some(4.0)));
    block.update(&mut cx, |block, cx| {
        // Past the end is the end, before the start the start.
        block.drag_point(LoopPoint::B, Seconds(1e6), cx);
        block.drag_point(LoopPoint::A, Seconds(-1.0), cx);
        block.let_go_of_point(cx);
        let end = block.duration();
        assert_eq!(block.ab_loop().points(), (Some(0.0), end));
    });
    let note = noted(&block, &cx).expect("a note");
    assert!(note.starts_with("A-B loop: 0:00 to "), "{note}");
}

#[gpui::test]
fn a_block_repeats_the_part_between_its_points(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    let seeks = block.read_with(&cx, |block, _| block.seen().seeks);
    repeat(1.0, 2.0, &mut cx);
    assert_eq!(
        noted(&block, &cx).as_deref(),
        Some("A-B loop: 0:01 to 0:02")
    );

    // Up to B, then from A to B over and over.
    let reached = testing::play_until(&mut cx, |cx| position(&block, cx) >= 1.5);
    assert!(reached);
    let (back, least, most) = played(&block, 40, &mut cx);
    assert!((3..=4).contains(&back), "{back} times in 4 s");
    assert!(least >= 1.0 && most <= 2.0 + LATE, "{least} to {most}");
    let told = block.read_with(&cx, |block, _| block.seen().seeks);
    assert_eq!(told, seeks, "going back is no seek of the user's");

    // Cleared, it plays on past B.
    run("block.playback.ab_loop.clear", Value::Null, &mut cx).unwrap();
    assert_eq!(noted(&block, &cx).as_deref(), Some("A-B loop off"));
    assert!(testing::play_until(&mut cx, |cx| position(&block, cx) > 3.0));
}

#[gpui::test]
fn a_seek_past_b_plays_on_and_one_before_it_repeats_again(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    repeat(1.0, 2.0, &mut cx);
    let seek = |time: f64, cx: &mut VisualTestContext| {
        run("block.playback.seek", json!({ "time": time }), cx).unwrap();
    };
    seek(3.0, &mut cx);
    let (back, ..) = played(&block, 10, &mut cx);
    assert_eq!(back, 0, "it plays on");
    assert_eq!(ab_loop(&block, &cx), PASSED, "its points stay");
    seek(1.5, &mut cx);
    let (back, least, most) = played(&block, 15, &mut cx);
    assert!(back >= 1);
    assert!(least >= 1.0 && most <= 2.0 + LATE, "{least} to {most}");
}

#[gpui::test]
fn a_part_up_to_the_end_repeats_whether_the_file_loops_or_not(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip.mp4"], cx);
    for loops in [false, true] {
        block.update(&mut cx, |block, cx| {
            block.set_looping(loops);
            block.seek(Seconds(1.2));
            cx.notify();
        });
        // A time past the end is the end.
        repeat(1.0, 60.0, &mut cx);
        assert_eq!(ab_loop(&block, &cx).points(), (Some(1.0), Some(2.0)));
        let (back, least, _) = played(&block, 30, &mut cx);
        assert!(back >= 2, "{back} times, loops: {loops}");
        assert!(
            least >= 1.0,
            "from A, not the start: {least}, loops: {loops}"
        );
        let as_set = block.read_with(&cx, |block, _| (block.is_looping(), block.is_playing()));
        assert_eq!(as_set, (loops, true));
    }
    // With no part to repeat, the whole file does.
    run("block.playback.ab_loop.clear", Value::Null, &mut cx).unwrap();
    let (back, least, _) = played(&block, 30, &mut cx);
    assert!(back >= 1 && least < 1.0, "{back} times, from {least}");
}

#[gpui::test]
fn points_set_once_a_file_ended_wait_till_its_played(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip.mp4"], cx);
    let ended = |block: &Entity<Block>, cx: &VisualTestContext| {
        block.read_with(cx, |block, _| block.player().has_played_out())
    };
    assert!(testing::play_until(&mut cx, |cx| ended(&block, cx)));
    repeat(1.0, 1.5, &mut cx);
    testing::play_on(&mut cx, 5);
    assert!(ended(&block, &cx), "it stays at its end");

    run("block.playback.play", Value::Null, &mut cx).unwrap();
    let (back, least, most) = played(&block, 15, &mut cx);
    assert!(back >= 2, "{back} times");
    assert!(least >= 1.0 && most <= 1.5 + LATE, "{least} to {most}");
}

#[gpui::test]
fn the_shortcut_marks_the_points_where_the_file_is(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    let is_set = |cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| {
            api::state("block.playback.ab_loop.mark", &Target::default(), cx)
        })
    };
    let mark_at = |time: f64, cx: &mut VisualTestContext| {
        block.update(cx, |block, _| {
            block.pause();
            block.seek(Seconds(time));
        });
        testing::press(cx, "shift-l");
        noted(&block, cx)
    };
    assert_eq!(mark_at(2.0, &mut cx).as_deref(), Some("A at 0:02"));
    assert_eq!(is_set(&mut cx), Ok(json!(false)));
    assert_eq!(
        mark_at(4.0, &mut cx).as_deref(),
        Some("A-B loop: 0:02 to 0:04")
    );
    assert_eq!(is_set(&mut cx), Ok(json!(true)));
    // Paused at B, it stays there till it's played.
    testing::play_on(&mut cx, 3);
    assert_eq!(position(&block, &cx), 4.0);
    let inspected = run("block.inspect", Value::Null, &mut cx).unwrap();
    assert_eq!(inspected["ab_loop"], json!({"a": 2.0, "b": 4.0}));

    assert_eq!(mark_at(5.0, &mut cx).as_deref(), Some("A-B loop off"));
    assert_eq!(is_set(&mut cx), Ok(json!(false)));
    let inspected = run("block.inspect", Value::Null, &mut cx).unwrap();
    assert_eq!(inspected["ab_loop"], Value::Null);
}

#[gpui::test]
fn a_b_not_after_a_is_refused_and_the_points_stay(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip-one-key.mp4"], cx);
    repeat(2.0, 3.0, &mut cx);
    let refused = Err(Error::failed("B must come after A"));
    for time in [0.0, 2.0, 2.05] {
        let set = run(
            "block.playback.ab_loop.set_b",
            json!({ "time": time }),
            &mut cx,
        );
        assert_eq!(set, refused, "{time}");
        assert_eq!(noted(&block, &cx).as_deref(), Some("B must come after A"));
    }
    assert_eq!(ab_loop(&block, &cx), AbLoop::Repeats { a: 2.0, b: 3.0 });
    let before_the_start = run("block.playback.ab_loop.set_a", json!({"time": -1}), &mut cx);
    assert!(matches!(before_the_start, Err(Error::BadArgs { .. })));
    // In every block at once, one that refuses says so, and holds up none.
    let everywhere = run("app.playback.ab_loop.set_b", json!({"time": 1}), &mut cx);
    assert!(everywhere.is_ok(), "{everywhere:?}");
    assert_eq!(ab_loop(&block, &cx), AbLoop::Repeats { a: 2.0, b: 3.0 });
}

#[gpui::test]
fn a_live_stream_repeats_no_part(cx: &mut TestAppContext) {
    use media::testing::{http, stream_media};

    let (window, mut cx) = testing::start(cx);
    let addr = http::serve_live(stream_media().join("stream.ts"), 4.0);
    let live = Source::parse_url(&format!("http://{addr}/live.ts")).unwrap();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![live], cx)
        })
        .unwrap();
    let block = crate::block::block::tests::opened(window, &mut cx);
    block.update(&mut cx, |block, cx| {
        assert!(block.player().is_live());
        assert_eq!(block.set_point_a(None, cx), Err(Refused::Live));
        assert_eq!(block.set_point_b(None, cx), Err(Refused::Live));
        block.mark_ab_loop(cx);
        assert_eq!(block.ab_loop(), AbLoop::Off);
        assert_eq!(block.noted().as_deref(), Some("A live stream can't loop"));
    });
}

/// While a part repeats, its file doesn't end, so nothing plays after it.
/// Another file in its place starts with no points.
#[gpui::test]
fn nothing_plays_next_while_a_part_repeats(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(&["clip.mp4", "clip-one-key.mp4"], cx);
    let goes_on =
        |cx: &VisualTestContext| block.read_with(cx, |block, cx| block.skip_state(cx).goes_on());
    let file = |cx: &VisualTestContext| {
        block.read_with(cx, |block, _| block.file().map(ToOwned::to_owned))
    };
    assert!(goes_on(&cx));
    repeat(1.0, 2.0, &mut cx);
    assert!(!goes_on(&cx));
    testing::play_on(&mut cx, 40);
    assert_eq!(file(&cx), Some(fixture("clip.mp4")));

    run("block.playback.next_file", Value::Null, &mut cx).unwrap();
    assert_eq!(file(&cx), Some(fixture("clip-one-key.mp4")));
    assert_eq!(ab_loop(&block, &cx), AbLoop::Off);
}

/// The TV's calls to seek and to play, in turn.
fn told(fake: &FakeTarget, tv: &crate::cast::Device) -> Vec<Call> {
    let screen = fake.screen(tv);
    let calls = &screen.lock().calls;
    (calls.iter())
        .filter(|call| matches!(call, Call::Seek(_) | Call::Play))
        .cloned()
        .collect()
}

#[gpui::test]
fn a_part_repeats_on_a_tv_too(cx: &mut TestAppContext) {
    let (window, mut cx, block, fake, tv) = testing::casting_a_clip(cx);
    // The TV says where it is, and the block hears so, and does what comes
    // of it.
    let at = |state: State, position: f64, cx: &mut VisualTestContext| {
        {
            let screen = fake.screen(&tv);
            let mut screen = screen.lock();
            screen.status.state = state;
            screen.status.position = Seconds(position);
            screen.status.duration = Some(Seconds(100.0));
        }
        for _ in 0..2 {
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
            testing::tick(window, cx);
            cx.run_until_parked();
        }
    };
    at(State::Playing, 1.0, &mut cx);
    let before = told(&fake, &tv).len();
    let since = |fake: &FakeTarget| told(fake, &tv).split_off(before);
    repeat(20.0, 50.0, &mut cx);
    at(State::Playing, 40.0, &mut cx);
    assert_eq!(since(&fake), [], "not at B yet");
    at(State::Playing, 50.5, &mut cx);
    assert_eq!(since(&fake), [Call::Seek(20.0)]);

    // It ends, asked where it is too seldom to be seen past B before.
    at(State::Playing, 30.0, &mut cx);
    at(State::Ended, 100.0, &mut cx);
    assert_eq!(
        since(&fake),
        [Call::Seek(20.0), Call::Seek(20.0), Call::Play],
        "it plays again from A"
    );
    // Sought past B, it's left to play on.
    block.update(&mut cx, |block, cx| block.seek_to(Seconds(60.0), cx));
    at(State::Playing, 70.0, &mut cx);
    assert_eq!(since(&fake).last(), Some(&Call::Seek(60.0)));
}
