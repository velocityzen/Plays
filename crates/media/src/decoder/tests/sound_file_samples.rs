//! Sound files added on Apple's HLS stream in `ignore/`.

use crate::added;
use crate::audio::Mixer;
use crate::picking::Wanted;
use crate::testing::{defined_hls, ignored};
use crate::tracks::TrackKind;

use super::tests::{opened, plays_audio, sounds_from};

/// The sound of an HLS playlist on disk, added to a video, plays with it,
/// Plays reading the playlist as it plays one: Apple's sound beside its
/// picture, which starts as late in its timestamps.
#[test]
fn an_hls_playlists_sound_plays_with_a_video() {
    let Some(defined) = defined_hls("sound file apple", "a1", "main") else {
        return;
    };
    let Some(picture) = ignored("hls/apple-bipbop-fmp4/v2/prog_index.m3u8") else {
        return;
    };
    let mixer = Mixer::detached(48_000);
    let mut player = opened(&picture, Wanted::default(), &mixer);
    let tracks = added::tracks(&defined, TrackKind::Audio, None).unwrap();
    let index = player.add_tracks(tracks, TrackKind::Audio).unwrap();
    player.select_track(TrackKind::Audio, Some(index));
    plays_audio(&mut player, index);
    assert!(sounds_from(&mut player, &mixer, 11.0), "it's heard");
}
