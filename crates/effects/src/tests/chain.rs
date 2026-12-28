use super::*;

const RATE: u32 = 48_000;

/// Plays `sound` through `chain`, in mixes of `mix` frames, at the volume
/// that `volume` says each starts at.
fn heard_in(
    chain: &mut Chain,
    sound: &[f32],
    mix: usize,
    volume: impl Fn(usize) -> f32,
) -> Vec<f32> {
    shaped_in(chain, sound, mix, |index| at(volume(index)))
}

/// Nothing but a volume.
fn at(volume: f32) -> Shape {
    Shape {
        volume,
        ..Shape::default()
    }
}

/// As `heard_in`, shaped as `shape` says for each mix.
fn shaped_in(
    chain: &mut Chain,
    sound: &[f32],
    mix: usize,
    shape: impl Fn(usize) -> Shape,
) -> Vec<f32> {
    let mut heard = vec![0.0; sound.len()];
    let mut fed = 0;
    for (index, mix) in heard.chunks_mut(mix * CHANNELS).enumerate() {
        let mut taken = 0;
        while taken < mix.len() {
            let wants = chain.wants((mix.len() - taken) / CHANNELS) * CHANNELS;
            let end = (fed + wants).min(sound.len());
            if fed == end {
                chain.finish();
            } else {
                chain.feed(&sound[fed..end], &shape(index));
                fed = end;
            }
            taken += chain.add_into(&mut mix[taken..]) * CHANNELS;
        }
    }
    heard
}

/// A tone of `hertz`, as loud as `peak`, the right channel half of it.
fn tone(hertz: f32, peak: f32, frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| {
            let x = (std::f32::consts::TAU * hertz * i as f32 / RATE as f32).sin() * peak;
            [x, x / 2.0]
        })
        .collect()
}

fn loudest(sound: &[f32]) -> f32 {
    sound
        .iter()
        .fold(0.0, |most, sample| most.max(sample.abs()))
}

/// The largest step from one frame to the next.
fn steepest(sound: &[f32]) -> f32 {
    let steps = sound.iter().zip(&sound[CHANNELS..]);
    steps.fold(0.0, |most, (a, b)| most.max((b - a).abs()))
}

#[test]
fn at_full_volume_and_below_the_sound_is_as_it_was() {
    let sound = tone(440.0, 1.0, 5000);
    let heard = heard_in(&mut Chain::new(RATE), &sound, 512, |_| 1.0);
    assert_eq!(heard, sound);
    let quiet: Vec<f32> = sound.iter().map(|sample| sample * 0.3).collect();
    let heard = heard_in(&mut Chain::new(RATE), &sound, 512, |_| 0.3);
    assert_eq!(heard, quiet);
}

#[test]
fn quiet_sound_gets_twice_as_loud_and_no_more() {
    let sound = tone(440.0, 0.25, 5000);
    let twice: Vec<f32> = sound.iter().map(|sample| sample * 2.0).collect();
    let heard = heard_in(&mut Chain::new(RATE), &sound, 480, |_| 2.0);
    assert_eq!(heard, twice);
}

#[test]
fn loud_sound_stays_within_full_scale_and_keeps_its_shape() {
    let sound = tone(440.0, 1.0, RATE as usize / 2);
    let heard = heard_in(&mut Chain::new(RATE), &sound, 512, |_| 2.0);
    let peak = loudest(&heard);
    assert!((0.95..=1.0).contains(&peak), "{peak}");
    // Turned down whole, not cut off: as steep as a tone that loud is.
    let after = &heard[RATE as usize / 10..];
    let of_a_tone = steepest(&sound);
    assert!(steepest(after) <= of_a_tone * 1.01, "{}", steepest(after));
    // Both channels alike.
    for frame in after.as_chunks::<2>().0 {
        assert!((frame[0] - frame[1] * 2.0).abs() < 1e-5, "{frame:?}");
    }
}

