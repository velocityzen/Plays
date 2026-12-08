use super::*;

#[test]
fn the_pump_waits_for_the_next_frame_and_idles_while_paused() {
    let ms = Duration::from_millis;
    assert_eq!(
        pump_wait(true, true, Some(ms(33))),
        ms(33),
        "the next frame"
    );
    assert_eq!(pump_wait(true, true, Some(ms(0))), PUMP_LEAST, "one late");
    assert_eq!(pump_wait(true, true, Some(ms(900))), PUMP_IDLE, "far off");
    assert_eq!(pump_wait(true, true, None), PUMP_WAITING, "being decoded");
    assert_eq!(pump_wait(false, true, Some(ms(33))), PUMP_IDLE, "paused");
    assert_eq!(pump_wait(true, false, None), PUMP_IDLE, "a cover");
    assert!(
        PUMP_IDLE >= ms(100),
        "a paused block looks ten times a second"
    );
}

/// Cues laid out are held, so one made after another is let go of isn't
/// taken for it where it is made in the same place.
#[test]
fn a_cue_laid_out_is_told_from_the_next_one() {
    let cue = || {
        Arc::new(CueContent {
            texts: Vec::new(),
            bitmaps: Vec::new(),
        })
    };
    let first = cue();
    let laid = vec![first.clone()];
    assert!(same_cues(&laid, std::slice::from_ref(&first)));
    drop(first);
    // Made as the first is let go of, as the next cue is.
    let next = cue();
    assert!(!same_cues(&laid, std::slice::from_ref(&next)));
    assert!(!same_cues(&laid, &[]));
    assert!(!same_cues(&laid, &[laid[0].clone(), next]));
}

#[test]
fn never_ready_with_a_frame_shown_says_the_system_cant() {
    assert_eq!(
        never_ready(true, "macOS 26.1"),
        "macOS 26.1 can't show Plays' video in Picture in Picture"
    );
    assert_eq!(
        never_ready(false, "macOS 26.1"),
        "Picture in Picture couldn't open",
        "with no frame to show yet"
    );
}

/// Its buttons run the block's commands, as the block's own do: heard by
/// those listening and kept in its history. Skipping back from its start
/// stays there, and on past its end goes to its end.
#[gpui::test]
fn picture_in_pictures_buttons_run_the_blocks_commands(cx: &mut gpui::TestAppContext) {
    use gpui::VisualTestContext;

    use crate::api::{self, Invocation};
    use crate::testing;

    let (window, mut cx) = testing::start(cx);
    let clip = vec![testing::fixture("clip.mp4")];
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(clip, cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it opens");
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    let known = testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |view, _| view.duration().is_some())
    });
    assert!(known, "its length is known");
    block.update(&mut cx, |view, cx| {
        view.pause();
        view.seek(0.0);
        cx.notify();
    });
    let view = testing::view_of(window, &block, &cx);
    let id = block.read_with(&cx, |view, _| view.id().to_string());
    let run = |command: &str, args: Value| Invocation::new(command).with_args(args).on_block(&id);
    let seek = |time: f64| run("block.playback.seek", json!({ "time": time }));
    cx.update(|_, cx| api::record(cx));
    let press = |event: PipEvent, cx: &mut VisualTestContext| {
        view.update_in(cx, |view, window, cx| view.on_pip_event(event, window, cx));
        cx.run_until_parked();
        cx.update(|_, cx| api::recorded(cx))
    };
    let comes_to = |near: fn(f64) -> bool, cx: &mut VisualTestContext| {
        testing::wait_until(cx, |cx| {
            near(block.read_with(cx, |view, _| view.position()))
        })
    };
    let position = |cx: &VisualTestContext| block.read_with(cx, |view, _| view.position());

    assert_eq!(
        press(PipEvent::SetPlaying(true), &mut cx),
        [run("block.playback.play", Value::Null)]
    );
    assert!(block.read_with(&cx, |view, _| view.is_playing()));
    assert_eq!(
        press(PipEvent::SetPlaying(false), &mut cx),
        [run("block.playback.pause", Value::Null)]
    );
    assert!(!block.read_with(&cx, |view, _| view.is_playing()));
    block.update(&mut cx, |view, cx| {
        view.seek(0.0);
        cx.notify();
    });
    assert!(comes_to(|at| at.abs() < 0.05, &mut cx), "at its start");

    assert_eq!(press(PipEvent::Skip(-15.), &mut cx), [seek(0.)]);
    assert!(
        comes_to(|at| at.abs() < 0.05, &mut cx),
        "still at its start, not {}",
        position(&cx)
    );
    assert_eq!(press(PipEvent::Skip(1.), &mut cx), [seek(1.)]);
    assert!(
        comes_to(|at| (at - 1.).abs() < 0.05, &mut cx),
        "a second on, not {}",
        position(&cx)
    );
    // A clip two seconds long.
    assert_eq!(press(PipEvent::Skip(15.), &mut cx), [seek(16.)]);
    assert!(
        comes_to(|at| at > 1.5, &mut cx),
        "at its end, not {}",
        position(&cx)
    );
}
