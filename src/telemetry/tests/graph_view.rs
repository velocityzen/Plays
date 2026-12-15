use std::time::Duration;

use gpui::{Bounds, point, px, size};

use super::*;

fn bounds() -> Bounds<Pixels> {
    Bounds::new(point(px(10.), px(20.)), size(px(120.), px(40.)))
}

#[test]
fn now_is_at_the_right_a_minute_ago_at_the_left_and_the_top_value_at_the_top() {
    let values = [
        (Duration::from_secs(60), 0.),
        (Duration::from_secs(30), 5.),
        (Duration::ZERO, 10.),
    ];
    assert_eq!(
        points(&values, 10., bounds()),
        [
            point(px(10.), px(60.)),
            point(px(70.), px(40.)),
            point(px(130.), px(20.)),
        ]
    );
}

#[test]
fn values_past_the_top_or_below_none_or_older_than_a_minute_are_held_to_the_edges() {
    let values = [(Duration::from_secs(90), 20.), (Duration::ZERO, -3.)];
    assert_eq!(
        points(&values, 10., bounds()),
        [point(px(10.), px(20.)), point(px(130.), px(60.))]
    );
}

#[test]
fn with_a_top_of_none_every_value_is_at_the_bottom() {
    let values = [(Duration::from_secs(30), 0.), (Duration::ZERO, 0.)];
    assert_eq!(
        points(&values, 0., bounds()),
        [point(px(70.), px(60.)), point(px(130.), px(60.))]
    );
}

#[test]
fn a_line_needs_two_points() {
    assert!(line(&[]).is_none());
    assert!(line(&[point(px(0.), px(0.))]).is_none());
    assert!(line(&[point(px(0.), px(0.)), point(px(4.), px(2.))]).is_some());
}