#[test]
fn it_holds_what_it_looks_ahead_at_and_says_so() {
    let mut chain = Chain::new(RATE);
    assert_eq!(chain.held(), 0);
    assert_eq!(chain.wants(10), 250);
    let sound = tone(440.0, 0.5, 250);
    chain.feed(&sound, &at(2.0));
    let mut mix = [0.0; 64 * CHANNELS];
    assert_eq!(chain.add_into(&mut mix), 10);
    assert_eq!(chain.held(), 240);
    assert_eq!(chain.wants(0), 0);
    assert_eq!(chain.wants(1), 1);
    chain.finish();
    assert_eq!(chain.add_into(&mut mix), 64);
    assert_eq!(chain.held(), 176);
}

#[test]
fn it_adds_to_what_the_mix_has() {
    let mut chain = Chain::new(RATE);
    chain.feed(&[0.25; 64], &at(1.0));
    chain.finish();
    let mut mix = [0.5; 64];
    assert_eq!(chain.add_into(&mut mix), 32);
    assert_eq!(mix, [0.75; 64]);
}

#[test]
fn a_change_of_volume_is_heard_with_no_step() {
    let sound = vec![0.4; RATE as usize * CHANNELS];
    let heard = heard_in(&mut Chain::new(RATE), &sound, 512, |mix| {
        if mix < 20 { 1.0 } else { 2.0 }
    });
    assert_eq!(heard[0], 0.4);
    assert_eq!(heard.last(), Some(&0.8));
    assert!(steepest(&heard) < 0.001, "{}", steepest(&heard));
}

#[test]
fn a_volume_it_starts_at_is_so_from_the_first_frame() {
    let mut chain = Chain::new(RATE);
    let heard = heard_in(&mut chain, &[0.4; 2000], 512, |_| 2.0);
    assert_eq!(heard, [0.8; 2000]);
    // After a seek too.
    chain.reset();
    let heard = heard_in(&mut chain, &[0.4; 2000], 512, |_| 1.5);
    assert_eq!(heard[0], 0.4 * 1.5);
    // Also if the sound before was turned down.
    heard_in(&mut chain, &[1.0; 2000], 512, |_| 2.0);
    chain.reset();
    let heard = heard_in(&mut chain, &[0.4; 2000], 512, |_| 2.0);
    assert_eq!(heard, [0.8; 2000]);
}

#[test]
fn it_goes_on_from_the_volume_the_sound_had_without_it() {
    let mut chain = Chain::new(RATE);
    chain.rest(&at(0.5));
    let heard = heard_in(&mut chain, &[0.4; 4000], 512, |_| 1.5);
    assert!((heard[0] - 0.2).abs() < 0.001, "{}", heard[0]);
    assert_eq!(heard.last(), Some(&(0.4 * 1.5)));
}

#[test]
fn turned_down_it_settles_and_lets_go_of_the_sound_with_no_step() {
    let sound = tone(200.0, 1.0, RATE as usize);
    let mut chain = Chain::new(RATE);
    let loud = heard_in(&mut chain, &sound, 512, |_| 2.0);
    assert!(!chain.is_settled());
    // From where the tone starts again.
    let quieter = heard_in(&mut chain, &sound, 512, |_| 1.0);
    assert!(chain.is_settled());
    // Not as soon as its volume is there, but once the limiter lets go too.
    chain.reset();
    chain.feed(&[1.0; MAX_FEED * CHANNELS], &at(2.0));
    chain.rest(&at(1.0));
    assert!(!chain.is_settled());
    chain.reset();
    let both = [&loud[loud.len() / 2..], &quieter].concat();
    assert!(steepest(&both) <= steepest(&sound) * 1.1);
    let last = sound.len() / 20 * 19;
    assert!(quieter[last..] == sound[last..], "as it is in the end");

    // What it held is let go of as it is.
    chain.feed(&sound[..400], &at(1.0));
    chain.let_go();
    let mut rest = vec![0.0; 400];
    assert_eq!(chain.add_into(&mut rest), 200);
    assert_eq!(rest, sound[..400]);
    assert_eq!(chain.held(), 0);
}

