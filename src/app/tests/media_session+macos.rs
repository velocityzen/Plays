//! What Now Playing is told.

use std::sync::Arc;
use std::time::Duration;

use airplay::Progress;

use super::*;
use crate::app::media_session::{Beside, Track};
use crate::id::Id;
use crate::testing;

/// Ten seconds into a song of a minute, at `at`.
fn song(at: Instant) -> Showing {
    Showing {
        track: Track {
            block: Id::of(1),
            opening: 0,
        },
        now: airplay::NowPlaying {
            title: "Tone".into(),
            artist: Some("Plays".into()),
            album: None,
            artwork: None,
            playing: true,
            progress: Some(Progress {
                position: 10.0,
                at,
                speed: 2.0,
                duration: 60.0,
            }),
        },
        kind: Kind::Sound,
        live: false,
        beside: Beside::default(),
        speed: 2.0,
        volume: 1.0,
    }
}

fn text_of(info: &NSDictionary<NSString, AnyObject>, key: &NSString) -> Option<String> {
    let value = info.objectForKey(key)?;
    Some(value.downcast_ref::<NSString>().unwrap().to_string())
}

fn number_of(info: &NSDictionary<NSString, AnyObject>, key: &NSString) -> Option<f64> {
    let value = info.objectForKey(key)?;
    Some(value.downcast_ref::<NSNumber>().unwrap().as_f64())
}

#[test]
fn a_song_is_told_by_its_tags_and_where_it_is() {
    let at = Instant::now();
    let info = info(&song(at), None, at + Duration::from_secs(5));
    // SAFETY: the keys are constants of the framework.
    unsafe {
        assert_eq!(text_of(&info, MPMediaItemPropertyTitle).unwrap(), "Tone");
        assert_eq!(text_of(&info, MPMediaItemPropertyArtist).unwrap(), "Plays");
        assert_eq!(text_of(&info, MPMediaItemPropertyAlbumTitle), None);
        assert!(info.objectForKey(MPMediaItemPropertyArtwork).is_none());
        let number = |key| number_of(&info, key);
        assert_eq!(number(MPMediaItemPropertyPlaybackDuration), Some(60.0));
        // Five seconds later, at twice the speed.
        assert_eq!(
            number(MPNowPlayingInfoPropertyElapsedPlaybackTime),
            Some(20.0)
        );
        assert_eq!(number(MPNowPlayingInfoPropertyPlaybackRate), Some(2.0));
        assert_eq!(
            number(MPNowPlayingInfoPropertyDefaultPlaybackRate),
            Some(2.0)
        );
        assert_eq!(number(MPNowPlayingInfoPropertyIsLiveStream), Some(0.0));
        assert_eq!(number(MPNowPlayingInfoPropertyMediaType), Some(1.0));
    }
}

/// A live stream has no length and no place in it.
#[test]
fn a_paused_live_stream_is_told_with_no_length() {
    let at = Instant::now();
    let mut stream = song(at);
    stream.now.playing = false;
    stream.now.progress = None;
    stream.live = true;
    stream.kind = Kind::Video;
    let info = info(&stream, None, at);
    // SAFETY: the keys are constants of the framework.
    unsafe {
        let number = |key| number_of(&info, key);
        assert_eq!(number(MPMediaItemPropertyPlaybackDuration), None);
        assert_eq!(number(MPNowPlayingInfoPropertyElapsedPlaybackTime), None);
        assert_eq!(number(MPNowPlayingInfoPropertyPlaybackRate), Some(0.0));
        assert_eq!(number(MPNowPlayingInfoPropertyIsLiveStream), Some(1.0));
        assert_eq!(number(MPNowPlayingInfoPropertyMediaType), Some(2.0));
    }
}

/// `bytes`, taken for a PNG.
fn png(bytes: Vec<u8>) -> Artwork {
    Artwork {
        kind: "image/png",
        bytes: Arc::from(bytes),
    }
}

#[test]
fn a_cover_is_drawn_from_its_file() {
    let sound = testing::sound_with_a_cover("now-playing-artwork");
    let file = std::fs::read(sound.with_file_name("cover.png")).unwrap();
    let cover = cover(&png(file)).expect("a cover");
    // SAFETY: it only reads the artwork.
    let (size, image) = unsafe {
        let size = cover.bounds().size;
        (size, cover.imageWithSize(size))
    };
    assert!(size.width > 0.0 && size.height > 0.0);
    assert_eq!(image.expect("its image").size(), size);
}

#[test]
fn a_cover_that_is_no_picture_is_left_out() {
    assert!(cover(&png(b"\x89PNG\r\n\x1a\nand no more".to_vec())).is_none());
}
