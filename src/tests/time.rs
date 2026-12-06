use super::*;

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
        assert_eq!(clock(given), Some(seconds), "{given}");
    }
}

#[test]
fn a_time_is_nothing_else() {
    for given in [
        "", "a", "ten", "1 m", " 5", "-5", "+5", "1:-5", "+1:+30", "1e3", "inf", "NaN", ".5", "5.",
        ":30", "1:", "1::0", "1::2", "1:60", "1:75", "1:60:00", "1:2:3:4", "1.5:00",
    ] {
        assert_eq!(clock(given), None, "{given:?}");
    }
}

#[test]
fn a_whole_number_is_only_digits() {
    assert_eq!(whole("2000"), Some(2000));
    for given in ["", "+1", "-1", "1.5", " 1", "1e3"] {
        assert_eq!(whole(given), None, "{given:?}");
    }
}
