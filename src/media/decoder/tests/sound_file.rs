use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::media::added::{self, Added, AddedKind};
use crate::media::audio::Mixer;
use crate::media::decoder::captions::tests::captioned;
use crate::media::picking::{Picked, Wanted};
use crate::media::player::Player;
use crate::media::source::Source;
use crate::media::tests::{mix, mix_until, options, subtitles_at, wait_until};
use crate::media::tracks::TrackKind;
use crate::testing::fixture;

/// The player of `path` wanting `wanted`, mixed into `mixer`, once its
/// picture shows.
fn opened(path: &Path, wanted: Wanted, mixer: &Arc<Mixer>) -> Player {
    let mut player = Player::open(
        Source::File(path.to_owned()),
        Some(mixer.clone()),
        crate::media::player::PlayerOptions {
            wanted,
            ..options(false, false)
        },
    );
    assert!(wait_until(Duration::from_secs(5), || {
        player.tick();
        player.frame_pts().is_some()
    }));
    player
}

/// Play `player` from `time`, once its picture's there.
fn played_from(player: &mut Player, time: f64) {
    player.seek(time);
    let landed = wait_until(Duration::from_secs(5), || {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (pts - time).abs() < 0.045)
    });
    assert!(landed, "seek to {time} landed on {:?}", player.frame_pts());
    player.play();
}

/// The sound heard playing from `time`, of a fifth of a second at most,
/// in frames, in as long as 40 buffers take to mix: for where none is,
/// which a wait for some would sit out to its end.
fn heard_from(player: &mut Player, mixer: &Mixer, time: f64) -> usize {
    played_from(player, time);
    let heard = mix(player, mixer, 40, 9600);
    player.pause();
    heard
}

/// Whether a tenth of a second of sound is heard playing from `time`, as
/// late as a busy machine decodes it.
fn sounds_from(player: &mut Player, mixer: &Mixer, time: f64) -> bool {
    played_from(player, time);
    let heard = mix_until(player, mixer, 4800);
    player.pause();
    heard >= 4800
}

/// The audio track `player` plays once it's said to, `index`.
fn plays_audio(player: &mut Player, index: usize) -> bool {
    wait_until(Duration::from_secs(5), || {
        player.tick();
        player
            .info()
            .is_some_and(|info| info.audio_track == Some(index) && info.has_audio)
    })
}

#[test]
fn a_files_sound_plays_with_a_video_without_its_own_on_its_timeline() {
    let mixer = Mixer::detached(48_000);
    let mut player = opened(&fixture("clip-one-key.mp4"), Wanted::default(), &mixer);
    assert!(!player.info().unwrap().has_audio);

    let tone = fixture("tone.m4a");
    let tracks = added::tracks(&tone, TrackKind::Audio, None).unwrap();
    let index = player.add_tracks(tracks, TrackKind::Audio).unwrap();
    assert_eq!(index, 1, "after the video's own");
    player.select_track(TrackKind::Audio, Some(index));
    assert!(plays_audio(&mut player, index));
    let info = player.info().unwrap();
    assert_eq!(info.audio_codec.as_deref(), Some("aac"));
    assert_eq!(
        info.tracks(TrackKind::Audio)
            .map(|track| track.label(1))
            .collect::<Vec<_>>(),
        ["tone.m4a"]
    );

    player.play();
    assert!(mix_until(&mut player, &mixer, 4800) >= 4800, "it's heard");
    // Its second is the video's first: past it, nothing; back in it, from
    // there, as the video seeks; whichever way it seeks.
    assert_eq!(heard_from(&mut player, &mixer, 2.5), 0, "past its end");
    assert!(sounds_from(&mut player, &mixer, 0.5), "in it again");
    assert_eq!(heard_from(&mut player, &mixer, 4.0), 0, "past its end");
    assert!(sounds_from(&mut player, &mixer, 0.2), "in it again");
    // Half of its last tenth waited for, then the rest listened for.
    played_from(&mut player, 0.9);
    let last = mix_until(&mut player, &mixer, 2400) + mix(&mut player, &mixer, 40, 9600);
    player.pause();
    assert!((2400..7200).contains(&last), "its last tenth: {last}");

    // Skipped back to the keyframe before where it was asked to: from
    // there, its only one, at the start.
    assert_eq!(heard_from(&mut player, &mixer, 4.0), 0, "past its end");
    player.seek_by(-1.0);
    let landed = wait_until(Duration::from_secs(5), || {
        player.tick();
        player.frame_pts().is_some_and(|pts| pts < 0.045)
    });
    assert!(landed, "landed on {:?}", player.frame_pts());
    player.play();
    assert!(
        mix_until(&mut player, &mixer, 4800) >= 4800,
        "from its start"
    );
}

