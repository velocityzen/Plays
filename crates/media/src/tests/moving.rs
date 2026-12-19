use super::*;

/// Where what's on its way goes, with no seek, from the start, in media
/// as long as any.
fn going_to(moving: &Moving) -> Option<f64> {
    moving.seeking_to(false, 0.0, |to| to)
}

#[test]
fn a_step_with_nothing_on_its_way_steps_on_till_its_frame_shows() {
    let mut moving = Moving::default();
    assert!(moving.is_still());
    assert_eq!(moving.step(1.0, false, true), Go::StepOn(1.0));
    assert_eq!(moving.stepping_to(), Some(1.0));
    assert!(moving.waits(false) && moving.moves_on() && !moving.is_still());
    assert_eq!(going_to(&moving), Some(1.0));
    moving.stepped();
    assert_eq!(moving.stepping_to(), None);
    assert!(moving.is_still() && !moving.moves_on() && !moving.waits(false));
}

#[test]
fn a_step_where_it_cant_step_on_seeks() {
    let mut moving = Moving::default();
    assert_eq!(moving.step(1.0, false, false), Go::Seek(1.0));
    assert_eq!(moving.stepping_to(), None);
    assert!(moving.is_still());
}

#[test]
fn a_step_from_a_scrub_seeks_where_it_could_step_on() {
    let mut moving = Moving::default();
    moving.sought(true);
    assert!(moving.is_scrubbing() && moving.moves_on());
    assert_eq!(moving.step(1.0, false, true), Go::Seek(1.0));
    assert_eq!(moving.stepping_to(), None);
    // The seek is no scrub.
    moving.sought(false);
    assert!(!moving.is_scrubbing() && moving.is_still());
}

#[test]
fn a_step_while_a_seek_is_on_its_way_waits_till_a_tick_after_that_lands() {
    let mut moving = Moving::default();
    assert_eq!(moving.step(2.0, true, true), Go::Stay);
    assert_eq!(moving.next_step(), Some(2.0));
    assert_eq!(moving.seeking_to(true, 0.5, |to| to), Some(2.0));
    // Waited on as the tick began, or a seek still on its way.
    assert_eq!(moving.due(true, false, true), None);
    assert_eq!(moving.due(false, true, true), None);
    assert_eq!(moving.next_step(), Some(2.0));
    assert_eq!(moving.due(false, false, true), Some(Go::StepOn(2.0)));
    assert_eq!(moving.stepping_to(), Some(2.0));
    assert_eq!(moving.due(false, false, false), None);
}

#[test]
fn a_step_while_one_steps_on_waits_for_its_frame() {
    let mut moving = Moving::default();
    moving.step(1.0, false, true);
    assert_eq!(moving.step(1.04, false, true), Go::Stay);
    assert_eq!(moving.due(false, false, true), None);
    moving.stepped();
    assert_eq!(moving.due(false, false, true), Some(Go::StepOn(1.04)));
}

#[test]
fn skips_pressed_while_a_step_waits_add_up_and_go_on_from_it_once_it_lands() {
    let mut moving = Moving::default();
    assert_eq!(moving.step(2.0, true, true), Go::Stay);
    assert_eq!(moving.skip(0.5, true), Go::Stay);
    // The step waiting is on its way, the seek before it landed or not.
    assert_eq!(moving.skip(0.25, false), Go::Stay);
    assert!(moving.skips_wait());
    assert_eq!(going_to(&moving), Some(2.75));
    // The step seeks; the skips wait for that seek to land.
    assert_eq!(moving.due(false, false, false), Some(Go::Seek(2.0)));
    assert!(moving.skips_wait());
    assert_eq!(moving.due(false, true, false), None);
    assert_eq!(moving.due(false, false, false), Some(Go::Skip(0.75)));
    assert!(moving.is_still() && !moving.skips_wait());
    assert_eq!(moving.due(false, false, false), None);
}

#[test]
fn skips_go_no_further_than_the_media_holds() {
    let mut moving = Moving::default();
    moving.skip(30.0, true);
    moving.skip(30.0, true);
    assert_eq!(moving.seeking_to(true, 5.0, |to| to.min(40.0)), Some(40.0));
    assert_eq!(moving.seeking_to(false, 5.0, |to| to.min(40.0)), Some(40.0));
}

#[test]
fn a_step_lets_go_of_the_skips_waiting_as_it_steps_from_where_they_go() {
    let mut moving = Moving::default();
    assert_eq!(moving.skip(0.5, true), Go::Stay);
    assert_eq!(moving.step(1.54, true, true), Go::Stay);
    assert!(!moving.skips_wait());
    assert_eq!(going_to(&moving), Some(1.54));
}

#[test]
fn skips_that_add_up_to_nothing_stay_where_they_land() {
    let mut moving = Moving::default();
    moving.skip(0.5, true);
    moving.skip(-0.5, true);
    assert_eq!(moving.due(false, false, false), Some(Go::Stay));
    assert!(moving.is_still());
    assert_eq!(moving.due(false, false, false), None);
}

#[test]
fn a_skip_with_nothing_on_its_way_goes_at_once_however_short() {
    let mut moving = Moving::default();
    assert_eq!(moving.skip(0.5, false), Go::Skip(0.5));
    assert_eq!(moving.skip(0.0, false), Go::Skip(0.0));
    assert!(moving.is_still());
}

#[test]
fn a_seek_lets_go_of_what_waits_and_of_a_step_on_but_not_of_a_scrub() {
    let mut moving = Moving::default();
    moving.step(1.0, false, true);
    moving.step(1.04, false, true);
    moving.skip(0.5, false);
    moving.let_go();
    assert!(moving.is_still());
    assert_eq!(moving.seeking_to(false, 3.0, |to| to), None);

    moving.sought(true);
    moving.step(1.0, true, true);
    moving.let_go();
    // A live stream that can't seek there sends none: it scrubs still.
    assert!(moving.is_scrubbing() && moving.next_step().is_none());
}

#[test]
fn playing_lets_go_of_a_step_on_and_not_of_what_waits() {
    let mut moving = Moving::default();
    moving.step(1.0, false, true);
    moving.step(1.04, false, true);
    moving.skip(0.5, false);
    moving.play();
    assert_eq!(moving.stepping_to(), None);
    assert_eq!(moving.next_step(), Some(1.04));
    assert!(moving.skips_wait());
}

#[test]
fn catching_up_live_lets_go_of_the_step_waiting_alone() {
    let mut moving = Moving::default();
    moving.step(1.0, true, true);
    moving.skip(0.5, true);
    moving.caught_up();
    assert_eq!(moving.next_step(), None);
    assert!(moving.skips_wait());
}
