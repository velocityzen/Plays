use std::fs;
use std::sync::Arc;

use parking_lot::{Condvar, Mutex};

use super::Decoders;
use crate::files;
use crate::media::added;
use crate::media::decoder::captions::VideoCaptions;
use crate::media::decoder::captions::tests::{HOLDING, captioned, decoding, read};
use crate::media::decoder::demux::{Demuxer, FILE_READ_AHEAD, PacketQueue, Packets};
use crate::media::decoder::{DecodeOptions, Session, Shared};
use crate::media::source::Source;
use crate::media::tracks::TrackKind;
use crate::testing::fixture;

const OPTIONS: DecodeOptions = DecodeOptions {
    max_short_side: None,
    hardware: false,
    live_recording: 0,
};

#[test]
fn a_files_own_webvtt_track_looks_as_its_movie_says() {
    let folder = files::test_folder("decoders-moov");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("webvtt.mp4");
    let header = "WEBVTT\n\nSTYLE\n::cue { color: red }\n";
    let samples = [(500, &[(None, None, "Hi")][..])];
    fs::write(&path, subtitles::testing::webvtt_mp4(header, &samples)).unwrap();
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let (_, packet) = input.packets().next().unwrap();
    // FFmpeg keeps no header of it: a stream's own is read from the file
    // it's in, where it's one.
    let colors = |source: &Source| {
        let decoders = Decoders::new(&input, OPTIONS, source);
        let mut decoder = decoders.open_subtitles(0).unwrap();
        let mut colors = Vec::new();
        decoder.decode(&packet, 0.0, |cue| {
            let texts = cue.content.iter().flat_map(|content| &content.texts);
            colors.extend(texts.map(|text| text.spans[0].color));
        });
        colors
    };
    assert_eq!(colors(&Source::File(path.clone())), [Some(0xFF_0000)]);
    let url = Source::Url(format!("file://{}", path.display()));
    assert_eq!(colors(&url), [None]);
}

#[test]
fn a_file_named_with_a_letter_beyond_ascii_opens() {
    // As many bytes long as a DVD title set's VOB's name, which is looked
    // for to read its palette from beside it, its fourth and fifth one
    // letter.
    let folder = files::test_folder("decoders-named");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Café 01.mp4");
    fs::copy(fixture("clip.mp4"), &path).unwrap();
    let input = ffmpeg_safe::input_file(&path).unwrap();
    let decoders = Decoders::new(&input, OPTIONS, &Source::File(path));
    assert!(!decoders.streams.is_empty());
    assert_eq!(decoders.palette, None);
}

#[test]
fn a_seek_drops_the_captions_held() {
    let (_, packets, mut decoder) = decoding();
    let input = ffmpeg_safe::input_file(&captioned()).unwrap();
    let mut decoders = Decoders::new(&input, OPTIONS, &Source::File(captioned()));
    decoders.captions = VideoCaptions::of(&decoders.streams[0]);
    let captions = decoders.captions.as_mut().unwrap();
    for packet in &packets[..HOLDING] {
        read(captions, packet, Some(&mut decoder), |_| {});
    }
    decoders.reset(0.0);
    let mut given = 0;
    let captions = decoders.captions.as_mut().unwrap();
    captions.finish(Some(&mut decoder), 0.0, |_| given += 1);
    assert_eq!(given, 0);
}

#[test]
fn a_files_sound_playing_leaves_the_videos_own_unread() {
    let clip = fixture("clip.mp4");
    let input = ffmpeg_safe::input_file(&clip).unwrap();
    let mut decoders = Decoders::new(&input, OPTIONS, &Source::File(clip));
    let mut tracks = added::tracks(&fixture("tone.m4a"), TrackKind::Audio, None).unwrap();
    let index = decoders.streams.len();
    tracks[0].index = index;
    decoders.add(&tracks);
    let shared = Arc::new(Shared::new(Some(48_000), 1.0));
    let own = input
        .streams()
        .find(|stream| stream.parameters().medium() == ffmpeg_next::media::Type::Audio)
        .unwrap();
    let demuxer = Demuxer {
        packets: Mutex::new(Packets {
            audio: Some(PacketQueue::new(own.index(), 1.0 / 48_000.0)),
            ..Packets::new(0)
        }),
        wake: Condvar::new(),
        limits: FILE_READ_AHEAD,
        shared: shared.clone(),
        publishes: true,
    };
    let session = Session {
        shared: &shared,
        name: "clip.mp4",
        serial: 0,
        seek_target: None,
        settled: true,
        scrub: false,
        start_offset: None,
        captions_wait: false,
    };

    decoders.switch(
        TrackKind::Audio,
        Some(index),
        0,
        &demuxer,
        &shared,
        &session,
    );
    assert_eq!(decoders.selected(TrackKind::Audio), Some(index));
    assert!(decoders.sound_file.is_some(), "read from its file");
    assert!(
        demuxer.packets.lock().audio.is_none(),
        "the video's own sound is left unread, not queued for nothing"
    );
}