#[test]
fn a_videos_own_sound_plays_again_picked_after_a_files() {
    let mixer = Mixer::detached(48_000);
    let mut player = opened(&fixture("clip.mp4"), Wanted::default(), &mixer);
    let own = player.info().unwrap().audio_track.unwrap();
    let tracks = added::tracks(&fixture("tone.m4a"), TrackKind::Audio, None).unwrap();
    let index = player.add_tracks(tracks, TrackKind::Audio).unwrap();
    assert_ne!(index, own);

    // Its own plays two seconds; the file's one.
    assert!(sounds_from(&mut player, &mixer, 1.4), "its own");
    player.select_track(TrackKind::Audio, Some(index));
    assert!(plays_audio(&mut player, index));
    assert_eq!(heard_from(&mut player, &mixer, 1.4), 0, "the file's");
    player.select_track(TrackKind::Audio, Some(own));
    assert!(plays_audio(&mut player, own));
    assert!(sounds_from(&mut player, &mixer, 1.4), "its own again");
}

#[test]
fn a_files_sound_wanted_as_it_opens_plays() {
    let mixer = Mixer::detached(48_000);
    let wanted = Wanted {
        picked: Picked {
            audio: Some(1),
            ..Picked::default()
        },
        added: vec![Added {
            path: fixture("tone.m4a"),
            kind: AddedKind::Audio,
        }],
        ..Wanted::default()
    };
    let mut player = opened(&fixture("clip-one-key.mp4"), wanted, &mixer);
    assert!(plays_audio(&mut player, 1));
    assert!(sounds_from(&mut player, &mixer, 0.2));
    assert_eq!(heard_from(&mut player, &mixer, 2.0), 0, "past its end");
}

#[test]
fn files_added_and_captions_found_are_each_numbered_a_track_of_their_own() {
    // Subtitles from another folder added as it opens, before the captions
    // its pictures carry are found.
    let folder = crate::files::test_folder("added-and-captions");
    fs::create_dir_all(&folder).unwrap();
    let other = folder.join("other.srt");
    fs::copy(fixture("clip.srt"), &other).unwrap();
    let wanted = Wanted {
        added: vec![Added {
            path: other.clone(),
            kind: AddedKind::Subtitles,
        }],
        ..Wanted::default()
    };
    let mixer = Mixer::detached(48_000);
    let mut player = opened(&captioned(), wanted, &mixer);
    let found = wait_until(Duration::from_secs(5), || {
        player.tick();
        player.info().unwrap().tracks(TrackKind::Subtitle).count() == 3
    });
    assert!(found, "the file's, 608's and 708's");
    // Then sound added after them.
    let tracks = added::tracks(&fixture("tone.m4a"), TrackKind::Audio, None).unwrap();
    let sound = player.add_tracks(tracks, TrackKind::Audio).unwrap();

    let info = player.info().unwrap();
    let mut indices: Vec<_> = info.tracks.iter().map(|track| track.index).collect();
    assert!(indices.contains(&sound));
    let count = indices.len();
    indices.sort_unstable();
    indices.dedup();
    assert_eq!(indices.len(), count, "{:?}", info.tracks);

    let file = info
        .tracks(TrackKind::Subtitle)
        .find(|track| track.file.as_ref().is_some_and(|file| file.path == other))
        .unwrap()
        .index;
    player.select_track(TrackKind::Subtitle, Some(file));
    assert_eq!(subtitles_at(&mut player, 0.5, &["First"]), ["First"]);
}
