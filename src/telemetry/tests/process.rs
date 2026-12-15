use std::time::{Duration, Instant};

use super::*;

#[test]
fn cpu_time_over_wall_time_is_the_cores_kept_busy() {
    let start = Instant::now();
    let second = start + Duration::from_secs(1);
    let busy = |seconds: f64| Duration::from_secs_f64(seconds);
    assert_eq!(cores((start, busy(2.)), (second, busy(2.5))), Some(0.5));
    assert_eq!(cores((start, busy(0.)), (second, busy(3.))), Some(3.));
}

#[test]
fn no_time_between_or_cpu_time_gone_down_is_no_share_or_none() {
    let start = Instant::now();
    let second = start + Duration::from_secs(1);
    assert_eq!(
        cores((start, Duration::ZERO), (start, Duration::from_secs(1))),
        None
    );
    assert_eq!(
        cores((second, Duration::ZERO), (start, Duration::ZERO)),
        None
    );
    assert_eq!(
        cores(
            (start, Duration::from_secs(5)),
            (second, Duration::from_secs(1))
        ),
        Some(0.)
    );
}

#[test]
fn this_process_has_memory_threads_and_cpu_time_that_grows() {
    let before = now();
    assert!(before.memory > 0, "{before:?}");
    assert!(before.threads >= 1, "{before:?}");
    // Work that takes the CPU some milliseconds, which it counts in
    // microseconds.
    let mut spun = 0u64;
    for turn in 0..20_000_000u64 {
        spun = std::hint::black_box(spun.wrapping_mul(31).wrapping_add(turn));
    }
    assert!(now().cpu > before.cpu, "{spun}");
}
