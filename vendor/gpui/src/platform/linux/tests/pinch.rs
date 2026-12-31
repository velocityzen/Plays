use super::*;

#[test]
fn each_event_says_what_changed_since_the_last() {
    let mut pinch = Pinch::default();
    assert_eq!(pinch.begin(), (TouchPhase::Started, 0.));
    assert_eq!(pinch.update(2.), Some((TouchPhase::Moved, 1.)));
    assert_eq!(pinch.update(3.), Some((TouchPhase::Moved, 0.5)));
    assert_eq!(pinch.update(1.5), Some((TouchPhase::Moved, -0.5)));
    assert_eq!(pinch.end(), Some((TouchPhase::Ended, 0.)));
}

#[test]
fn a_second_pinch_starts_anew() {
    let mut pinch = Pinch::default();
    pinch.begin();
    pinch.update(4.);
    pinch.end();
    pinch.begin();
    assert_eq!(pinch.update(1.25), Some((TouchPhase::Moved, 0.25)));
}

#[test]
fn what_did_not_start_here_does_not_go_on_or_end() {
    let mut pinch = Pinch::default();
    assert_eq!(pinch.update(2.), None);
    assert_eq!(pinch.end(), None);
    pinch.begin();
    pinch.end();
    assert_eq!(pinch.update(2.), None);
    assert_eq!(pinch.end(), None);
}

#[test]
fn a_scale_that_cannot_be_changes_nothing() {
    let mut pinch = Pinch::default();
    pinch.begin();
    pinch.update(2.);
    for scale in [0., -1., f32::NAN, f32::INFINITY] {
        assert_eq!(pinch.update(scale), None, "{scale}");
    }
    assert_eq!(pinch.update(3.), Some((TouchPhase::Moved, 0.5)));
}
