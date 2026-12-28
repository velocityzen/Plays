use hegel::TestCase;
use hegel::generators as gs;

use super::*;

const RATE: u32 = 48_000;

/// A part of a sound: for how many seconds, and how loud, in decibels.
type Part = (f64, f32);

/// Not a sound.
const NONE: f32 = f32::NEG_INFINITY;

/// A tone that is as loud as each of `parts` says, one after another.
fn sound(parts: &[Part], rate: u32) -> Vec<f32> {
    let frames = parts.iter().flat_map(|&(seconds, decibels)| {
        let level = 10.0f32.powf(decibels / 20.0) * std::f32::consts::SQRT_2;
        std::iter::repeat_n(level, (seconds * f64::from(rate)).round() as usize)
    });
    (frames.enumerate())
        .flat_map(|(at, level)| {
            let turns = at as f64 * 200.0 / f64::from(rate);
            [level * (turns * std::f64::consts::TAU).sin() as f32; CHANNELS]
        })
        .collect()
}

/// The pauses in `parts`, heard in chunks of so many frames, as one range
/// where one goes on from another.
fn pauses_in(parts: &[Part], frames: usize) -> Vec<Range<f64>> {
    let mut pauses = Pauses::new();
    let mut found: Vec<Range<f64>> = Vec::new();
    let mut from = 0;
    for chunk in sound(parts, RATE).chunks(frames * CHANNELS) {
        for pause in pauses.hear(from as f64 / f64::from(RATE), chunk, RATE) {
            match found.last_mut() {
                Some(last) if last.end == pause.start => last.end = pause.end,
                _ => found.push(pause),
            }
        }
        from += chunk.len() / CHANNELS;
    }
    found
}

/// `found` are these, to a step.
fn assert_near(found: &[Range<f64>], want: &[Range<f64>]) {
    assert_eq!(found.len(), want.len(), "{found:?}");
    for (found, want) in found.iter().zip(want) {
        let off = (found.start - want.start)
            .abs()
            .max((found.end - want.end).abs());
        assert!(off < 0.011, "{found:?}, not {want:?}");
    }
}

#[test]
fn a_pause_is_found_but_for_a_part_at_either_end() {
    let parts = [(1.0, -20.0), (2.0, NONE), (1.0, -20.0)];
    for frames in [1, 100, 1024, 48_000, 200_000] {
        assert_near(&pauses_in(&parts, frames), &[1.15..2.85]);
    }
}

#[test]
fn a_short_pause_is_none() {
    let of = |seconds| pauses_in(&[(1.0, -20.0), (seconds, NONE), (1.0, -20.0)], 1024);
    assert_eq!(of(0.45), []);
    assert_near(&of(0.55), &[1.15..1.4]);
}

/// The noise of a room is quieter than speech by far. Quiet speech isn't.
#[test]
fn what_counts_as_quiet_depends_on_how_loud_the_sound_is() {
    for (loud, quiet, pause) in [
        (-20.0, -58.0, true),
        (-20.0, -52.0, false),
        (-8.0, -45.0, true),
        (-8.0, -38.0, false),
        // However loud the rest, this is well heard.
        (-3.0, -39.0, false),
        (-3.0, -41.0, true),
        // Hardly anything is heard of it, however quiet the rest.
        (-45.0, -62.0, true),
        (-45.0, -58.0, false),
    ] {
        // Long enough for it to forget what it expects at first.
        let parts = [(30.0, loud), (2.0, quiet), (1.0, loud)];
        let found = pauses_in(&parts, 1024);
        assert_eq!(
            !found.is_empty(),
            pause,
            "{quiet} dB after {loud}: {found:?}"
        );
    }
}

/// A sound in one channel alone is a sound.
#[test]
fn both_channels_count() {
    let mut sound = sound(&[(2.0, -20.0)], RATE);
    for frame in sound.as_chunks_mut::<CHANNELS>().0 {
        frame[0] = 0.0;
    }
    assert_eq!(Pauses::new().hear(0.0, &sound, RATE), []);
}

