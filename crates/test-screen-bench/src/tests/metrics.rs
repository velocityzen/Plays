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

fn usage(time: f64, cpu_seconds: f64, energy_joules: f64, footprint: u64, wakeups: u64) -> Usage {
    Usage {
        time,
        cpu_seconds,
        performance_seconds: cpu_seconds / 4.0,
        energy_joules,
        footprint,
        wakeups,
        processes: 1,
    }
}

fn read(read: Read, usage: Usage) -> Sample {
    Sample { read, usage }
}

/// Frames shown from `first`, each `every` seconds apart and `step` frames
/// on from the last, from `from` seconds to `to`.
fn played(first: usize, step: usize, every: f64, from: f64, to: f64) -> Vec<(f64, Option<usize>)> {
    let count = ((to - from) / every).round() as usize;
    (0..=count)
        .map(|index| (from + index as f64 * every, Some(first + index * step)))
        .collect()
}

#[test]
fn playing_each_frame_as_its_due_shows_them_all() {
    // 60 frames a second on a 120 Hz display, 1×, for 2 s.
    let shown = shown(&played(10, 1, 1.0 / 60.0, 0.0, 2.0));
    let samples = [
        read(Read::PlayStart { speed: 1.0 }, usage(0.0, 1.0, 10.0, 0, 0)),
        read(Read::PlayEnd, usage(2.0, 1.5, 12.0, 0, 0)),
    ];
    let playing = playing(&shown, &samples, 60.0, 120.0);
    assert_eq!(playing.len(), 1);
    let played = &playing[0];
    assert!(close(played.speed, 1.0));
    assert!(close(played.seconds, 2.0));
    assert!((played.shown_per_second - 60.0).abs() < 0.6, "{played:?}");
    assert!(close(played.due_per_second, 60.0));
    assert_eq!(played.skipped, 0);
    assert!((played.moved_speed - 1.0).abs() < 0.01, "{played:?}");
    assert!(close(played.jank_per_second, 0.0));
    assert!(close(played.cpu_percent, 25.0));
    assert!(close(played.performance_percent, 25.0));
    assert!(close(played.cpu_watts, 1.0));
}

#[test]
fn frames_passed_over_and_pictures_held_late_are_counted() {
    // 60 frames a second, but frame 13 held for three refreshes and frames
    // 14 and 15 passed over, then on as due.
    let mut pictures = vec![
        (0.0, Some(10)),
        (1.0 / 60.0, Some(11)),
        (2.0 / 60.0, Some(12)),
        (3.0 / 60.0, Some(13)),
    ];
    pictures.push((3.0 / 60.0 + 3.0 / 120.0, Some(16)));
    pictures.extend(played(17, 1, 1.0 / 60.0, 3.0 / 60.0 + 4.0 / 120.0, 1.0));
    let shown = shown(&pictures);
    let samples = [
        read(Read::PlayStart { speed: 1.0 }, usage(0.0, 0.0, 0.0, 0, 0)),
        read(Read::PlayEnd, usage(1.0, 0.0, 0.0, 0, 0)),
    ];
    let played = &playing(&shown, &samples, 60.0, 120.0)[0];
    assert_eq!(played.skipped, 2);
    assert!(close(played.jank_per_second, 1.0), "{played:?}");
}

#[test]
fn faster_than_the_display_shows_every_other_frame_and_skips_none() {
    // 60 frames a second at 4× on a 120 Hz display: two frames a refresh.
    let samples = [
        read(Read::PlayStart { speed: 4.0 }, usage(0.0, 0.0, 0.0, 0, 0)),
        read(Read::PlayEnd, usage(1.0, 0.0, 0.0, 0, 0)),
    ];
    let two = shown(&played(0, 2, 1.0 / 120.0, 0.0, 0.99));
    let played = &playing(&two, &samples, 60.0, 120.0)[0];
    assert!(close(played.due_per_second, 120.0));
    assert!((played.shown_per_second - 120.0).abs() < 1.1, "{played:?}");
    assert_eq!(played.skipped, 0);
    assert!((played.moved_speed - 4.0).abs() < 0.05, "{played:?}");
    assert!(close(played.jank_per_second, 0.0));
    // Three frames a refresh passes one over each time.
    let three = shown(&played_three());
    let played = &playing(&three, &samples, 60.0, 120.0)[0];
    assert_eq!(played.skipped, 119);
}

