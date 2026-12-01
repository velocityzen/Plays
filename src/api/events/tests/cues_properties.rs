use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::tests::{at, reached};
use super::*;

/// A cue in the first five seconds, or the first 150 frames; past the
/// start, with `past_start`.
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
            .map(At::Frame)
    ))
}

/// A frame rate, or none for sound alone.
fn frame_rate(tc: &TestCase) -> Option<f64> {
    tc.draw(gs::sampled_from(vec![
        None,
        Some(23.976),
        Some(25.0),
        Some(29.97),
        Some(59.94),
    ]))
}

/// A time in the first six seconds.
fn time(tc: &TestCase) -> f64 {
    tc.draw(gs::floats::<f64>().min_value(0.0).max_value(6.0))
}

/// Whether a block at `time`, in a file of `frame_rate`, is at `cue` or
/// past it, as the frames its events tell count.
fn at_or_past(cue: At, time: f64, frame_rate: Option<f64>) -> bool {
    match cue {
        At::Time(at) => time >= at,
        At::Frame(at) => playhead(time, None, frame_rate)["frame"]
            .as_u64()
            .is_some_and(|frame| frame >= at),
        _ => unreachable!("a cue at a time or a frame"),
    }
}

#[hegel::test]
fn a_cue_is_never_reached_before_it(tc: TestCase) {
    let cue = cue(&tc, false);
    let mut watch = Watch::new(cue);
    let mut moves = 0;
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(20)) {
        moves += u64::from(tc.draw(gs::booleans()));
        let now = Moment {
            frame_rate: frame_rate(&tc),
            ..at(time(&tc), moves)
        };
        if watch.reached(&now) {
            assert!(at_or_past(cue, now.time, now.frame_rate), "{now:?}");
        }
    }
}

#[hegel::test]
fn playing_on_reaches_a_cue_once_at_the_first_tick_at_it_or_past_it(tc: TestCase) {
    let cue = cue(&tc, true);
    let fps = frame_rate(&tc);
    tc.assume(fps.is_some() || matches!(cue, At::Time(_)));
    let mut times = tc.draw(gs::vecs(gs::floats::<f64>().min_value(0.0).max_value(6.0)));
    times.push(0.0);
    times.sort_by(f64::total_cmp);
    let ticks: Vec<Moment> = times
        .iter()
        .map(|&time| Moment {
            frame_rate: fps,
            ..at(time, 0)
        })
        .collect();
    let first = ticks.iter().position(|now| at_or_past(cue, now.time, fps));
    let expected: Vec<bool> = (0..ticks.len()).map(|tick| Some(tick) == first).collect();
    assert_eq!(reached(cue, &ticks), expected, "{cue:?}, {times:?}");
}

#[hegel::test]
fn a_seek_past_a_cue_doesnt_reach_it_as_the_block_plays_on(tc: TestCase) {
    let cue = cue(&tc, false);
    let fps = frame_rate(&tc);
    let from = time(&tc);
    let mut times = tc.draw(gs::vecs(gs::floats::<f64>().min_value(0.0).max_value(9.0)));
    times.sort_by(f64::total_cmp);
    let frame = fps.map_or(SOUND_LANDING, |fps| 1.0 / fps);
    // Past its frame, or a frame past its time.
    let past = |time: f64| match cue {
        At::Time(at) => time >= at + frame,
        At::Frame(at) => fps.is_some_and(|fps| frame_at(time, fps) > at),
        _ => unreachable!("a cue at a time or a frame"),
    };
    let landed: Vec<f64> = times.into_iter().filter(|&time| past(time)).collect();
    let mut ticks = vec![Moment {
        frame_rate: fps,
        ..at(from, 0)
    }];
    ticks.extend(landed.iter().map(|&time| Moment {
        frame_rate: fps,
        ..at(time, 1)
    }));
    assert!(
        reached(cue, &ticks).iter().all(|&reached| !reached),
        "{cue:?}, from {from} to {landed:?}"
    );
}

#[hegel::test]
fn a_seek_landing_on_a_cue_reaches_it(tc: TestCase) {
    let cue = cue(&tc, false);
    let fps = frame_rate(&tc).or(Some(25.0));
    let frame = 1.0 / fps.unwrap_or(25.0);
    let start = match cue {
        At::Time(at) => at,
        At::Frame(at) => at as f64 * frame,
        _ => unreachable!("a cue at a time or a frame"),
    };
    let landing = start + tc.draw(gs::floats::<f64>().min_value(0.0).max_value(0.9)) * frame;
    tc.assume(cue.against(landing, fps) == Some(Against::On));
    let from = time(&tc);
    tc.assume(from != landing);
    let ticks = [
        Moment {
            frame_rate: fps,
            ..at(from, 0)
        },
        Moment {
            frame_rate: fps,
            ..at(landing, 1)
        },
    ];
    assert_eq!(reached(cue, &ticks), [false, true], "{cue:?} from {from}");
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
    let fps = frame_rate(&tc);
    let duration = tc.draw(gs::floats::<f64>().min_value(0.001).max_value(36_000.0));
    let now = Moment {
        duration: Some(duration),
        frame_rate: fps,
        ..at(0.0, 0)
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
