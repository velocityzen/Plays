use super::*;

#[test]
fn a_stepped_clock_reads_where_it_was_stepped_to_and_its_clones_with_it() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let other = clock.clone();
    assert_eq!(clock.now(), start);
    assert_eq!(clock.now(), start, "not on by itself");
    clock.step(Duration::from_millis(300));
    assert_eq!(clock.now(), start + Duration::from_millis(300));
    other.step(Duration::from_millis(200));
    assert_eq!(clock.now(), start + Duration::from_millis(500));
    assert_eq!(other.now(), clock.now());
}

/// The system's, the default too, goes on of its own, and stepping it
/// does nothing.
#[test]
fn the_systems_clock_reads_the_systems_time_and_isnt_stepped() {
    for clock in [Clock::system(), Clock::default()] {
        let before = Instant::now();
        clock.step(Duration::from_secs(3600));
        let read = clock.now();
        let after = Instant::now();
        assert!(before <= read && read <= after, "{read:?}");
    }
}
