use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::tests::{at, reached};
use super::*;

/// A cue in the first five seconds, or the first 150 frames, or at the
/// end or back from it as far; past the start, with `past_start`, for
/// those from the start.
fn cue(tc: &TestCase, past_start: bool) -> At {
    let least = u64::from(past_start);
    tc.draw(hegel::one_of!(
        gs::floats::<f64>()
            .min_value(if past_start { 0.001 } else { 0.0 })
            .max_value(5.0)
            .map(At::Time),
        gs::integers::<u64>()
            .min_value(least)
            .max_value(150)
            .map(At::Frame),
        gs::just(At::End),
        gs::floats::<f64>()
            .min_value_exclusive(0.0)
            .max_value(5.0)
            .map(At::TimeBeforeEnd),
        gs::integers::<u64>()
            .min_value(1)
            .max_value(150)
            .map(At::FramesBeforeEnd)
    ))
}

/// A frame rate, a usual one or any, or none for sound alone.
fn frame_rate(tc: &TestCase) -> Option<f64> {
    tc.draw(hegel::one_of!(
        gs::sampled_from(vec![
            None,
            Some(23.976),
            Some(25.0),
            Some(29.97),
            Some(59.94),
        ]),
        gs::floats::<f64>()
            .min_value(1.0)
            .max_value(240.0)
            .map(Some)
    ))
}

/// How long a file lasts: within the times the blocks play to, or as
/// long as any lasts, a billion seconds, where a frame is still many of
/// an f64's steps; or no end, none known or none that makes sense.
fn duration(tc: &TestCase) -> Option<f64> {
    tc.draw(hegel::one_of!(
        gs::floats::<f64>()
            .min_value_exclusive(0.0)
            .max_value(6.0)
            .map(Some),
        gs::floats::<f64>()
            .min_value_exclusive(0.0)
            .max_value(1e9)
            .map(Some),
        gs::sampled_from(vec![
            None,
            Some(f64::NAN),
            Some(f64::INFINITY),
            Some(f64::NEG_INFINITY)
        ]),
        gs::floats::<f64>().max_value(0.0).map(Some)
    ))
}

/// A block at `time`, `moves` moved, in a file `duration` long, of
/// `frame_rate`.
fn moment(time: f64, moves: u64, duration: Option<f64>, frame_rate: Option<f64>) -> Moment {
    Moment {
        duration,
        frame_rate,
        ..at(time, moves)
    }
}

/// A time in the first six seconds.
fn time(tc: &TestCase) -> f64 {
    tc.draw(gs::floats::<f64>().min_value(0.0).max_value(6.0))
}

/// Whether a block `now` is at `cue` or past it, as the frames its events
/// tell count: a cue from the end where it's placed, and none that has no
/// place.
fn at_or_past(cue: At, now: &Moment) -> bool {
    match cue.placed(now) {
        Some(At::Time(at)) => now.time >= at,
        Some(At::Frame(at)) => playhead(now.time, None, now.frame_rate)["frame"]
            .as_u64()
            .is_some_and(|frame| frame >= at),
        None => false,
        placed => unreachable!("{placed:?} placed at a time or a frame"),
    }
}

#[hegel::test]
fn a_cue_is_never_reached_before_it(tc: TestCase) {
    let cue = cue(&tc, false);
    let duration = duration(&tc);
    let mut watch = Watch::new(cue);
    let mut moves = 0;
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(20)) {
        moves += u64::from(tc.draw(gs::booleans()));
        let now = moment(time(&tc), moves, duration, frame_rate(&tc));
        if watch.reached(&now) {
            assert!(at_or_past(cue, &now), "{now:?}");
        }
    }
}