#[test]
fn on_its_way_down_from_above_nothing_is_past_full_scale() {
    let sound = vec![1.0; RATE as usize * 2 * CHANNELS];
    let heard = heard_in(&mut Chain::new(RATE), &sound, 64, |mix| {
        if mix < 100 { 2.0 } else { 0.9 }
    });
    assert!(loudest(&heard) <= 1.0);
    assert_eq!(heard.last(), Some(&0.9));

    // Nor what gets loud just then, after the quiet that was.
    let quiet = 64 * 100 + 240 + 50;
    let sound: Vec<f32> = (0..RATE as usize)
        .map(|at| if at < quiet * CHANNELS { 0.1 } else { 1.0 })
        .collect();
    let heard = heard_in(&mut Chain::new(RATE), &sound, 64, |mix| {
        if mix < 100 { 2.0 } else { 0.9 }
    });
    assert!(loudest(&heard) <= 1.0, "{}", loudest(&heard));
}

#[test]
fn sound_turned_down_to_full_scale_is_never_rounded_past_it() {
    for step in 501..1000 {
        let peak = step as f32 / 1000.0;
        let heard = heard_in(&mut Chain::new(RATE), &[peak; 2000], 512, |_| 2.0);
        assert!(loudest(&heard) <= 1.0, "{peak}: {}", loudest(&heard));
        assert!(loudest(&heard) > 0.999, "{peak}: {}", loudest(&heard));
    }
}

#[test]
fn sound_that_ends_is_heard_as_if_silence_followed() {
    // Shorter than it looks ahead, and longer.
    for frames in [1, 100, 240, 241, 1000] {
        let sound = tone(440.0, 0.9, frames);
        let silence = vec![0.0; 1000 * CHANNELS];
        let followed = [&sound[..], &silence].concat();
        let ended = heard_in(&mut Chain::new(RATE), &sound, 64, |_| 2.0);
        let followed = heard_in(&mut Chain::new(RATE), &followed, 64, |_| 2.0);
        for (at, (is, want)) in ended.iter().zip(&followed).enumerate() {
            assert!((is - want).abs() < 1e-6, "{frames}: {at}: {is}, {want}");
        }
    }
}

#[test]
fn told_again_that_no_more_comes_nothing_changes() {
    let sound = tone(440.0, 1.0, 1000);
    let after = |times: usize| {
        let mut chain = Chain::new(RATE);
        heard_in(&mut chain, &sound, 64, |_| 2.0);
        for _ in 0..times {
            chain.finish();
        }
        heard_in(&mut chain, &sound, 64, |_| 2.0)
    };
    assert_eq!(after(1), after(50));
}

#[test]
fn the_next_files_sound_goes_on_from_the_last_ones() {
    let sound = tone(200.0, 1.0, RATE as usize);
    let mut chain = Chain::new(RATE);
    let first = heard_in(&mut chain, &sound, 512, |_| 2.0);
    let next = heard_in(&mut chain, &sound, 512, |_| 2.0);
    let both = [&first[first.len() / 2..], &next].concat();
    let (steepest, of_a_tone) = (steepest(&both), steepest(&sound));
    assert!(steepest <= of_a_tone * 1.1, "{steepest} over {of_a_tone}");
}

#[test]
fn it_says_how_loud_the_sound_was_before_the_volume() {
    let mut chain = Chain::new(RATE);
    assert_eq!(chain.feed(&[0.1, -0.7, 0.3, 0.2], &at(2.0)), 0.7);
    assert_eq!(chain.feed(&[], &at(2.0)), 0.0);
}

#[test]
fn samples_that_arent_sound_do_no_harm() {
    let mut sound = tone(440.0, 0.5, 4000);
    for (at, bad) in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX]
        .into_iter()
        .enumerate()
    {
        sound[1000 + at * 50] = bad;
    }
    let heard = heard_in(&mut Chain::new(RATE), &sound, 512, |_| 2.0);
    assert!(heard.iter().all(|sample| (-1.0..=1.0).contains(sample)));
    assert_eq!(heard[..100], tone(440.0, 1.0, 50));
}

#[test]
#[should_panic(expected = "no room")]
fn fed_more_than_it_wants_it_says_so() {
    let mut chain = Chain::new(RATE);
    for _ in 0..10 {
        chain.feed(&[0.0; MAX_FEED * CHANNELS], &at(1.0));
    }
}