#[test]
fn a_pause_does_not_go_on_across_a_seek() {
    let mut pauses = Pauses::new();
    let third = vec![0.0; RATE as usize / 3 * CHANNELS];
    assert_eq!(pauses.hear(0.0, &third, RATE), []);
    assert_eq!(pauses.hear(60.0, &third, RATE), [], "from the seek on");
    let found = pauses.hear(60.0 + 1.0 / 3.0, &third, RATE);
    assert_near(&found, &[60.15..60.51]);
    // Nor back to before it.
    assert_eq!(pauses.hear(10.0, &third, RATE), []);
}

/// The sound of another file, run into, can have another rate.
#[test]
fn a_pause_does_not_go_on_at_another_rate() {
    let mut pauses = Pauses::new();
    let silence = |seconds: f64, rate: u32| vec![0.0; (seconds * f64::from(rate)) as usize * 2];
    assert_eq!(pauses.hear(0.0, &silence(0.4, RATE), RATE), []);
    assert_eq!(pauses.hear(0.4, &silence(0.4, 8_000), 8_000), []);
    assert_near(
        &pauses.hear(0.8, &silence(0.4, 8_000), 8_000),
        &[0.55..1.05],
    );
}

#[test]
fn samples_that_are_not_numbers_are_silence() {
    let mut pauses = Pauses::new();
    let broken = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0];
    let sound: Vec<f32> = broken.into_iter().cycle().take(2 * 96_000).collect();
    assert_near(&pauses.hear(0.0, &sound, RATE), &[0.15..1.85]);
    let endless = [f32::INFINITY; 2 * 96_000];
    assert_near(&Pauses::new().hear(0.0, &endless, RATE), &[0.15..1.85]);
    // They leave nothing behind.
    let mut loud = vec![f32::MAX; 9_600];
    loud.extend(sound);
    assert_near(&pauses.hear(2.0, &loud, RATE), &[2.25..3.95]);
}

/// At any rate, in chunks of any size, whatever is found is quiet, and ends
/// before what was heard does. What is long and quiet is found.
#[hegel::test]
fn only_what_is_quiet_is_found_and_all_of_it(tc: TestCase) {
    let rate = tc.draw(gs::sampled_from(vec![1_000, 8_000, 22_050]));
    let long = || gs::floats::<f64>().min_value(0.02).max_value(1.5);
    let lengths = tc.draw(gs::vecs(long()).min_size(1).max_size(8));
    let sounds_first = tc.draw(gs::booleans());
    let parts: Vec<Part> = lengths
        .iter()
        .enumerate()
        .map(|(index, &seconds)| {
            let sounds = (index % 2 == 0) == sounds_first;
            (seconds, if sounds { -20.0 } else { NONE })
        })
        .collect();
    let size = tc.draw(gs::integers::<usize>().min_value(1).max_value(5_000));

    let mut pauses = Pauses::new();
    let mut found = Vec::new();
    let mut heard = 0;
    let mut told = 0.0;
    for chunk in sound(&parts, rate).chunks(size * CHANNELS) {
        let from = heard as f64 / f64::from(rate);
        heard += chunk.len() / CHANNELS;
        for pause in pauses.hear(from, chunk, rate) {
            assert!(told <= pause.start && pause.start < pause.end);
            assert!(pause.end <= heard as f64 / f64::from(rate) - KEPT + 1e-9);
            told = pause.end;
            found.push(pause);
        }
    }

    let mut from = 0.0;
    for (seconds, level) in parts {
        // The sound has whole frames: 0.4995 s can be half a second in it.
        let seconds = (seconds * f64::from(rate)).round() / f64::from(rate);
        let to = from + seconds;
        let in_it: f64 = (found.iter())
            .map(|pause| (pause.end.min(to) - pause.start.max(from)).max(0.0))
            .sum();
        if level > NONE {
            assert_eq!(in_it, 0.0, "{found:?} in sound from {from} to {to}");
        } else if seconds > SHORTEST + 0.03 {
            let want = seconds - 2.0 * KEPT;
            assert!((in_it - want).abs() < 0.03, "{in_it} s, not {want}");
        } else if seconds < SHORTEST {
            assert_eq!(in_it, 0.0, "{found:?} from {from} to {to}");
        }
        from = to;
    }
}
