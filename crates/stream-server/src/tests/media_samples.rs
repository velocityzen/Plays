//! Files put in `ignore/`.

use super::tests::opened;
use super::*;
use std::sync::Arc;

/// A video's frames are taken as interlaced as its stream's field order
/// says: progressive ones aren't, broadcast MPEG-2's, top field first, are.
#[test]
fn reads_whether_a_videos_frames_are_interlaced() {
    let (input, index) = opened("clip.mp4");
    assert!(!video_info(&input.stream(index).unwrap()).interlaced);
    let Some(path) = crate::tests::ignored("subtitles/scte20.ts") else {
        return;
    };
    let input = Opener::default()
        .open(&Source::File(path), Arc::default())
        .unwrap();
    let stream = input.streams().best(Type::Video).unwrap();
    assert!(video_info(&stream).interlaced);
}

/// A playlist's subtitles aren't styled, and FFmpeg isn't let read the
/// playlist to say so: through it, FFmpeg finds the styled tracks of the
/// video it lists.
#[test]
fn a_playlists_subtitles_are_not_styled() {
    let Some(video) = crate::tests::ignored("Neon Genesis Evangelion 01.mkv") else {
        return;
    };
    let folder = std::env::temp_dir()
        .join("plays-stream-server-tests")
        .join("styled-playlist");
    std::fs::create_dir_all(&folder).unwrap();
    let list = folder.join("list.m3u8");
    let listed = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:1500\n#EXTINF:1440,\n{}\n#EXT-X-ENDLIST\n",
        video.display()
    );
    std::fs::write(&list, listed).unwrap();
    let input = Opener::default()
        .open(&Source::File(list.clone()), Arc::default())
        .unwrap();
    let styled = MediaInfo::read(&input, "list.m3u8")
        .stream(10)
        .map(|stream| stream.kind.clone());
    assert!(
        matches!(styled, Some(StreamKind::Subtitle { styled: true, .. })),
        "FFmpeg reads it: {styled:?}"
    );
    assert!(!is_styled_file(&list, 10));
}
