//! A sound file put in `ignore/`.

use super::tests::{cover_size, options, picture_in};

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