#[hegel::test]
fn playing_on_reaches_a_cue_once_at_the_first_tick_at_it_or_past_it(tc: TestCase) {
    let cue = cue(&tc, true);
    let (fps, duration) = (frame_rate(&tc), duration(&tc));
    let mut times = tc.draw(gs::vecs(gs::floats::<f64>().min_value(0.0).max_value(6.0)));
    times.push(0.0);
    times.sort_by(f64::total_cmp);
    let ticks: Vec<Moment> = times
        .iter()
        .map(|&time| moment(time, 0, duration, fps))
        .collect();
    // Seen first at it or past it, as a cue from the end may be, it isn't
    // reached as the block plays on.
    let first = ticks
        .iter()
        .position(|now| at_or_past(cue, now))
        .filter(|&first| first > 0);
    let expected: Vec<bool> = (0..ticks.len()).map(|tick| Some(tick) == first).collect();
    assert_eq!(reached(cue, &ticks), expected, "{cue:?}, {times:?}");
}

#[hegel::test]
fn a_seek_past_a_cue_doesnt_reach_it_as_the_block_plays_on(tc: TestCase) {
    let cue = cue(&tc, false);
    let (fps, duration) = (frame_rate(&tc), duration(&tc));
    let from = time(&tc);
    let mut times = tc.draw(gs::vecs(gs::floats::<f64>().min_value(0.0).max_value(9.0)));
    times.sort_by(f64::total_cmp);
    let frame = fps.map_or(SOUND_LANDING, |fps| 1.0 / fps);
    // Past its frame, or a frame past its time, where it's placed.
    let past = |time: f64| match cue.placed(&moment(time, 1, duration, fps)) {
        Some(At::Time(at)) => time >= at + frame,
        Some(At::Frame(at)) => fps.is_some_and(|fps| frame_at(time, fps) > at),
        None => true,
        placed => unreachable!("{placed:?} placed at a time or a frame"),
    };
    let landed: Vec<f64> = times.into_iter().filter(|&time| past(time)).collect();
    let mut ticks = vec![moment(from, 0, duration, fps)];
    ticks.extend(landed.iter().map(|&time| moment(time, 1, duration, fps)));
    assert!(
        reached(cue, &ticks).iter().all(|&reached| !reached),
        "{cue:?}, from {from} to {landed:?}"
    );
}

#[hegel::test]
fn a_seek_landing_on_a_cue_reaches_it(tc: TestCase) {
    let cue = cue(&tc, false);
    let (fps, duration) = (frame_rate(&tc), duration(&tc));
    let frame = fps.map_or(SOUND_LANDING, |fps| 1.0 / fps);
    let from = time(&tc);
    // Where it's placed, and whether it can be landed on: a frame only in
    // a file of frames.
    let placed = cue.placed(&moment(from, 0, duration, fps));
    let (start, lands) = match placed {
        Some(At::Time(at)) => (at, true),
        Some(At::Frame(at)) => (at as f64 * frame, fps.is_some()),
        None => (0.0, false),
        placed => unreachable!("{placed:?} placed at a time or a frame"),
    };
    // Within its frame, clear of either edge.
    let landing = start + tc.draw(gs::floats::<f64>().min_value(0.01).max_value(0.99)) * frame;
    tc.assume(from != landing);
    let ticks = [
        moment(from, 0, duration, fps),
        moment(landing, 1, duration, fps),
    ];
    assert_eq!(
        reached(cue, &ticks),
        [false, lands],
        "{cue:?} as {placed:?} from {from}"
    );
}

