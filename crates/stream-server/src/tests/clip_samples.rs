//! Clips of samples put in `ignore/`.

use std::fs::{self, File};
use std::path::Path;

use super::*;
use crate::tests::ignored;

/// A part of the sample `name`, saved as it is, and where.
fn copied(name: &str, from: f64, to: f64) -> Option<(Clip, PathBuf)> {
    let clip = Clip::open(
        ClipRequest::new(ignored(name)?, from, to),
        Arc::default(),
        |_| {},
    );
    let clip = clip.expect("the sample opens");
    let format = clip.format(ClipWay::AsItIs).unwrap();
    let path = std::env::temp_dir().join(format!(
        "plays-clip-sample-{}-{}.{}",
        std::process::id(),
        name.len(),
        format.extension(true)
    ));
    let file = File::create(&path).unwrap();
    clip.save(ClipWay::AsItIs, format, file, |_| {}).unwrap();
    Some((clip, path))
}

/// The files of profiles 5 and 8 have the parameter sets of their video in
/// its frames alone, or their own tag, which FFmpeg's MP4 does not write.
#[test]
fn dolby_vision_stays_with_the_video() {
    for (name, tag, profile) in [
        ("DV8_TEST.mp4", b"hvc1", 8),
        ("Mystery Box Dolby Vision Profile 5.mp4", b"dvh1", 5),
        ("DV FEL Test DT DL P7 CMV4.0 4000nits v3.mp4", b"hev1", 7),
    ] {
        let Some((_, path)) = copied(name, 1.0, 1.5) else {
            continue;
        };
        let input = ffmpeg_safe::input_file(&path).expect("the clip opens");
        let parameters = input.stream(0).unwrap().parameters();
        let written = ffmpeg_safe::codec_tag(&parameters).to_le_bytes();
        assert_eq!(&written, tag, "{name}");
        let record = ffmpeg_safe::extradata(&parameters);
        assert!(!hvcc::lacks_parameter_sets(record), "{name}");
        let media = MediaInfo::read(&input, name);
        assert_eq!(
            media.video(0).unwrap().dolby_vision,
            Some(profile),
            "{name}"
        );
        fs::remove_file(path).unwrap();
    }
}

/// With 9 tracks of sound in three codecs, and 4 of subtitles.
#[test]
fn a_clip_has_every_track_of_a_film() {
    let name = "Neon Genesis Evangelion 01.mkv";
    let Some((clip, path)) = copied(name, 60.0, 61.0) else {
        return;
    };
    assert_eq!(clip.left_out(ClipWay::AsItIs, ClipFormat::Mkv), Some(0));
    let tracks = |path: &Path| -> Vec<(ffmpeg::codec::Id, Option<String>)> {
        let input = ffmpeg_safe::input_file(path).unwrap();
        (input.streams())
            .map(|stream| {
                let language = ffmpeg_safe::language(&stream.metadata());
                (stream.parameters().id(), language)
            })
            .collect()
    };
    assert_eq!(tracks(&path), tracks(&ignored(name).unwrap()));
    fs::remove_file(path).unwrap();
}
