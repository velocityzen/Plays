use hegel::TestCase;
use hegel::generators as gs;

use super::*;

const RATE: u32 = 48_000;

/// The gain of each frame, where they need `needs`.
fn gains(limiter: &mut Limiter, needs: &[f32]) -> Vec<f32> {
    let ahead = limiter.look_ahead();
    let after = std::iter::repeat_n(&1.0, ahead);
    let gains: Vec<f32> = (needs.iter().chain(after))
        .map(|&needs| limiter.next(needs))
        .collect();
    gains[ahead..].to_vec()
}

#[test]
fn sound_that_needs_nothing_is_let_through_as_it_is() {
    let mut limiter = Limiter::new(RATE);
    assert_eq!(gains(&mut limiter, &[1.0; 2000]), [1.0; 2000]);
    assert!(limiter.is_open());
}

#[test]
fn its_down_before_a_loud_frame_and_up_again_after() {
    let mut limiter = Limiter::new(RATE);
    let mut needs = vec![1.0; RATE as usize * 2];
    needs[1000] = 0.5;
    let gains = gains(&mut limiter, &needs);
    assert_eq!(gains[1000 - limiter.look_ahead() - 1], 1.0);
    assert!(gains[1000 - limiter.look_ahead() / 2] < 0.8);
    assert!(gains[1000] <= 0.5);
    // Up most of the way in a tenth of a second, and all of it in the end.
    let later = gains[1000 + RATE as usize / 10];
    assert!((0.75..0.9).contains(&later), "{later}");
    assert_eq!(gains.last(), Some(&1.0));
    assert!(limiter.is_open());
}

#[test]
fn reset_its_as_new() {
    let mut limiter = Limiter::new(RATE);
    for _ in 0..500 {
        limiter.next(0.1);
    }
    assert!(!limiter.is_open());
    limiter.reset();
    assert!(limiter.is_open());
    assert_eq!(gains(&mut limiter, &[1.0; 500]), [1.0; 500]);
}

#[test]
fn it_works_at_the_lowest_rates() {
    for rate in [1, 100, 1000] {
        let mut limiter = Limiter::new(rate);
        let gains = gains(&mut limiter, &[1.0, 0.25, 1.0, 1.0]);
        assert!(gains[1] <= 0.25, "at {rate}: {gains:?}");
    }
}

#[hegel::test]
fn no_frame_gets_more_than_it_needs_nor_a_step(tc: TestCase) {
    let rate = tc.draw(gs::sampled_from(vec![8_000, 44_100, 48_000]));
    let loud = tc.draw(
        gs::vecs(gs::tuples!(
            gs::integers::<usize>().max_value(3000),
            gs::floats::<f32>().min_value(0.01).max_value(1.0)
        ))
        .max_size(40),
    );
    let mut needs = vec![1.0f32; 3001];
    for (at, need) in loud {
        needs[at] = need;
    }
    let mut limiter = Limiter::new(rate);
    let window = limiter.look_ahead() + 1;
    let gains = gains(&mut limiter, &needs);
    for (at, (gain, need)) in gains.iter().zip(&needs).enumerate() {
        assert!(*gain <= need * (1.0 + 1e-6), "{at}: {gain} over {need}");
    }
    for pair in gains[..].windows(2) {
        let step = (pair[1] - pair[0]).abs();
        assert!(step <= 1.0 / window as f32 + 1e-6, "a step of {step}");
    }
}