fn played_three() -> Vec<(f64, Option<usize>)> {
    played(0, 3, 1.0 / 120.0, 0.0, 0.99)
}

#[test]
fn a_picture_that_never_moves_shows_nothing_due() {
    let shown = shown(&[(0.0, Some(5)), (0.5, Some(5)), (1.0, None), (1.9, Some(5))]);
    let samples = [
        read(Read::PlayStart { speed: 2.0 }, usage(0.0, 0.0, 0.0, 0, 0)),
        read(Read::PlayEnd, usage(2.0, 0.0, 0.0, 0, 0)),
    ];
    let played = &playing(&shown, &samples, 30.0, 120.0)[0];
    assert!(close(played.shown_per_second, 0.0));
    assert!(close(played.due_per_second, 60.0));
    assert_eq!(played.skipped, 0);
}

#[test]
fn each_stretch_played_is_measured_on_its_own() {
    let mut pictures = played(0, 1, 1.0 / 30.0, 0.0, 1.0);
    pictures.extend(played(100, 1, 1.0 / 60.0, 2.0, 3.0));
    let shown = shown(&pictures);
    let samples = [
        read(Read::PlayStart { speed: 1.0 }, usage(0.0, 0.0, 0.0, 0, 0)),
        read(Read::PlayEnd, usage(1.0, 0.0, 0.0, 0, 0)),
        read(Read::PlayStart { speed: 2.0 }, usage(2.0, 0.0, 0.0, 0, 0)),
        read(Read::PlayEnd, usage(3.0, 0.0, 0.0, 0, 0)),
    ];
    let playing = playing(&shown, &samples, 30.0, 120.0);
    let speeds: Vec<f64> = playing.iter().map(|played| played.speed).collect();
    assert_eq!(speeds, [1.0, 2.0]);
    // The jump from 30 to 100 between them counts in neither.
    assert!(
        playing.iter().all(|played| played.skipped == 0),
        "{playing:?}"
    );
    assert!((playing[1].shown_per_second - 60.0).abs() < 1.1);
}

#[test]
fn a_stretch_never_ended_or_of_no_time_measures_nothing() {
    let shown = shown(&played(0, 1, 1.0 / 60.0, 0.0, 1.0));
    let unended = [read(
        Read::PlayStart { speed: 1.0 },
        usage(0.0, 0.0, 0.0, 0, 0),
    )];
    assert!(playing(&shown, &unended, 60.0, 120.0).is_empty());
    let instant = [
        read(Read::PlayStart { speed: 1.0 }, usage(0.5, 0.0, 0.0, 0, 0)),
        read(Read::PlayEnd, usage(0.5, 1.0, 1.0, 0, 0)),
    ];
    let played = &playing(&shown, &instant, 60.0, 120.0)[0];
    assert!(close(played.shown_per_second, 0.0) && close(played.cpu_percent, 0.0));
    let unknown_rate = [
        read(Read::PlayStart { speed: 1.0 }, usage(0.0, 0.0, 0.0, 0, 0)),
        read(Read::PlayEnd, usage(1.0, 1.0, 1.0, 0, 0)),
    ];
    let played = &playing(&shown, &unknown_rate, 0.0, 120.0)[0];
    assert!(close(played.shown_per_second, 0.0) && close(played.cpu_watts, 0.0));
    assert!(playing(&shown, &[], 60.0, 120.0).is_empty());
}

#[test]
fn memory_is_each_footprint_read_and_paused_what_was_used_meanwhile() {
    const MIB: u64 = 1024 * 1024;
    let samples = [
        read(Read::Opened, usage(1.5, 0.0, 0.0, 300 * MIB, 0)),
        read(Read::Opened, usage(6.0, 0.0, 0.0, 400 * MIB, 0)),
        read(Read::PauseStart, usage(10.0, 2.0, 0.0, 400 * MIB, 100)),
        read(Read::PauseEnd, usage(20.0, 2.5, 0.0, 250 * MIB, 600)),
        read(Read::Played, usage(21.5, 0.0, 0.0, 410 * MIB, 0)),
        read(Read::Played, usage(26.0, 0.0, 0.0, 420 * MIB, 0)),
        read(Read::Dragged, usage(30.0, 0.0, 0.0, 500 * MIB, 0)),
        read(Read::Dragged, usage(34.5, 0.0, 0.0, 450 * MIB, 0)),
    ];
    let memory = memory(&samples);
    assert_eq!(memory.opened_mib, [300.0, 400.0]);
    assert_eq!(memory.played_mib, [410.0, 420.0]);
    assert_eq!(memory.dragged_mib, [500.0, 450.0]);
    assert_eq!(memory.paused_mib, Some(250.0));
    assert!(close(memory.paused_cpu_percent.unwrap(), 5.0));
    assert!(close(memory.paused_wakeups_per_second.unwrap(), 50.0));
}