fn night(volume: f32) -> Shape {
    Shape {
        night_mode: true,
        ..at(volume)
    }
}

#[test]
fn a_shape_is_plain_with_nothing_on_and_no_volume_above_full() {
    assert!(Shape::default().is_plain());
    assert!(at(0.0).is_plain());
    assert!(!at(1.01).is_plain());
    assert!(!night(0.5).is_plain());
    let too_loud = Shape {
        too_loud: true,
        ..at(0.5)
    };
    assert!(!too_loud.is_plain());
}

/// Night mode turns quiet sound up, and yet a loud moment right after it stays
/// within full scale.
#[test]
fn a_loud_moment_after_a_quiet_part_at_night_is_limited() {
    let mut sound = vec![0.01; 48_000 * CHANNELS];
    sound.extend([1.0; 4800 * CHANNELS]);
    let heard = shaped_in(&mut Chain::new(48_000), &sound, 512, |_| night(1.0));
    assert!(heard[47_000 * CHANNELS] > 0.03);
    let most = heard
        .iter()
        .fold(0.0f32, |most, sample| most.max(sample.abs()));
    assert!((0.9..=1.0).contains(&most), "{most}");
}

/// Sound past full scale is limited at any volume, if the shape says so, and
/// is else as it is.
#[test]
fn sound_that_can_be_too_loud_is_limited() {
    let sound = vec![1.5; 4800 * CHANNELS];
    let heard = |too_loud| {
        let shape = Shape {
            too_loud,
            ..at(1.0)
        };
        shaped_in(&mut Chain::new(48_000), &sound, 512, |_| shape)
    };
    assert!(heard(true).iter().all(|sample| *sample <= 1.0));
    assert_eq!(heard(false), sound);
}

/// Night mode turned off is still limited while it goes, and once gone, the
/// chain does nothing any more.
#[test]
fn turned_off_night_mode_settles() {
    let mut chain = Chain::new(48_000);
    let sound = vec![0.02; 96_000 * CHANNELS];
    let heard = shaped_in(&mut chain, &sound, 480, |mix| {
        if mix < 100 { night(1.0) } else { at(1.0) }
    });
    assert!(heard[40_000 * CHANNELS] > 0.05);
    assert!(steepest(&heard) < 0.001, "{}", steepest(&heard));
    assert_eq!(heard[60_000 * CHANNELS..], sound[60_000 * CHANNELS..]);
    assert!(chain.is_settled());
}

/// A chain set back, as after a seek, starts with night mode on at once.
#[test]
fn after_a_reset_night_mode_starts_anew() {
    let mut used = Chain::new(48_000);
    shaped_in(&mut used, &[0.9; 9600], 480, |_| night(1.0));
    used.reset();
    let sound = [0.1; 9600];
    let again = shaped_in(&mut used, &sound, 480, |_| night(1.0));
    let new = shaped_in(&mut Chain::new(48_000), &sound, 480, |_| night(1.0));
    assert_eq!(again, new);
}

/// The volume 1, and this gain for the loudness.
fn as_loud(loudness: f32) -> Shape {
    Shape {
        loudness,
        ..at(1.0)
    }
}

#[test]
fn a_shape_is_plain_if_the_volume_and_the_loudness_together_are_not_above_full() {
    let both = |volume, loudness| Shape {
        loudness,
        ..at(volume)
    };
    assert!(both(0.5, 2.0).is_plain());
    assert!(both(2.0, 0.5).is_plain());
    assert!(!both(0.6, 2.0).is_plain());
    assert_eq!(both(0.5, 3.0).gain(), 1.5);
}

/// A loudness that a file starts with is so at once, but one that comes while
/// it's heard comes slowly.
#[test]
fn the_loudness_changes_slowly_once_sound_was_heard() {
    let sound = [0.4; 48_000 * CHANNELS];
    let heard = shaped_in(&mut Chain::new(RATE), &sound, 480, |mix| {
        as_loud(if mix < 20 { 0.5 } else { 1.5 })
    });
    assert_eq!(heard[0], 0.2);
    let at = |seconds: f64| heard[(seconds * f64::from(RATE)) as usize * CHANNELS];
    assert!((at(0.45) - 0.4).abs() < 0.01, "halfway: {}", at(0.45));
    assert_eq!(at(0.75), 0.4 * 1.5);
    assert!(steepest(&heard) < 0.001, "{}", steepest(&heard));
}

