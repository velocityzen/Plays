use super::*;

#[test]
fn a_preview_has_the_volume_of_the_one_before_it() {
    assert_eq!(valid(Some(0.4)), 0.4);
    assert_eq!(valid(Some(0.0)), 0.0);
}

#[test]
fn a_volume_that_is_missing_or_broken_does_no_harm() {
    assert_eq!(valid(None), 1.0);
    assert_eq!(valid(Some(f32::NAN)), 1.0);
    assert_eq!(valid(Some(f32::INFINITY)), 1.0);
    assert_eq!(valid(Some(7.0)), 1.0);
    assert_eq!(valid(Some(-2.0)), 0.0);
}

#[test]
fn only_a_silent_preview_has_the_symbol_with_a_slash() {
    assert_eq!(symbol(0.0), "speaker.slash.fill");
    assert_eq!(symbol(0.01), "speaker.wave.3.fill");
    assert_eq!(symbol(1.0), "speaker.wave.3.fill");
}
