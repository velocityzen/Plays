use super::*;

fn shown(pictures: &[(f64, Option<usize>)]) -> Vec<Shown> {
    pictures
        .iter()
        .map(|&(time, frame)| Shown { time, frame })
        .collect()
}

fn posted(steps: &[(f64, Step)]) -> Vec<Posted> {
    steps
        .iter()
        .map(|&(time, step)| Posted { time, step })
        .collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn changes_are_new_frames_and_unmatched_pictures_change_nothing() {
    let shown = shown(&[
        (0.0, Some(1)),
        (0.1, Some(1)),
        (0.2, None),
        (0.3, Some(1)),
        (0.4, Some(5)),
        (0.5, None),
        (0.6, Some(6)),
    ]);
    assert_eq!(changes(&shown), [(0.4, 5), (0.6, 6)]);
    assert_eq!(changes(&[]), []);
}

#[test]
fn a_click_is_timed_to_its_first_and_last_change() {
    let mut keyframes = vec![false; 200];
    keyframes[0] = true;
    keyframes[48] = true;
    let shown = shown(&[
        (0.5, Some(10)),
        (1.1, Some(50)),
        (1.2, Some(52)),
        (1.3, Some(52)),
    ]);
    let posted = posted(&[(1.0, Step::Click), (3.0, Step::End)]);
    let clicks = clicks(&shown, &posted, &keyframes);
    assert_eq!(clicks.clicks, 1);
    assert_eq!(clicks.missed, 0);
    assert!(close(clicks.first_ms[0], 100.0));
    assert!(close(clicks.final_ms[0], 200.0));
    assert_eq!(clicks.depth, [4]);
}

#[test]
fn a_click_nothing_changes_after_is_missed() {
    let shown = shown(&[(0.5, Some(10)), (1.1, Some(50))]);
    let posted = posted(&[(1.0, Step::Click), (2.6, Step::Click), (4.0, Step::End)]);
    let clicks = clicks(&shown, &posted, &[true; 100]);
    assert_eq!(clicks.clicks, 2);
    assert_eq!(clicks.missed, 1);
    assert_eq!(clicks.final_ms.len(), 1);
}

#[test]
fn a_click_only_pictures_matching_nothing_follow_isnt_missed() {
    let shown = shown(&[(0.5, Some(10)), (1.2, None), (1.3, None), (2.7, Some(80))]);
    let posted = posted(&[(1.0, Step::Click), (2.6, Step::Click), (4.0, Step::End)]);
    let clicks = clicks(&shown, &posted, &[true; 100]);
    assert_eq!(clicks.unmatched, 1);
    assert_eq!(clicks.missed, 0);
    assert_eq!(clicks.final_ms.len(), 1);
}

#[test]
fn a_change_just_before_the_next_click_counts_for_neither() {
    let shown = shown(&[(0.5, Some(10)), (1.2, Some(50)), (2.5, Some(80))]);
    let posted = posted(&[(1.0, Step::Click), (2.6, Step::Click), (4.0, Step::End)]);
    let clicks = clicks(&shown, &posted, &[true; 100]);
    assert_eq!(clicks.final_ms.len(), 1);
    assert!(close(clicks.final_ms[0], 200.0));
    assert_eq!(clicks.missed, 1);
}

#[test]
fn a_drag_counts_positions_while_it_moves() {
    let shown = shown(&[
        (-0.5, Some(0)),
        (0.1, Some(10)),
        // Too near the last to tell apart.
        (0.2, Some(11)),
        (0.5, Some(30)),
        // Resting.
        (1.2, Some(40)),
        (1.6, Some(60)),
        (2.5, Some(70)),
    ]);
    let posted = posted(&[
        (0.0, Step::Press),
        (1.0, Step::Rest),
        (1.5, Step::Move),
        (2.0, Step::Release),
        (4.0, Step::End),
    ]);
    let drag = drag(&shown, &posted);
    assert!(close(drag.positions_per_second, 2.0));
    assert!(close(drag.longest_freeze_ms, 500.0));
    assert_eq!(drag.settle_ms.len(), 1);
    assert!(close(drag.settle_ms[0], 500.0));
}

#[test]
fn each_release_settles_before_the_next_press() {
    let shown = shown(&[
        (0.0, Some(0)),
        (0.5, Some(20)),
        (1.3, Some(30)),
        (2.4, Some(50)),
        (3.1, Some(70)),
    ]);
    let posted = posted(&[
        (0.1, Step::Press),
        (1.0, Step::Release),
        (2.0, Step::Press),
        (3.0, Step::Release),
        (5.0, Step::End),
    ]);
    let drag = drag(&shown, &posted);
    assert_eq!(drag.settle_ms.len(), 2);
    assert!(close(drag.settle_ms[0], 300.0));
    assert!(close(drag.settle_ms[1], 100.0));
}

#[test]
fn a_drag_the_picture_never_follows_is_frozen_throughout() {
    let shown = shown(&[(0.0, Some(3)), (3.0, Some(3))]);
    let posted = posted(&[(0.0, Step::Press), (2.0, Step::Release), (4.0, Step::End)]);
    let drag = drag(&shown, &posted);
    assert_eq!(drag.positions_per_second, 0.0);
    assert!(close(drag.longest_freeze_ms, 2000.0));
    assert_eq!(drag.settle_ms, [0.0]);
}

#[test]
fn no_drag_moves_nothing() {
    let drag = drag(&shown(&[(0.0, Some(1))]), &[]);
    assert_eq!(drag, Drag::default());
}

#[test]
fn a_key_held_is_timed_from_its_press() {
    let times: Vec<f64> = (0..200).map(|frame| f64::from(frame) / 10.0).collect();
    let shown = shown(&[
        (-0.1, Some(0)),
        (0.05, Some(10)),
        (0.3, Some(20)),
        (1.0, Some(30)),
        (4.2, Some(40)),
    ]);
    let posted = posted(&[
        (0.0, Step::KeyDown),
        (0.25, Step::KeyRepeat),
        (4.0, Step::KeyUp),
        (6.5, Step::End),
    ]);
    let hold = hold(&shown, &posted, &times);
    assert!(close(hold.updates_per_second, 0.75));
    assert!(close(hold.first_response_ms.unwrap(), 50.0));
    assert!(close(hold.longest_freeze_ms, 3000.0));
    assert!(close(hold.settle_ms, 200.0));
    assert!(close(hold.advanced_seconds.unwrap(), 4.0));
}

#[test]
fn a_key_held_to_no_effect_never_responds() {
    let shown = shown(&[(-0.1, Some(7)), (3.0, Some(7))]);
    let posted = posted(&[
        (0.0, Step::KeyDown),
        (0.25, Step::KeyRepeat),
        (4.0, Step::KeyUp),
        (6.5, Step::End),
    ]);
    let hold = hold(&shown, &posted, &[0.0; 10]);
    assert_eq!(hold.updates_per_second, 0.0);
    assert_eq!(hold.first_response_ms, None);
    assert!(close(hold.longest_freeze_ms, 3750.0));
    assert_eq!(hold.settle_ms, 0.0);
    assert_eq!(hold.advanced_seconds, Some(0.0));
}

#[test]
fn no_key_pressed_measures_nothing() {
    let hold = hold(
        &shown(&[(0.0, Some(1))]),
        &posted(&[(1.0, Step::End)]),
        &[0.0],
    );
    assert_eq!(hold, Hold::default());
}

#[test]
fn what_matched_is_a_share_of_what_showed() {
    let shown = shown(&[(0.0, Some(1)), (0.1, None), (0.2, Some(2)), (0.3, None)]);
    assert_eq!(matched_share(&shown), Some(0.5));
    assert_eq!(matched_share(&[]), None);
}

#[test]
fn a_frame_before_any_keyframe_counts_from_the_first() {
    assert_eq!(depth(&[false, false, true, false], 1), 1);
    assert_eq!(depth(&[true, false, true, false], 3), 1);
    assert_eq!(depth(&[true, false], 9), 9);
}
