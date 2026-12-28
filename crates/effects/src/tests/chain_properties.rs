use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Up to `most` frames of sound made of samples from `-peak` to `peak`.
fn sound(tc: &TestCase, peak: f32, most: usize) -> Vec<f32> {
    let pattern = tc.draw(
        gs::vecs(gs::floats::<f32>().min_value(-peak).max_value(peak))
            .min_size(1)
            .max_size(64),
    );
    let frames = tc.draw(gs::integers::<usize>().min_value(1).max_value(most));
    (0..frames)
        .flat_map(|i| [pattern[i % pattern.len()], pattern[i * 3 % pattern.len()]])
        .collect()
}

fn rate(tc: &TestCase) -> u32 {
    tc.draw(gs::sampled_from(vec![1000, 8_000, 44_100, 48_000, 192_000]))
}

/// The sizes of the mixes it's heard in, gone round.
fn mixes(tc: &TestCase) -> Vec<usize> {
    tc.draw(
        gs::vecs(gs::integers::<usize>().min_value(1).max_value(700))
            .min_size(1)
            .max_size(8),
    )
}

/// Plays `sound` through `chain` in `mixes`, each at one of `volumes`, both
/// gone round.
fn play(chain: &mut Chain, sound: &[f32], mixes: &[usize], volumes: &[f32]) -> Vec<f32> {
    let mut heard = vec![0.0; sound.len()];
    let (mut fed, mut taken) = (0, 0);
    let mut turns = mixes.iter().cycle().zip(volumes.iter().cycle());
    while taken < heard.len() {
        let (&mix, &volume) = turns.next().expect("they go round");
        let mix_end = (taken + mix * CHANNELS).min(heard.len());
        while taken < mix_end {
            let wants = chain.wants((mix_end - taken) / CHANNELS) * CHANNELS;
            let end = (fed + wants).min(sound.len());
            if fed == end {
                chain.finish();
            } else {
                chain.feed(&sound[fed..end], volume);
                fed = end;
            }
            taken += chain.add_into(&mut heard[taken..mix_end]) * CHANNELS;
        }
    }
    assert_eq!(chain.held(), 0, "all it took was heard");
    heard
}

#[hegel::test]
fn no_sound_at_any_volumes_above_full_goes_past_full_scale(tc: TestCase) {
    let mut chain = Chain::new(rate(&tc));
    let sound = sound(&tc, 4.0, 5000);
    let volumes = tc.draw(
        gs::vecs(gs::floats::<f32>().min_value(1.001).max_value(2.0))
            .min_size(1)
            .max_size(8),
    );
    for sample in play(&mut chain, &sound, &mixes(&tc), &volumes) {
        assert!((-1.0..=1.0).contains(&sample), "{sample}");
    }
}

#[hegel::test]
fn sound_that_needs_no_limiter_is_as_it_was_times_the_volume(tc: TestCase) {
    let mut chain = Chain::new(rate(&tc));
    let sound = sound(&tc, 0.5, 5000);
    let volume = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(2.0));
    let expected: Vec<f32> = sound.iter().map(|sample| sample * volume).collect();
    assert_eq!(play(&mut chain, &sound, &mixes(&tc), &[volume]), expected);
}

#[hegel::test]
fn turned_down_to_full_it_settles_whatever_it_played(tc: TestCase) {
    let rate = rate(&tc);
    let mut chain = Chain::new(rate);
    let loud = sound(&tc, 4.0, 3000);
    let mixes = mixes(&tc);
    play(&mut chain, &loud, &mixes, &[2.0]);
    // Two seconds on, however loud it goes on.
    let on: Vec<f32> = loud
        .iter()
        .copied()
        .cycle()
        .take(rate as usize * 4)
        .collect();
    let heard = play(&mut chain, &on, &mixes, &[1.0]);
    assert!(chain.is_settled());
    let last = heard.len() - CHANNELS;
    assert_eq!(heard[last..], on[last..]);
}
