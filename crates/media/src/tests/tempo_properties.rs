use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A rate sound plays at: one a device often has, or any from 8 kHz to
/// 192 kHz.
fn rate(tc: &TestCase) -> u32 {
    tc.draw(hegel::one_of!(
        gs::sampled_from(vec![8_000, 22_050, 44_100, 48_000, 96_000, 192_000]),
        gs::integers::<u32>().min_value(8_000).max_value(192_000)
    ))
}

/// Up to `frames` of sound made of `pattern`, the channels apart.
fn sound(pattern: &[f32], frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| [pattern[i % pattern.len()], pattern[i * 3 % pattern.len()]])
        .collect()
}

#[hegel::test]
fn any_sound_at_any_speeds_is_heard_in_order_and_no_louder(tc: TestCase) {
    let pattern = tc.draw(
        gs::vecs(gs::floats::<f32>().min_value(-1.0).max_value(1.0))
            .min_size(1)
            .max_size(64),
    );
    // Up to 3/8 of a second, many windows, often all of it, fed in pieces
    // of up to a sixteenth.
    let rate = rate(&tc);
    let most = rate as usize * 3 / 8;
    let frames = tc.draw(hegel::one_of!(
        gs::just(most),
        gs::integers::<usize>().max_value(most)
    ));
    let pieces = tc.draw(
        gs::vecs(
            gs::integers::<usize>()
                .min_value(1)
                .max_value(rate as usize / 16),
        )
        .min_size(1)
        .max_size(16),
    );
    let speeds = tc.draw(
        gs::vecs(
            gs::floats::<f64>()
                .min_value(MIN_SPEED)
                .max_value(MAX_SPEED),
        )
        .min_size(1)
        .max_size(16),
    );
    let sound = sound(&pattern, frames);
    let loudest = sound.iter().fold(0.0f32, |most, x| most.max(x.abs()));

    let mut stretch = Stretch::new(rate);
    let mut fed = 0;
    let mut steps = 0;
    let mut last = f64::NEG_INFINITY;
    for &piece in pieces.iter().cycle() {
        let end = (fed + piece).min(frames);
        let pts = fed as f64 / f64::from(rate);
        let taken = stretch.feed(pts, &sound[fed * SOURCE_CHANNELS..end * SOURCE_CHANNELS]);
        fed += taken;
        while stretch.step(speeds[steps % speeds.len()]) {
            steps += 1;
            let heard = stretch.read_pts().expect("what's ready has a time");
            assert!(heard >= last - 1e-9, "heard {heard} after {last}");
            last = heard;
            for x in stretch.ready() {
                assert!(x.abs() <= loudest + 1e-5, "{x} louder than {loudest}");
            }
            let ready = stretch.ready().len() / SOURCE_CHANNELS;
            stretch.take(ready);
        }
        assert!(stretch.wants() > 0, "it steps once fed what it wants");
        if fed == frames || taken == 0 && end > fed {
            break;
        }
    }
    assert_eq!(
        fed, frames,
        "it takes all the sound it's fed, as it wants it"
    );
}

/// Where a window goes on best is the place the most alike, of those as
/// much the last, roughly and then around that, whatever the sound:
/// silence too, where all are.
#[hegel::test]
fn a_window_goes_on_from_the_place_most_alike(tc: TestCase) {
    let pattern = tc.draw(
        gs::vecs(gs::floats::<f32>().min_value(-1.0).max_value(1.0))
            .min_size(1)
            .max_size(64),
    );
    let mut stretch = Stretch::new(8_000);
    let held = stretch.feed(0.0, &sound(&pattern, 8_000));
    let most = held - stretch.hop;
    let after = tc.draw(gs::integers::<usize>().max_value(most));
    let nominal = tc.draw(gs::integers::<usize>().max_value(most - stretch.search));
    let likest = |places: Vec<usize>, every| {
        let like = |&at: &usize| stretch.likeness(after, at, every);
        let most = places.iter().map(like).max_by(f32::total_cmp).unwrap();
        let mut alike = places
            .iter()
            .filter(|at| like(at).to_bits() == most.to_bits());
        *alike.next_back().unwrap()
    };
    let (low, high) = (
        nominal.saturating_sub(stretch.search),
        nominal + stretch.search,
    );
    let rough = likest((low..=high).step_by(ROUGH).collect(), ROUGH);
    let near = |at: &usize| at.abs_diff(rough) < ROUGH;
    let best = likest((low..=high).filter(near).collect(), 1);
    assert_eq!(stretch.best(after, nominal), best);
}
