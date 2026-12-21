use std::time::{Duration, Instant};

use super::*;

fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

#[test]
fn its_throughput_leaves_out_the_first_piece() {
    let asked = Instant::now();
    let mut fetch = Fetch::new(asked, Some(400_000));
    fetch.piece(asked + ms(200), 100_000);
    fetch.piece(asked + ms(300), 100_000);
    fetch.piece(asked + ms(400), 100_000);
    assert_eq!(fetch.asked(), asked);
    assert_eq!(fetch.size(), Some(400_000));
    assert_eq!(fetch.bytes(), 300_000);
    assert_eq!(fetch.pieces(), 3);
    assert_eq!(fetch.first(), Some(asked + ms(200)));
    let sample = fetch.sample().unwrap();
    assert_eq!(sample.took, ms(200));
    assert!((sample.rate - 8e6).abs() < 1e-6, "{}", sample.rate);
}

#[test]
fn fewer_than_two_pieces_are_no_sample() {
    let asked = Instant::now();
    let mut fetch = Fetch::new(asked, None);
    assert_eq!(fetch.sample(), None);
    assert_eq!(fetch.first(), None);
    fetch.piece(asked + ms(10), 1_000);
    assert_eq!(fetch.sample(), None);
}

#[test]
fn pieces_at_once_count_as_coming_in_1_ms() {
    let asked = Instant::now();
    let mut fetch = Fetch::new(asked, None);
    fetch.piece(asked, 1_000);
    fetch.piece(asked, 1_000);
    let sample = fetch.sample().unwrap();
    assert_eq!(sample.took, ms(1));
    assert!((sample.rate - 8e6).abs() < 1e-6, "{}", sample.rate);
}

#[test]
fn a_piece_of_none_is_left_out() {
    let asked = Instant::now();
    let mut fetch = Fetch::new(asked, None);
    fetch.piece(asked + ms(5), 0);
    assert_eq!((fetch.pieces(), fetch.first()), (0, None));
    fetch.piece(asked + ms(10), 1_000);
    fetch.piece(asked + ms(20), 0);
    fetch.piece(asked + ms(30), 1_000);
    assert_eq!(fetch.pieces(), 2);
    assert_eq!(fetch.sample().unwrap().took, ms(20));
}