/// The next file, heard with no gap, gets to its own loudness soon.
#[test]
fn the_next_files_loudness_comes_soon() {
    let mut chain = Chain::new(RATE);
    let sound = [0.4; 4800 * CHANNELS];
    shaped_in(&mut chain, &sound, 480, |_| as_loud(0.5));
    chain.start_next_file();
    let next = shaped_in(&mut chain, &sound, 480, |_| as_loud(1.5));
    assert!((next[0] - 0.2).abs() < 0.001);
    assert_eq!(next[2500 * CHANNELS], 0.4 * 1.5);
    assert!(steepest(&next) < 0.001, "{}", steepest(&next));
    // Only the first change after it.
    let after = shaped_in(&mut chain, &sound, 480, |_| as_loud(0.5));
    assert!(after[4700 * CHANNELS] > 0.4);
}

/// The chain says when the sound must go through it for its loudness alone,
/// and lets go of it once it's there.
#[test]
fn a_plain_change_of_the_loudness_goes_through_the_chain_and_out_again() {
    let mut chain = Chain::new(RATE);
    assert!(!chain.changes(&as_loud(0.5)), "nothing was heard yet");
    chain.rest(&as_loud(0.5));
    assert!(!chain.changes(&as_loud(0.5)));
    assert!(chain.changes(&as_loud(0.8)));
    let sound = [0.4; 48_000 * CHANNELS];
    let heard = shaped_in(&mut chain, &sound[..4800], 480, |_| as_loud(0.8));
    assert!((heard[0] - 0.2).abs() < 0.001, "{}", heard[0]);
    assert!(!chain.is_settled(), "on its way");
    let heard = shaped_in(&mut chain, &sound, 480, |_| as_loud(0.8));
    assert_eq!(heard.last(), Some(&(0.4 * 0.8)));
    assert!(chain.is_settled());
    assert!(!chain.changes(&as_loud(0.8)));
    // A file that rests before the next one starts is no reason to hurry.
    chain.start_next_file();
    chain.rest(&as_loud(0.8));
    let slow = shaped_in(&mut chain, &sound[..4800], 480, |_| as_loud(0.4));
    assert!(*slow.last().unwrap() > 0.28, "{:?}", slow.last());
}

/// Loud sound that a gain makes too loud is limited, also on the way to it.
#[test]
fn a_loudness_gain_never_goes_past_full_scale() {
    let sound = vec![0.9; 48_000 * CHANNELS];
    let heard = shaped_in(&mut Chain::new(RATE), &sound, 480, |mix| {
        as_loud(if mix < 10 { 1.0 } else { 3.0 })
    });
    assert!(loudest(&heard) <= 1.0, "{}", loudest(&heard));
    assert!(*heard.last().unwrap() > 0.99);
}

/// Night mode that fades after it was turned off still makes what's quiet
/// louder, so a loud moment just then is limited too.
#[test]
fn a_loud_moment_while_night_mode_fades_is_limited() {
    let off = 100 * 480;
    let sound: Vec<f32> = (0..off + 4800)
        .flat_map(|at| [if at < off + 480 { 0.01 } else { 1.0 }; CHANNELS])
        .collect();
    let heard = shaped_in(&mut Chain::new(RATE), &sound, 480, |mix| {
        if mix < 100 { night(1.0) } else { at(1.0) }
    });
    assert!(loudest(&heard) <= 1.0, "{}", loudest(&heard));
    assert!(loudest(&heard) > 0.99);
}

/// It doesn't call itself settled while an effect still changes the sound:
/// the sound would jump, let go of then.
#[test]
fn it_isnt_settled_while_anything_changes_the_sound() {
    let mut chain = Chain::new(RATE);
    let quiet = [0.01; 480 * CHANNELS];
    shaped_in(&mut chain, &quiet, 480, |_| night(1.0));
    shaped_in(&mut chain, &quiet, 480, |_| at(1.0));
    assert!(!chain.is_settled(), "night mode fades");
    let mut chain = Chain::new(RATE);
    shaped_in(&mut chain, &quiet, 480, |_| as_loud(2.0));
    assert!(!chain.is_settled(), "it's louder");
}

