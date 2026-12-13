//! Tests that time decoding and playing against the clock. A virtual
//! machine, as a CI runner's, is too slow or too loaded for them, so CI
//! leaves them out with the rest of the `hardware` tests.

use super::*;

#[test]
fn played_after_resting_it_plays_on_from_the_frame_shown_its_sound_in_step() {
    let mixer = Mixer::detached(48_000);
    let (mut player, at) = resting_at("clip.mp4", &mixer, Duration::from_secs(60), 0.5);
    assert_eq!(at, 12);
    assert_eq!(frame_number(&player), Some(at), "the frame shown stays");
    let from = player.position();

    let started = Instant::now();
    player.play();
    let (shown, gap) = play_for(&mut player, &mixer, 1.0);
    let number = |pts: &f64| (pts * 25.0).round() as i64;
    assert_eq!(
        shown.first().map(number),
        Some(at),
        "on from the frame shown"
    );
    // Every frame in turn, none passed over as it woke.
    let numbers: Vec<i64> = shown.iter().map(number).collect();
    assert!(
        numbers.windows(2).all(|two| two[1] == two[0] + 1),
        "{numbers:?}"
    );
    assert!(numbers.len() >= 20, "{numbers:?}");
    assert!(!player.shared.is_resting());
    // The clock moves with the sound, heard on without a gap, and the
    // picture with it.
    assert!(gap < 480, "a gap of {gap} frames in its sound");
    let moved = player.position() - from;
    let played = started.elapsed().as_secs_f64();
    assert!(
        (played - 0.25..=played).contains(&moved),
        "{moved} s on in {played} s"
    );
    let shown = player.frame_pts().unwrap();
    assert!(
        (player.position() - shown).abs() < 0.1,
        "{shown} at {}",
        player.position()
    );
}

#[test]
fn a_drag_faster_than_frames_decode_shows_frames_on_its_way_each_where_it_was_then() {
    let fixture = crate::testing::fixture("clip-one-key.mp4");
    let mut player = Player::open(Source::File(fixture.clone()), None, options(false, false));
    assert_eq!(shown_till_landed(&mut player), [0]);
    // Decoded at 125 frames a second, dragged on at 250, ahead of where
    // it decodes but not far, as a hand moves it.
    player.slow_decoding(Duration::from_millis(8));
    let (mut asked, mut shown) = (Vec::new(), vec![0]);
    for frame in (5..=145).step_by(2) {
        player.scrub(mid(frame));
        asked.push(frame);
        note_shown(&mut player, Duration::from_millis(8), &mut shown, &asked);
    }
    shown_till(&mut player, 145, &mut shown, &asked);
    assert!(shown.is_sorted(), "{shown:?}");
    assert!(shown.len() >= 5, "only {shown:?} on its way");
    let_go_at(&mut player, &fixture, 145);
}

#[test]
fn played_at_4x_faster_than_it_decodes_the_picture_keeps_up_going_on_from_a_keyframe() {
    // 2 s at 25 fps, its keyframes at 0 and 1 s, frames 0 and 25, decoded
    // at 50 frames a second, half as fast as 4× shows them: played from
    // the start, none decoded paused around it beforehand.
    let fixture = crate::testing::fixture("clip.mp4");
    let mut player = Player::open(Source::File(fixture), None, options(true, false));
    player.slow_decoding(Duration::from_millis(20));
    player.set_speed(4.0);
    let shown = shown_playing(&mut player, |frame| frame >= 30);
    let frames: Vec<i64> = shown.iter().map(|&(frame, _)| frame).collect();
    assert!(frames.is_sorted(), "{shown:?}");
    // The frames before the keyframe due as they decode are passed over,
    // and it shows a little after it's due, not far behind.
    let at = shown.iter().find(|&&(frame, _)| frame == 25);
    assert!(at.is_some_and(|&(_, clock)| clock < 1.5), "{shown:?}");
    let before = frames
        .iter()
        .filter(|&&frame| (1..25).contains(&frame))
        .count();
    assert!(before < 20, "{shown:?}");
}
