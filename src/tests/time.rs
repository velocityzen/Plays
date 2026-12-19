use super::*;

#[test]
fn a_time_of_day_is_as_the_clock_here_shows_it() {
    let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_765_000_000);
    let (hour, minute) = hour_and_minute(at);
    assert!(hour < 24 && minute < 60);
    let shown = of_day(at);
    assert!(shown.contains(&format!("{minute:02}")), "{shown}");
    if cfg!(not(target_os = "macos")) {
        assert_eq!(shown, format!("{hour}:{minute:02}"));
    }
    let later = of_day(at + std::time::Duration::from_secs(60));
    assert_ne!(later, shown, "a minute on");
}