#[test]
fn memory_never_read_paused_has_nothing_for_it() {
    let opened = memory(&[read(Read::Opened, usage(1.5, 0.0, 0.0, 1024 * 1024, 0))]);
    assert_eq!(opened.opened_mib, [1.0]);
    assert!(opened.played_mib.is_empty() && opened.dragged_mib.is_empty());
    assert_eq!(opened.paused_mib, None);
    assert_eq!(opened.paused_cpu_percent, None);
    assert_eq!(opened.paused_wakeups_per_second, None);
    // A pause read ending where it started measures no time.
    let instant = [
        read(Read::PauseStart, usage(1.0, 0.0, 0.0, 0, 0)),
        read(Read::PauseEnd, usage(1.0, 1.0, 0.0, 0, 9)),
    ];
    assert_eq!(memory(&instant).paused_wakeups_per_second, None);
    assert_eq!(memory(&[]), Memory::default());
}

#[test]
fn a_picture_falling_behind_moves_slower_than_played() {
    // 4× of 60 frames a second, but a frame a refresh: half the speed.
    let shown = shown(&played(0, 1, 1.0 / 120.0, 0.0, 0.99));
    let samples = [
        read(Read::PlayStart { speed: 4.0 }, usage(0.0, 0.0, 0.0, 0, 0)),
        read(Read::PlayEnd, usage(1.0, 0.0, 0.0, 0, 0)),
    ];
    let played = &playing(&shown, &samples, 60.0, 120.0)[0];
    assert!((played.moved_speed - 2.0).abs() < 0.05, "{played:?}");
    assert_eq!(played.skipped, 0);
}

#[test]
fn a_picture_taken_for_frames_like_it_earlier_in_a_loop_moves_on_still() {
    // A clip that loops every 100 frames: frame 105 taken for 5.
    let mut pictures = played(90, 1, 1.0 / 60.0, 0.0, 0.25);
    pictures.extend(played(5, 1, 1.0 / 60.0, 0.25 + 1.0 / 60.0, 0.99));
    let shown = shown(&pictures);
    let samples = [
        read(Read::PlayStart { speed: 1.0 }, usage(0.0, 0.0, 0.0, 0, 0)),
        read(Read::PlayEnd, usage(1.0, 0.0, 0.0, 0, 0)),
    ];
    let played = &playing(&shown, &samples, 60.0, 120.0)[0];
    assert_eq!(played.skipped, 0);
    assert!((played.moved_speed - 1.0).abs() < 0.05, "{played:?}");
}

#[test]
fn no_cpu_time_has_none_on_performance_cores() {
    let shown = shown(&played(10, 1, 1.0 / 60.0, 0.0, 1.0));
    let mut end = usage(1.0, 1.0, 3.0, 0, 0);
    // A count read off by a little: never more than all of it.
    end.performance_seconds = 9.0;
    let samples = [
        read(Read::PlayStart { speed: 1.0 }, usage(0.0, 1.0, 2.0, 0, 0)),
        read(Read::PlayEnd, end),
    ];
    let played = &playing(&shown, &samples, 60.0, 120.0)[0];
    assert!(close(played.cpu_percent, 0.0));
    assert!(close(played.performance_percent, 0.0));
    let mut end = usage(1.0, 2.0, 3.0, 0, 0);
    end.performance_seconds = 9.0;
    let samples = [
        read(Read::PlayStart { speed: 1.0 }, usage(0.0, 1.0, 2.0, 0, 0)),
        read(Read::PlayEnd, end),
    ];
    let played = &playing(&shown, &samples, 60.0, 120.0)[0];
    assert!(close(played.performance_percent, 100.0), "{played:?}");
}
