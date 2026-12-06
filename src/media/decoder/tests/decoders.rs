use std::fs;

use super::Decoders;
use crate::files;
use crate::media::decoder::DecodeOptions;
use crate::media::decoder::captions::VideoCaptions;
use crate::media::decoder::captions::tests::{HOLDING, captioned, decoding, read};
use crate::media::source::Source;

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
