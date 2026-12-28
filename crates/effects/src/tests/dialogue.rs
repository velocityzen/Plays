use super::*;
use crate::CHANNELS;

const RATE: u32 = 48_000;

/// What `frames` frames of silence become, each with a center of 0.5.
fn added(boost: &mut DialogueBoost, frames: usize) -> Vec<f32> {
    let mut mix = vec![0.0; frames * CHANNELS];
    boost.add(&mut mix, &vec![0.5; frames * CHANNELS]);
    mix
}

#[test]
fn it_adds_nothing_till_its_turned_on() {
    let mut boost = DialogueBoost::new(RATE, CHANNELS);
    assert!(boost.is_off());
    assert_eq!(added(&mut boost, 10), [0.0; 20]);
}

#[test]
fn on_from_the_start_it_adds_all_of_it_at_once() {
    let mut boost = DialogueBoost::new(RATE, CHANNELS);
    boost.turn(true);
    assert!(!boost.is_off());
    assert_eq!(added(&mut boost, 10), [0.5; 20]);
}

#[test]
fn turned_on_and_off_later_it_comes_and_goes_evenly() {
    let mut boost = DialogueBoost::new(RATE, CHANNELS);
    boost.turn(false);
    boost.turn(true);
    let comes = added(&mut boost, 4800);
    assert!(comes.windows(3).all(|three| three[0] < three[2]));
    assert_eq!(comes.last(), Some(&0.5));
    boost.turn(false);
    assert!(!boost.is_off(), "it goes evenly");
    let goes = added(&mut boost, 4800);
    assert!(goes.windows(3).all(|three| three[0] > three[2]));
    assert_eq!(goes.last(), Some(&0.0));
    assert!(boost.is_off());
}

/// Told the same again, as before each part of the sound, it goes on.
#[test]
fn told_the_same_again_it_goes_on() {
    let mut whole = DialogueBoost::new(RATE, CHANNELS);
    let mut parts = DialogueBoost::new(RATE, CHANNELS);
    whole.turn(false);
    whole.turn(true);
    parts.turn(false);
    let mut heard = Vec::new();
    for _ in 0..50 {
        parts.turn(true);
        heard.extend(added(&mut parts, 100));
    }
    assert_eq!(heard, added(&mut whole, 5000));
}

/// A center shorter than the mix, or none, adds what there is.
#[test]
fn a_center_shorter_than_the_mix_adds_what_it_has() {
    let mut boost = DialogueBoost::new(RATE, CHANNELS);
    boost.turn(true);
    let mut mix = [0.1; 8];
    boost.add(&mut mix, &[0.5; 4]);
    boost.add(&mut mix, &[]);
    assert_eq!(mix, [0.6, 0.6, 0.6, 0.6, 0.1, 0.1, 0.1, 0.1]);
}

/// In a surround sound, the center is a channel of its own.
#[test]
fn it_adds_to_each_channel_what_the_center_gives_there() {
    let mut boost = DialogueBoost::new(RATE, 3);
    boost.turn(true);
    let mut mix = [0.1; 6];
    boost.add(&mut mix, &[0.0, 0.0, 0.1, 0.0, 0.0, -0.1]);
    assert_eq!(mix, [0.1, 0.1, 0.2, 0.1, 0.1, 0.0]);
}
