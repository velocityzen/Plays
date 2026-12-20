//! HLS master playlists over HTTP whose versions it switches between, on
//! Apple's stream in `ignore/`.

use std::path::PathBuf;

use super::{asked_in, options, showing, size};
use crate::player::PlayerOptions;
use crate::testing::http::{self, Asked};
use crate::testing::{ignored, until};
use crate::time::Seconds;

/// How many times `path` was asked for.
fn times_asked(asked: &Asked, path: &str) -> usize {
    asked
        .lock()
        .unwrap()
        .iter()
        .filter(|asked| *asked == path)
        .count()
}

/// Apple's fragmented MP4 stream, `hls/apple-bipbop-fmp4` in `ignore`: two
/// versions of its picture, each a file of six-second segments, its sound
/// and subtitles playlists of their own; none, said so, where it isn't.
fn apple() -> Option<PathBuf> {
    let master = ignored("hls/apple-bipbop-fmp4/master.m3u8")?;
    Some(master.parent()?.to_path_buf())
}

#[test]
fn a_master_playlist_with_versions_plays_each_segment_fetched_on_its_own() {
    let Some(dir) = apple() else { return };
    let (addr, asked) = http::serve_noting(dir, None);
    let mut player = showing(&format!("http://{addr}/master.m3u8"), options(false, false));
    assert_eq!(size(&player), Some((768, 432)), "the best version first");
    // Read ahead, its segments asked for one by one, where FFmpeg would
    // ask for the file once, past its map.
    until(|| {
        player.tick();
        times_asked(&asked, "/v4/main.mp4") >= 4
    });
    assert!(!asked_in(&asked, "v2"), "fast enough for the best version");
    player.seek(Seconds(20.0));
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (pts - 20.0).abs() < 0.05)
    });
    assert_eq!(size(&player), Some((768, 432)));
}

#[test]
fn a_master_playlist_with_versions_within_the_limit_plays_them_alone() {
    let Some(dir) = apple() else { return };
    let (addr, asked) = http::serve_noting(dir, None);
    let options = PlayerOptions {
        max_short_side: Some(300),
        ..options(false, false)
    };
    let mut player = showing(&format!("http://{addr}/master.m3u8"), options);
    assert_eq!(size(&player), Some((480, 270)));
    // Its later segments, however fast they come.
    player.seek(Seconds(20.0));
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (pts - 20.0).abs() < 0.05)
    });
    assert_eq!(size(&player), Some((480, 270)));
    assert!(!asked_in(&asked, "v4"));
}

#[test]
fn a_master_playlist_with_versions_plays_on_in_one_of_another_size() {
    let Some(dir) = apple() else { return };
    let (addr, asked) = http::serve_noting(dir.clone(), None);
    // v2 said to need more than any network brings: it plays first, as the
    // one with the most, and v4 then, of another size, all it keeps up
    // with.
    let text = std::fs::read_to_string(dir.join("master.m3u8")).unwrap();
    let said = "AVERAGE-BANDWIDTH=530721,BANDWIDTH=541052";
    assert!(text.contains(said));
    let text = text
        .replace(said, "BANDWIDTH=100000000000")
        .replace("URI=\"", &format!("URI=\"http://{addr}/"))
        .replace("\nv4/", &format!("\nhttp://{addr}/v4/"))
        .replace("\nv2/", &format!("\nhttp://{addr}/v2/"));
    let folder = std::env::temp_dir().join(format!("plays-versions-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("master.m3u8"), text).unwrap();
    let master = http::serve(folder, None);
    let mut player = showing(
        &format!("http://{master}/master.m3u8"),
        options(false, false),
    );
    assert_eq!(player.frame().unwrap().size(), (480, 270), "v2 first");
    until(|| {
        player.tick();
        asked_in(&asked, "v4")
    });
    // Where what read ahead in v4, its setup with it, is let go of.
    player.seek(Seconds(20.0));
    until(|| {
        player.tick();
        player
            .frame_pts()
            .is_some_and(|pts| (pts - 20.0).abs() < 0.05)
    });
    assert_eq!(player.frame().unwrap().size(), (768, 432), "v4's picture");
    assert_eq!(size(&player), Some((480, 270)), "the size it opened at");
}
