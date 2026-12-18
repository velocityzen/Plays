//! Files put in `ignore/`.

use super::tests::showing;
use crate::media::player::Player;
use crate::media::source::Source;
use crate::media::tests::options;
use crate::time::Seconds;

/// The frame of a 29.97 fps video at `seconds`: the last to start by then.
fn frame_at(seconds: f64) -> impl Fn(f64) -> bool {
    let frame = 1001.0 / 30000.0;
    move |pts| pts <= seconds + 0.001 && pts > seconds - frame
}

/// A paused player sought between the keyframes of FFmpeg's MPEG-TS
/// sample, which FFmpeg seeks by its packets' times alone, landing on
/// any packet before the time asked for, shows the frame at each time,
/// near its end too, its clock saying so.
#[test]
fn a_player_sought_between_an_mpeg_ts_files_keyframes_shows_the_frame_at_each_time() {
    let Some(path) = crate::testing::sample("scte20.ts") else {
        return;
    };
    let mut player = Player::open(Source::File(path), None, options(false, false));
    assert_eq!(showing(&mut player, |pts| pts == 0.0).0, 0.0);
    // Its keyframes are 1.5015 s apart.
    for seconds in [1.0, 2.0, 3.0, 4.0, 5.0, 1.49, 6.0, 6.5, 2.9] {
        player.seek(Seconds(seconds));
        let (picture, clock) = showing(&mut player, frame_at(seconds));
        assert!(
            frame_at(seconds)(picture) && (clock - seconds).abs() < 0.05,
            "sought to {seconds} s: {picture} s shown at {clock} s"
        );
    }
}
