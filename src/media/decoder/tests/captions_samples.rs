//! FFmpeg's samples of captions, put in `ignore/subtitles`.

use super::tests::{decoding_of, given};

use super::VideoCaptions;
use crate::testing::sample;

#[test]
fn scte_20s_captions_in_mpeg_2s_user_data_roll_up_as_ffmpeg_reads_them() {
    let Some(path) = sample("scte20.ts") else {
        return;
    };
    let (stream, packets, mut decoder) = decoding_of(&path);
    let mut captions = VideoCaptions::of(&stream).unwrap();
    let texts = given(&mut captions, &packets, &mut decoder, |_| {});
    // Written a few letters at a time, rolling up a row as each fills,
    // to what FFmpeg gives once each is, a hard space and all.
    assert_eq!(texts[..3], ["B", "BESIDES", "BESIDES T"]);
    let mut rest = texts.iter();
    for shown in [
        "BESIDES THE",
        "\u{a0}BESIDES THE\nSPENDING AND THIS, IS THAT CAR",
        "SPENDING AND THIS, IS THAT CAR\nMANUFACTURERS ARE ABOUT AS",
    ] {
        assert!(rest.any(|text| text == shown), "{shown:?} in {texts:?}");
    }
}
