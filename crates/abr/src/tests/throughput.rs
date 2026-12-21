use std::time::Duration;

use super::*;

fn sample(megabits: f64, seconds: f64) -> Sample {
    Sample {
        rate: megabits * 1e6,
        took: Duration::from_secs_f64(seconds),
    }
}

/// A throughput of `samples`, each of `seconds`, at `megabits` a second.
fn steady(megabits: f64, seconds: f64, samples: usize) -> Throughput {
    let mut throughput = Throughput::default();
    for _ in 0..samples {
        throughput.add(sample(megabits, seconds));
    }
    throughput
}

fn near(estimate: Option<f64>, expected: f64) -> bool {
    estimate.is_some_and(|estimate| (estimate - expected).abs() < 1.0)
}

#[test]
fn nothing_measured_is_no_estimate() {
    let throughput = Throughput::default();
    assert_eq!(throughput.average(), None);
    assert_eq!(throughput.safe(), None);
}

#[test]
fn one_sample_is_the_estimate_and_90_percent_of_it_safe() {
    let throughput = steady(5.0, 1.0, 1);
    assert!(
        near(throughput.average(), 5e6),
        "{:?}",
        throughput.average()
    );
    assert!(near(throughput.safe(), 4.5e6), "{:?}", throughput.safe());
}

/// The lower of the two averages: the fast one as it falls, the slow one
/// as it rises.
#[test]
fn it_falls_fast_and_rises_slowly() {
    let mut falling = steady(10.0, 2.0, 10);
    falling.add(sample(2.0, 2.0));
    assert!(
        near(falling.average(), 5_998_045.92),
        "{:?}",
        falling.average()
    );
    let mut rising = steady(2.0, 2.0, 10);
    rising.add(sample(10.0, 2.0));
    assert!(
        near(rising.average(), 3_942_485.91),
        "{:?}",
        rising.average()
    );
}

#[test]
fn a_longer_download_weighs_more() {
    let mut short = steady(10.0, 2.0, 10);
    short.add(sample(2.0, 1.0));
    let mut long = steady(10.0, 2.0, 10);
    long.add(sample(2.0, 4.0));
    assert!(near(short.average(), 7_655_235.11), "{:?}", short.average());
    assert!(near(long.average(), 3_998_534.80), "{:?}", long.average());
}

#[test]
fn a_rate_that_is_not_a_number_or_below_none_is_left_out() {
    let mut throughput = steady(5.0, 1.0, 1);
    for rate in [f64::NAN, f64::INFINITY, -1.0] {
        throughput.add(Sample {
            rate,
            took: Duration::from_secs(1),
        });
    }
    assert!(
        near(throughput.average(), 5e6),
        "{:?}",
        throughput.average()
    );
}

/// A sample that took no time weighs nothing: alone, it's no estimate.
#[test]
fn a_sample_that_took_no_time_weighs_nothing() {
    let mut throughput = Throughput::default();
    throughput.add(sample(5.0, 0.0));
    assert_eq!(throughput.average(), None);
    let mut throughput = steady(5.0, 1.0, 1);
    throughput.add(sample(50.0, 0.0));
    assert!(
        near(throughput.average(), 5e6),
        "{:?}",
        throughput.average()
    );
}
