use super::*;

#[test]
fn a_time_shows_as_a_clock_shows_it() {
    for (seconds, shown) in [
        (0.0, "0:00"),
        (59.9, "0:59"),
        (61.0, "1:01"),
        (3725.0, "1:02:05"),
        (-3.0, "0:00"),
        (f64::NAN, "0:00"),
    ] {
        assert_eq!(Seconds(seconds).to_string(), shown, "{seconds}");
    }
    assert_eq!(format!("{:.1}", Seconds(12.34)), "0:12.3");
    assert_eq!(format!("{:.1}", Seconds(3723.0)), "1:02:03.0");
    assert_eq!(format!("{:.1}", Seconds(59.96)), "1:00.0");
    for (seconds, shown) in [
        (0.0, "0:00:00.000"),
        (-1.0, "0:00:00.000"),
        (59.999, "0:00:59.999"),
        (90.5, "0:01:30.500"),
        (3599.9996, "1:00:00.000"),
        (36_061.001, "10:01:01.001"),
    ] {
        assert_eq!(format!("{:#.3}", Seconds(seconds)), shown, "{seconds}");
    }
}

#[test]
fn a_clocks_parts_are_cut_to_whole_seconds_or_rounded_to_places() {
    let clock = |hours, minutes, seconds, fraction| Clock {
        hours,
        minutes,
        seconds,
        fraction,
    };
    assert_eq!(Seconds(5025.678).clock(3), clock(1, 23, 45, 678));
    assert_eq!(Seconds(5025.678).clock(0), clock(1, 23, 45, 0));
    assert_eq!(Seconds(59.9996).clock(3), clock(0, 1, 0, 0));
    assert_eq!(Seconds(59.9996).clock(0), clock(0, 0, 59, 0));
}

#[test]
fn a_time_from_outside_is_a_number() {
    for seconds in [0.0, -2.5, 90.5, f64::MAX] {
        assert_eq!(Seconds::finite(seconds), Some(Seconds(seconds)));
        assert_eq!(Seconds::try_from(seconds), Ok(Seconds(seconds)));
    }
    for seconds in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(Seconds::finite(seconds), None, "{seconds}");
        assert_eq!(Seconds::try_from(seconds), Err(NotATime), "{seconds}");
    }
}

#[test]
fn a_time_read_from_outside_is_a_number() {
    use serde::Deserialize;
    use serde::de::value::{Error, F64Deserializer};

    let read = |seconds: f64| Seconds::deserialize(F64Deserializer::<Error>::new(seconds)).ok();
    assert_eq!(read(90.5), Some(Seconds(90.5)));
    for seconds in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(read(seconds), None, "{seconds}");
    }
    let json = |text: &str| serde_json::from_str::<Seconds>(text).ok();
    assert_eq!(json("12"), Some(Seconds(12.0)), "a whole number");
    assert_eq!(json("1e400"), None, "past what a number holds");
}

#[test]
fn a_time_is_read_as_seconds() {
    assert_eq!("1:02:03.5".parse(), Ok(Seconds(3723.5)));
    assert_eq!("+5".parse::<Seconds>(), Err(NotATime));
}

#[test]
fn a_time_is_seconds_or_minutes_and_seconds_or_hours_minutes_and_seconds() {
    for (given, seconds) in [
        ("0", 0.0),
        ("90", 90.0),
        ("90.5", 90.5),
        ("1:30", 90.0),
        ("1:02.5", 62.5),
        ("0:00.25", 0.25),
        ("23:45", 1425.0),
        ("90:00", 5400.0),
        ("120:00", 7200.0),
        ("1:23:45", 5025.0),
        ("1:02:03.5", 3723.5),
    ] {
        assert_eq!(read(given), Some(seconds), "{given}");
    }
}

#[test]
fn a_time_is_nothing_else() {
    for given in [
        "", "a", "ten", "1 m", " 5", "-5", "+5", "1:-5", "+1:+30", "1e3", "inf", "NaN", ".5", "5.",
        ":30", "1:", "1::0", "1::2", "1:60", "1:75", "1:60:00", "1:2:3:4", "1.5:00",
    ] {
        assert_eq!(read(given), None, "{given:?}");
    }
}

#[test]
fn a_time_is_read_as_far_as_its_minutes_can_be_counted() {
    // `u64::MAX` minutes: 307445734561825860 hours and 15 minutes.
    let most = u64::MAX as f64 * 60.0;
    assert_eq!(read("307445734561825860:15:00"), Some(most));
    assert_eq!(read("18446744073709551615:00"), Some(most));
    for given in [
        "307445734561825860:16:00",
        "307445734561825861:00:00",
        "18446744073709551615:00:00",
    ] {
        assert_eq!(read(given), None, "{given}");
    }
}

#[test]
fn a_whole_number_is_only_digits() {
    assert_eq!(whole("2000"), Some(2000));
    for given in ["", "+1", "-1", "1.5", " 1", "1e3"] {
        assert_eq!(whole(given), None, "{given:?}");
    }
}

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
