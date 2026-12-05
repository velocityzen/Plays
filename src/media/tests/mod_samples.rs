//! Files put in `ignore/`.

use std::time::Duration;

use super::picture::Picture;
use super::player::PlayerOptions;
use super::still;
use super::tests::{cover_size, options, picture_in, wait_until};

use super::audio::Mixer;
use super::player::Player;
use super::source::Source;

#[test]
fn sound_shows_a_cover_ffmpeg_passes_over_in_its_tags_before_the_one_beside_it() {
    // Its JPEG, 500 by 500, tagged as of type 0, which FFmpeg passes over.
    let Some(tagged) = crate::testing::ignored("01 Рэп больше не кал.m4a") else {
        return;
    };
    let beside = picture_in("cover-tag", "cover.png", "64x48");
    let path = beside.with_file_name("song.m4a");
    std::fs::copy(tagged, &path).unwrap();
    let mut player = Player::open(
        Source::File(path),
        Some(Mixer::detached(48_000)),
        options(false, false),
    );
    assert_eq!(cover_size(&mut player), Some((500, 500)));
}

#[test]
fn prores_4444s_alpha_is_kept_in_the_frame_shown_and_its_screenshot() {
    // FFmpeg's sample: a 4444 frame mostly clear, partly opaque.
    let Some(path) = crate::testing::ignored("prores/prores4444_with_transparency.mov") else {
        return;
    };
    let clear_and_opaque = |alpha: &[u16]| {
        alpha.contains(&0)
            && alpha.contains(&u16::MAX)
            && alpha.iter().any(|&a| a > 0 && a < u16::MAX)
    };
    // Decoded on the CPU, and where it can be on the GPU, which keeps
    // Y'CbCr surfaces without alpha.
    for hardware_decoding in [false, true] {
        let source = Source::File(path.clone());
        let mut player = Player::open(
            source.clone(),
            None,
            PlayerOptions {
                hardware_decoding,
                ..options(false, false)
            },
        );
        assert!(wait_until(Duration::from_secs(10), || {
            player.tick();
            player.frame().is_some()
        }));
        let info = player.info().unwrap();
        assert!(info.alpha, "said, hardware {hardware_decoding}");
        let frame = player.frame().unwrap();
        assert!(matches!(frame, Picture::Image(_)), "in memory, with alpha");
        let shown = still::shown(&frame, false).unwrap();
        assert!(
            shown.alpha.as_deref().is_some_and(clear_and_opaque),
            "shown, hardware {hardware_decoding}"
        );
        let timestamp = player.frame_timestamp().unwrap();
        let shot = still::grab(&source, None, info.video_track.unwrap(), timestamp, false).unwrap();
        assert!(shot.alpha.as_deref().is_some_and(clear_and_opaque));
        assert_eq!((shot.width, shot.height), (shown.width, shown.height));
    }
    // ProRes 422 has none.
    let Some(path) = crate::testing::ignored("prores/Sequence_1-Apple_ProRes_422.mov") else {
        return;
    };
    let source = Source::File(path);
    let mut player = Player::open(source.clone(), None, options(false, false));
    assert!(wait_until(Duration::from_secs(10), || {
        player.tick();
        player.frame().is_some()
    }));
    let info = player.info().unwrap();
    assert!(!info.alpha);
    let timestamp = player.frame_timestamp().unwrap();
    let shot = still::grab(&source, None, info.video_track.unwrap(), timestamp, false).unwrap();
    assert_eq!(shot.alpha, None);
}
