//! Files put in `ignore/`.

use std::time::Duration;

use super::Player;
use crate::media::source::Source;
use crate::media::tests::{options, wait_until};

/// Where the frame `player` shows starts, once it has what it waits for
/// and no seek is on its way.
fn landed(player: &mut Player) -> Option<f64> {
    let landed = wait_until(Duration::from_secs(30), || {
        player.tick();
        !player.is_buffering() && player.seeking_to().is_none()
    });
    assert!(landed, "{:?}", player.error());
    player.frame_pts()
}

/// Paused, a seek to the end of the file `name` put in `ignore/`, past
/// it, and between where its last frame starts, at `last`, and its end
/// shows that frame, the time where it went.
fn seeks_to_its_end_show_its_last_frame(name: &str, last: f64) {
    let Some(path) = crate::testing::ignored(name) else {
        return;
    };
    let mut player = Player::open(Source::File(path), None, options(false, false));
    landed(&mut player);
    let end = player.duration().unwrap();
    assert!(last < end, "{last} {end}");
    for to in [end, (last + end) / 2.0, end + 1.0] {
        player.seek(end - 1.0);
        let before = landed(&mut player);
        assert!(before.is_some_and(|pts| pts < last - 0.5), "{before:?}");
        player.seek(to);
        let shown = landed(&mut player);
        assert!(
            shown.is_some_and(|pts| (pts - last).abs() < 1e-3),
            "sought to {to}: {shown:?}"
        );
        assert_eq!(player.position(), to.min(end));
    }
}

#[test]
fn paused_a_seek_to_its_end_shows_its_last_frame_a_b_frame() {
    // HEVC at 24 fps, its last two frames B-frames, from 64.79 and 64.83 s.
    seeks_to_its_end_show_its_last_frame("DVprofile20.mp4", 64.833_333);
}

#[test]
fn paused_a_seek_to_its_end_shows_its_last_frame_its_frame_rate_varying() {
    // An iPhone's HEVC, 59.98 fps on average: most frames 10/600 s long,
    // some 11/600 s.
    seeks_to_its_end_show_its_last_frame("4K60p.mov", 21.641_667);
}
