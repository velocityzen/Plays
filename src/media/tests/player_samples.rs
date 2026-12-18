//! Files put in `ignore/`.

use super::Player;
use super::tests::{prefetching, ticked_till};
use crate::media::frame_cache::CACHE_BYTES;
use crate::media::player::PlayerOptions;
use crate::media::source::Source;
use crate::media::tests::stepped_options;
use crate::testing::{changed_since, changes};
use crate::time::Seconds;

/// Where the frame `player` shows starts, once it has what it waits for
/// and no seek is on its way, or it failed: however long its threads
/// take, with no deadline.
fn landed(player: &mut Player) -> Option<f64> {
    loop {
        let seen = changes();
        player.tick();
        let landed = !player.is_buffering() && player.seeking_to().is_none();
        if landed || player.error().is_some() {
            break;
        }
        changed_since(seen);
    }
    assert_eq!(player.error(), None);
    player.frame_pts()
}

/// Paused, a seek to the end of the file `name` put in `ignore/`, past
/// it, and between where its last frame starts, at `last`, and its end
/// shows that frame, the time where it went.
fn seeks_to_its_end_show_its_last_frame(name: &str, last: f64) {
    let Some(path) = crate::testing::ignored(name) else {
        return;
    };
    let (options, _) = stepped_options(false, false);
    let mut player = Player::open(Source::File(path), None, options);
    landed(&mut player);
    let end = player.duration().unwrap();
    assert!(last < end, "{last} {end}");
    for to in [end, (last + end) / 2.0, end + 1.0] {
        player.seek(Seconds(end - 1.0));
        let before = landed(&mut player);
        assert!(before.is_some_and(|pts| pts < last - 0.5), "{before:?}");
        player.seek(Seconds(to));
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

#[test]
fn frames_of_4k_video_kept_take_no_more_than_the_bound() {
    let Some(path) = crate::testing::ignored("4K60p.mov") else {
        return;
    };
    let options = PlayerOptions {
        hardware_decoding: true,
        ..prefetching()
    };
    let mut player = Player::open(Source::File(path), None, options);
    player.seek(Seconds(10.0));
    landed(&mut player);
    // Full, of those nearest the playhead.
    let nearest = [10.0 - 1.0 / 60.0, 10.0, 10.0 + 1.0 / 60.0];
    ticked_till(&mut player, |player| {
        let (cache, made) = (player.shared.joined(), player.made());
        let (used, kept) = (cache.used(), cache.len());
        let full = kept > 0 && used + used / kept > CACHE_BYTES;
        full && nearest.iter().all(|&time| cache.has(made, time))
    });
    let cache = player.shared.joined();
    let (used, kept) = (cache.used(), cache.len());
    assert!(used <= CACHE_BYTES, "{used} bytes in {kept} frames");
}
