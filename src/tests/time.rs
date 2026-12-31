use super::*;

#[test]
fn a_time_of_day_is_as_the_clock_here_shows_it() {
    let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_765_000_000);
    let Clock {
        hours,
        minutes,
        seconds,
        ..
    } = clock_of_day(at);
    assert!(hours < 24 && minutes < 60);
    assert_eq!(seconds, 1_765_000_000 % 60, "the same in every time zone");
    let shown = of_day(at);
    assert!(shown.contains(&format!("{minutes:02}")), "{shown}");
    if cfg!(not(target_os = "macos")) {
        assert_eq!(shown, format!("{hours}:{minutes:02}"));
    }
    let later = of_day(at + std::time::Duration::from_secs(60));
    assert_ne!(later, shown, "a minute on");
}
