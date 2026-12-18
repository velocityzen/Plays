use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

/// The slider goes from the slowest to none, on a log scale: its middle
/// is as many times faster than its start as its end is than its middle.
#[test]
fn the_slider_goes_from_the_slowest_to_none_on_a_log_scale() {
    assert_eq!(Speed::at(0.0), Speed::Limited(SLOWEST));
    assert_eq!(Speed::at(-1.0), Speed::Limited(SLOWEST));
    assert_eq!(Speed::at(1.0), Speed::Unlimited);
    let Speed::Limited(middle) = Speed::at(0.5) else {
        panic!("limited")
    };
    assert!(
        (middle - (SLOWEST * FASTEST).sqrt()).abs() < 1.0,
        "{middle}"
    );
    for share in [0.0, 0.25, 0.5, 0.99] {
        assert!((Speed::at(share).share() - share).abs() < 1e-9, "{share}");
    }
    assert_eq!(Speed::Unlimited.share(), 1.0);
    assert_eq!(Speed::Limited(SLOWEST / 2.0).share(), 0.0);
    assert_eq!(Speed::Limited(SLOWEST).name(), "500 kbit/s");
    assert_eq!(Speed::Limited(12_345_678.0).name(), "12.3 Mbit/s");
    assert_eq!(Speed::Unlimited.name(), "Unlimited");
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
    network.tell(Box::new(move |set| {
        let mut heard = hearing.lock().unwrap();
        heard.push(set);
        heard.len() < 3
    }));
    network.set_speed(Speed::Limited(SLOWEST));
    network.set_cut(true);
    network.set_cut(false);
    let limited = Set {
        speed: Speed::Limited(SLOWEST),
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
