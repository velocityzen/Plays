use super::*;

fn monitor(x: i16, millis: u64) -> Refreshing {
    let place = xproto::Rectangle {
        x,
        y: 0,
        width: 1920,
        height: 1080,
    };
    (place, Duration::from_millis(millis))
}

#[test]
fn a_window_draws_as_often_as_the_monitor_with_its_middle() {
    let monitors = [monitor(0, 16), monitor(1920, 41)];
    let rate = |middle| rate_at(middle, &monitors).map(|rate| rate.as_millis());
    assert_eq!(rate(Some((960, 540))), Some(16));
    assert_eq!(rate(Some((1919, 0))), Some(16));
    assert_eq!(rate(Some((1920, 0))), Some(41));
}

#[test]
fn a_window_on_no_monitor_draws_as_often_as_the_first() {
    let monitors = [monitor(0, 16), monitor(1920, 41)];
    assert_eq!(rate_at(Some((-50, 9000)), &monitors), Some(monitors[0].1));
    assert_eq!(rate_at(None, &monitors), Some(monitors[0].1));
    assert_eq!(rate_at(Some((0, 0)), &[]), None);
}