/// On its way down from a gain above it, a loud moment is limited too.
#[test]
fn a_loud_moment_while_the_loudness_falls_is_limited() {
    let sound: Vec<f32> = (0..9_600)
        .flat_map(|at| [if at < 5_280 { 0.01 } else { 0.9 }; CHANNELS])
        .collect();
    let heard = shaped_in(&mut Chain::new(RATE), &sound, 480, |mix| {
        as_loud(if mix < 10 { 4.0 } else { 1.0 })
    });
    assert!(loudest(&heard) <= 1.0, "{}", loudest(&heard));
    assert!(loudest(&heard) > 0.99);
}

/// The band at 1 kHz made louder or quieter by `gain` decibels.
fn at_1000(gain: f32) -> Shape {
    Shape {
        bands: Bands::default().with_gain(5, gain),
        ..Shape::default()
    }
}

#[test]
fn the_equalizer_changes_the_sound_of_its_band() {
    assert!(at_1000(0.0).is_plain());
    let sound = tone(1000.0, 0.2, 48_000);
    for (gain, times) in [(6.0, 1.995), (-6.0, 0.501)] {
        assert!(!at_1000(gain).is_plain(), "also one that's quieter");
        let heard = shaped_in(&mut Chain::new(RATE), &sound, 480, |_| at_1000(gain));
        let loudest = loudest(&heard[24_000..]);
        assert!((loudest - 0.2 * times).abs() < 0.002, "{gain}: {loudest}");
    }
}

/// The bands can make a loud sound too loud, also on their way back to flat.
#[test]
fn what_the_equalizer_makes_too_loud_is_limited() {
    let sound = tone(1000.0, 0.95, 48_000);
    let heard = shaped_in(&mut Chain::new(RATE), &sound, 480, |mix| {
        at_1000(if mix < 40 { 12.0 } else { 0.0 })
    });
    assert!(loudest(&heard) <= 1.0, "{}", loudest(&heard));
    assert!(loudest(&heard) > 0.99);
    let quiet_then_loud: Vec<f32> = (0..9_600)
        .flat_map(|at| {
            let turn = std::f32::consts::TAU * at as f32 / 48.0;
            [turn.sin() * if at < 5_280 { 0.01 } else { 0.95 }; CHANNELS]
        })
        .collect();
    let heard = shaped_in(&mut Chain::new(RATE), &quiet_then_loud, 480, |mix| {
        at_1000(if mix < 10 { 12.0 } else { 0.0 })
    });
    assert!(loudest(&heard) <= 1.0, "{}", loudest(&heard));
}

#[test]
fn turned_off_the_equalizer_settles_and_lets_the_sound_through() {
    let mut chain = Chain::new(RATE);
    let sound = tone(100.0, 0.5, 48_000);
    shaped_in(&mut chain, &sound[..9_600], 480, |_| at_1000(6.0));
    assert!(!chain.is_settled());
    shaped_in(&mut chain, &sound[..960], 480, |_| at(1.0));
    assert!(!chain.is_settled(), "on its way");
    // It waits for the limiter to open, too.
    shaped_in(&mut chain, &sound, 480, |_| at(1.0));
    assert!(chain.is_settled());
    assert_eq!(shaped_in(&mut chain, &sound, 480, |_| at(1.0)), sound);
}

/// After a reset, the bands of the next sound are there from its first frame,
/// with nothing left of the sound before.
#[test]
fn after_a_reset_the_equalizer_starts_anew() {
    let sound = tone(1000.0, 0.2, 4_800);
    let fresh = shaped_in(&mut Chain::new(RATE), &sound, 480, |_| at_1000(6.0));
    let mut chain = Chain::new(RATE);
    shaped_in(&mut chain, &tone(50.0, 0.9, 4_800), 480, |_| at_1000(-9.0));
    chain.reset();
    assert_eq!(shaped_in(&mut chain, &sound, 480, |_| at_1000(6.0)), fresh);
}
