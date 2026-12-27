use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

/// The slider goes from the slowest to none, on a log scale: its middle
/// is as many times faster than its start as its end is than its middle.
#[test]
fn the_slider_goes_from_the_slowest_to_none_on_a_log_scale() {
    assert_eq!(Speed::at(0.0), Speed::Limited(MIN_SPEED));
    assert_eq!(Speed::at(-1.0), Speed::Limited(MIN_SPEED));
    assert_eq!(Speed::at(1.0), Speed::Unlimited);
    let Speed::Limited(middle) = Speed::at(0.5) else {
        panic!("limited")
    };
    assert!(
        (middle - (MIN_SPEED * MAX_SPEED).sqrt()).abs() < 1.0,
        "{middle}"
    );
    for share in [0.0, 0.25, 0.5, 0.99] {
        assert!((Speed::at(share).share() - share).abs() < 1e-9, "{share}");
    }
    assert_eq!(Speed::Unlimited.share(), 1.0);
    assert_eq!(Speed::Limited(MIN_SPEED / 2.0).share(), 0.0);
    assert_eq!(Speed::Limited(MIN_SPEED).name(), "500 kbit/s");
    assert_eq!(Speed::Limited(12_345_678.0).name(), "12.3 Mbit/s");
    assert_eq!(Speed::Unlimited.name(), "Unlimited");
}

/// How late answers come is set from none to `LATEST` along its slider,
/// in steps of 10 ms, and said as the latest they come.
#[test]
fn how_late_answers_come_is_set_from_none_to_the_latest() {
    assert_eq!(Late::at(0.0), Late::default());
    assert_eq!(Late::at(-1.0), Late::default());
    assert_eq!(Late::at(f64::NAN), Late::default());
    assert_eq!(Late::at(1.0).max(), MAX_DELAY);
    assert_eq!(Late::at(2.0).max(), MAX_DELAY);
    assert_eq!(Late::at(0.4004).max(), Duration::from_millis(800));
    assert_eq!(Late::at(0.4026).max(), Duration::from_millis(810));
    for share in [0.0, 0.25, 0.5, 1.0] {
        assert_eq!(Late::at(share).share(), share);
    }
    // Kept later than the slider goes, it's at its end.
    assert_eq!(Late(5000).share(), 1.0);
    assert_eq!(Late::default().name(), "At once");
    assert_eq!(Late::at(0.4).name(), "Up to 800 ms");
    assert_eq!(Late::at(1.0).name(), "Up to 2000 ms");
}

/// Each answer comes a random time late, from none up to the most, some
/// hardly late and some nearly the most; with none set, each at once.
#[test]
fn each_answer_comes_a_random_time_late_up_to_the_most() {
    let mut random = fastrand::Rng::with_seed(7);
    let late = Late::at(0.5);
    let picked: Vec<Duration> = (0..1000).map(|_| late.pick(&mut random)).collect();
    let earliest = picked.iter().min().copied().unwrap();
    let latest = picked.iter().max().copied().unwrap();
    assert!(latest <= late.max(), "{latest:?}");
    assert!(earliest < late.max() / 20, "{earliest:?}");
    assert!(latest > late.max() * 19 / 20, "{latest:?}");
    for _ in 0..100 {
        assert_eq!(Late::default().pick(&mut random), Duration::ZERO);
    }
}

/// How late answers come is the network's, as it's set.
#[test]
fn how_late_answers_come_is_the_network_s() {
    let network = Network::new(Speed::Unlimited);
    assert_eq!(network.late(), Late::default());
    network.set_late(Late::at(0.5));
    assert_eq!(network.late(), Late::at(0.5));
}

fn limited(bits: f64) -> Set {
    Set {
        speed: Speed::Limited(bits),
        cut: false,
    }
}

/// Bytes taken pass at the speed set, one after another; what's not
/// taken for a while doesn't pass sooner later.
#[test]
fn bytes_pass_at_the_speed_set() {
    let now = Instant::now();
    let second = Duration::from_secs(1);
    let mut limit = Limit::new(limited(8_000.0), now);
    limit.take(now, 1_000);
    assert_eq!(limit.passed_at(), Some(now + second));
    limit.take(now, 500);
    assert_eq!(limit.passed_at(), Some(now + second * 3 / 2));
    let later = now + second * 10;
    limit.take(later, 1_000);
    assert_eq!(limit.passed_at(), Some(later + second), "none saved up");

    let mut unlimited = Limit::new(
        Set {
            speed: Speed::Unlimited,
            cut: false,
        },
        now,
    );
    unlimited.take(now, 1_000_000_000);
    assert_eq!(unlimited.passed_at(), Some(now));
}

/// A speed set while bytes wait passes what's left at the new speed; a cut
/// network passes none till it's back, and then what was left.
#[test]
fn what_waits_passes_as_the_network_is_set() {
    let now = Instant::now();
    let second = Duration::from_secs(1);
    let mut limit = Limit::new(limited(8_000.0), now);
    limit.take(now, 2_000);
    limit.set(now + second, limited(16_000.0));
    assert_eq!(limit.passed_at(), Some(now + second * 3 / 2));
    limit.set(
        now + second * 5 / 4,
        Set {
            speed: Speed::Limited(16_000.0),
            cut: true,
        },
    );
    assert_eq!(limit.passed_at(), None);
    limit.take(now + second * 2, 0);
    assert_eq!(limit.passed_at(), None, "nothing passes while it's cut");
    limit.set(now + second * 10, limited(16_000.0));
    assert_eq!(limit.passed_at(), Some(now + second * 10 + second / 4));
}

/// What listens to the network is told what it's set to at once, and as
/// it changes, till it no longer listens.
#[test]
fn the_network_tells_what_listens() {
    let network = Network::new(Speed::Unlimited);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hearing = Arc::clone(&heard);
    network.subscribe(Box::new(move |set| {
        let mut heard = hearing.lock().unwrap();
        heard.push(set);
        heard.len() < 3
    }));
    network.set_speed(Speed::Limited(MIN_SPEED));
    network.set_cut(true);
    network.set_cut(false);
    let limited = Set {
        speed: Speed::Limited(MIN_SPEED),
        cut: false,
    };
    let cut = Set {
        cut: true,
        ..limited
    };
    let unlimited = Set {
        speed: Speed::Unlimited,
        cut: false,
    };
    assert_eq!(*heard.lock().unwrap(), [unlimited, limited, cut]);
    assert_eq!(network.get(), limited);
}
