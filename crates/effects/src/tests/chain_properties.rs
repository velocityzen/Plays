use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::BANDS;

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

/// Shapes that aren't plain, to go round.
fn shapes(tc: &TestCase) -> Vec<Shape> {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(8));
    (0..count)
        .map(|_| {
            let plain = Shape {
                volume: tc.draw(gs::floats::<f32>().min_value(0.0).max_value(2.0)),
                loudness: tc.draw(gs::floats::<f32>().min_value(0.0).max_value(4.0)),
                night_mode: tc.draw(gs::booleans()),
                bands: bands(tc),
                too_loud: false,
            };
            Shape {
                too_loud: plain.is_plain() || tc.draw(gs::booleans()),
                ..plain
            }
        })
        .collect()
}

/// Bands of the equalizer, half of the time flat ones.
fn bands(tc: &TestCase) -> Bands {
    if tc.draw(gs::booleans()) {
        return Bands::default();
    }
    let gains = gs::floats::<f32>().min_value(-12.0).max_value(12.0);
    Bands::new([0.0; BANDS].map(|_| tc.draw(&gains)))
}

fn at(volume: f32) -> Shape {
    Shape {
        volume,
        ..Shape::default()
    }
}

/// Plays `sound` through `chain` in `mixes`, each as one of `shapes` has it,
/// both gone round.
fn play(chain: &mut Chain, sound: &[f32], mixes: &[usize], shapes: &[Shape]) -> Vec<f32> {
    let mut heard = vec![0.0; sound.len()];
    let (mut fed, mut taken) = (0, 0);
    let mut turns = mixes.iter().cycle().zip(shapes.iter().cycle());
    while taken < heard.len() {
        let (&mix, shape) = turns.next().expect("they go round");
        let mix_end = (taken + mix * CHANNELS).min(heard.len());
        while taken < mix_end {
            let wants = chain.wants((mix_end - taken) / CHANNELS) * CHANNELS;
            let end = (fed + wants).min(sound.len());
            if fed == end {
                chain.finish();
            } else {
                chain.feed(&sound[fed..end], shape);
                fed = end;
            }
            taken += chain.add_into(&mut heard[taken..mix_end]) * CHANNELS;
        }
    }
    assert_eq!(chain.held(), 0, "all it took was heard");
    heard
}

#[hegel::test]
fn no_sound_goes_past_full_scale_however_its_shaped(tc: TestCase) {
    let mut chain = Chain::new(rate(&tc));
    let sound = sound(&tc, 4.0, 5000);
    let shapes = shapes(&tc);
    for sample in play(&mut chain, &sound, &mixes(&tc), &shapes) {
        assert!((-1.0..=1.0).contains(&sample), "{sample}");
    }
}

#[hegel::test]
fn sound_that_needs_no_limiter_is_as_it_was_times_the_volume(tc: TestCase) {
    let mut chain = Chain::new(rate(&tc));
    let sound = sound(&tc, 0.5, 5000);
    let volume = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(2.0));
    let expected: Vec<f32> = sound.iter().map(|sample| sample * volume).collect();
    assert_eq!(
        play(&mut chain, &sound, &mixes(&tc), &[at(volume)]),
        expected
    );
}

#[hegel::test]
fn back_to_plain_it_settles_whatever_it_played(tc: TestCase) {
    let rate = rate(&tc);
    let mut chain = Chain::new(rate);
    let loud = sound(&tc, 4.0, 3000);
    let mixes = mixes(&tc);
    play(&mut chain, &loud, &mixes, &shapes(&tc));
    // Two seconds on, however loud it goes on.
    let on: Vec<f32> = loud
        .iter()
        .copied()
        .cycle()
        .take(rate as usize * 4)
        .collect();
    let heard = play(&mut chain, &on, &mixes, &[at(1.0)]);
    assert!(chain.is_settled());
    let last = heard.len() - CHANNELS;
    assert_eq!(heard[last..], on[last..]);
}

/// Two of the channels of a surround sound, the others silent, are changed as
/// the same stereo sound is. A sound of one channel is as loud as from two.
#[hegel::test]
fn sound_with_more_or_fewer_channels_is_changed_as_stereo_is(tc: TestCase) {
    let sound = sound(&tc, 1.0, 4000);
    let rate = rate(&tc);
    let shapes = shapes(&tc);
    let (frames, _) = sound.as_chunks::<CHANNELS>();
    let heard = played_whole::<CHANNELS>(rate, &sound, &shapes);

    let wide: Vec<f32> = (frames.iter())
        .flat_map(|&[left, right]| [left, 0.0, 0.0, 0.0, right, 0.0])
        .collect();
    let wide = played_whole::<6>(rate, &wide, &shapes);
    let of_two: Vec<f32> = (wide.as_chunks::<6>().0.iter())
        .flat_map(|frame| [frame[0], frame[4]])
        .collect();
    assert_eq!(of_two, heard);

    let left: Vec<f32> = frames.iter().map(|frame| frame[0]).collect();
    let both: Vec<f32> = left.iter().flat_map(|&sample| [sample; 2]).collect();
    let both = played_whole::<CHANNELS>(rate, &both, &shapes);
    let alone = played_whole::<1>(rate, &left, &shapes);
    let first: Vec<f32> = both.iter().copied().step_by(CHANNELS).collect();
    assert_eq!(alone, first);
}

/// `sound` with `N` channels through a chain, shaped as the next of `shapes`
/// every `MAX_FEED` frames.
fn played_whole<const N: usize>(rate: u32, sound: &[f32], shapes: &[Shape]) -> Vec<f32> {
    let mut chain = ChainOf::<N>::new(rate);
    let mut heard = vec![0.0; sound.len()];
    let mut taken = 0;
    for (part, shape) in sound.chunks(MAX_FEED * N).zip(shapes.iter().cycle()) {
        chain.feed(part, shape);
        taken += chain.add_into(&mut heard[taken * N..]);
    }
    chain.finish();
    taken += chain.add_into(&mut heard[taken * N..]);
    assert_eq!(taken * N, sound.len());
    heard
}
