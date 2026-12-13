//! Tests that time decoding and playing against the clock. A virtual
//! machine, as a CI runner's, is too slow or too loaded for them, so CI
//! leaves them out with the rest of the `hardware` tests.

use super::*;

#[test]
fn stirred_or_busy_it_starts_counting_again_and_kept_awake_it_never_rests() {
    let shared = Shared::new(None, 1.0);
    shared.rest_after(Duration::from_millis(50), Duration::from_secs(60));
    let mut still = None;
    // A stir each round, as playing and pausing faster than it rests.
    let stirred = (0..20).any(|_| {
        assert!(!shared.stir());
        std::thread::sleep(Duration::from_millis(10));
        shared.rests_now(&mut still, false, QUICK, LASTING)
    });
    assert!(!stirred, "rested though stirred");
    // Busy every few rounds.
    let busy: Vec<bool> = (0..20).map(|round| round % 3 == 0).collect();
    assert_eq!(rests_at(&shared, &mut still, &busy), None);

    shared.stay_awake(true);
    assert_eq!(
        rests_at(&shared, &mut still, &[false; 20]),
        None,
        "kept awake"
    );
    shared.stay_awake(false);
    assert!(rests_at(&shared, &mut still, &[false; 20]).is_some());
}