#[hegel::test]
fn so_much_more_is_reached_once_at_the_first_tick_its_played_seeks_aside(tc: TestCase) {
    let fps = frame_rate(&tc);
    // Whole milliseconds, so adding up a run's times can't stray past it.
    let ms = |ms: u64| ms as f64 / 1000.0;
    let more_time = gs::integers::<u64>()
        .min_value(1)
        .max_value(5000)
        .map(move |span| At::MoreTime(ms(span)));
    let cue = if fps.is_some() {
        tc.draw(hegel::one_of!(
            more_time,
            gs::integers::<u64>()
                .min_value(1)
                .max_value(150)
                .map(At::MoreFrames)
        ))
    } else {
        tc.draw(more_time)
    };
    // Runs of playing on, each after a seek, a step or a loop.
    let runs = tc.draw(
        gs::vecs(
            gs::vecs(gs::integers::<u64>().max_value(6000))
                .min_size(1)
                .max_size(10),
        )
        .min_size(1)
        .max_size(5),
    );
    // In milliseconds or frames.
    let played = |from: u64, to: u64| match (cue, fps) {
        (At::MoreFrames(_), Some(fps)) => frame_at(ms(to), fps) - frame_at(ms(from), fps),
        _ => to - from,
    };
    let span = match cue {
        At::MoreTime(span) => (span * 1000.0).round() as u64,
        At::MoreFrames(frames) => frames,
        _ => unreachable!("so much more"),
    };
    let (mut ticks, mut first, mut before) = (Vec::new(), None, 0);
    for (moves, mut run) in runs.into_iter().enumerate() {
        run.sort_unstable();
        let (start, end) = (run[0], run[run.len() - 1]);
        for time in run {
            if first.is_none() && before + played(start, time) >= span {
                first = Some(ticks.len());
            }
            ticks.push(Moment {
                frame_rate: fps,
                ..at(ms(time), moves as u64)
            });
        }
        before += played(start, end);
    }
    let expected: Vec<bool> = (0..ticks.len()).map(|tick| Some(tick) == first).collect();
    assert_eq!(reached(cue, &ticks), expected, "{cue:?}, {ticks:?}");
}

#[hegel::test]
fn the_end_is_the_files_last_frame_or_its_last_25th_of_a_second(tc: TestCase) {
    let (fps, duration) = (frame_rate(&tc), duration(&tc));
    let now = moment(0.0, 0, duration, fps);
    let Some(duration) = duration.filter(|&end| end.is_finite() && end > 0.0) else {
        // No end, none from it.
        for cue in [At::End, At::TimeBeforeEnd(1.0), At::FramesBeforeEnd(1)] {
            assert_eq!(cue.placed(&now), None, "{cue:?} in {:?}", now.duration);
        }
        return;
    };
    match (At::End.placed(&now), fps) {
        (Some(At::Frame(last)), Some(fps)) => {
            let starts = |frame: u64| frame as f64 / fps;
            assert!(
                starts(last) < duration,
                "frame {last} starts past {duration}"
            );
            assert!(
                starts(last + 1) >= duration - END_SLACK,
                "frame {} starts before {duration}",
                last + 1
            );
        }
        (Some(At::Time(time)), None) => {
            assert!((duration - SOUND_LANDING).max(0.0) == time && time < duration);
        }
        placed => panic!("{placed:?} for {duration} at {fps:?}"),
    }
}

/// So many seconds back from the end is that far before it, or the start;
/// so many frames, that many back from the frame after the last, or the
/// first: none in a file without an end, nor frames in one without them.
#[hegel::test]
fn a_span_back_from_the_end_is_placed_that_far_back(tc: TestCase) {
    let (fps, duration) = (frame_rate(&tc), duration(&tc));
    let now = moment(0.0, 0, duration, fps);
    let span = tc.draw(gs::floats::<f64>().min_value_exclusive(0.0).max_value(10.0));
    let count = tc.draw(gs::integers::<u64>().min_value(1).max_value(400));
    let end = duration.filter(|&end| end.is_finite() && end > 0.0);
    assert_eq!(
        At::TimeBeforeEnd(span).placed(&now),
        end.map(|end| At::Time((end - span).max(0.0))),
        "{span} s back from {duration:?}"
    );
    let last = match At::End.placed(&now) {
        Some(At::Frame(last)) => Some(last),
        _ => None,
    };
    assert_eq!(
        At::FramesBeforeEnd(count).placed(&now),
        last.map(|last| At::Frame((last + 1).saturating_sub(count))),
        "{count} frames back from {duration:?} at {fps:?}"
    );
}
