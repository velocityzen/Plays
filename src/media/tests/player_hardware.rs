//! Tests that time decoding and playing against the clock. A virtual
//! machine, as a CI runner's, is too slow or too loaded for them, so CI
//! leaves them out with the rest of the `hardware` tests.

use super::*;
use crate::media::tests::options;

/// The frames `player` shows, by number, playing on the system's clock
/// till it's played out or `till` says to stop, each with where its clock
/// was as it showed: ticked every 2 ms, 10,000 times at most.
fn shown_playing_in_real_time(player: &mut Player, till: impl Fn(i64) -> bool) -> Vec<(i64, f64)> {
    let mut shown: Vec<(i64, f64)> = Vec::new();
    for _ in 0..10_000 {
        player.tick();
        if let Some(frame) = frame_number(player)
            && shown.last().is_none_or(|&(last, _)| last != frame)
        {
            shown.push((frame, player.position()));
        }
        if player.has_played_out() || shown.last().is_some_and(|&(frame, _)| till(frame)) {
            return shown;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("played on: {shown:?}");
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
    let shown = shown_playing_in_real_time(&mut player, |frame| frame >= 30);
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
