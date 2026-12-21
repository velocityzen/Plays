//! Files put in `ignore/`.

use super::tests::{NONE, contrasted, trim};
use super::*;
use ffmpeg_next::frame;

/// The first picture of `name`, a sample put in `ignore/`, decoded in
/// software, its RPU as FFmpeg reads it; none, said so, where it hasn't
/// been put.
fn first_picture(name: &str) -> Option<frame::Video> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../ignore")
        .join(name);
    if !path.is_file() {
        test_skipped::skip(
            test_skipped::Need::Assets,
            &format!("{name} isn't in ignore"),
        );
        return None;
    }
    let mut input = ffmpeg_safe::input_file(&path).expect("the sample opens");
    let stream = input
        .streams()
        .best(ffmpeg_next::media::Type::Video)
        .expect("video");
    let index = stream.index();
    let context =
        ffmpeg_next::codec::context::Context::from_parameters(stream.parameters()).unwrap();
    let mut decoder = context.decoder().video().unwrap();
    let mut picture = frame::Video::empty();
    for (stream, packet) in input.packets() {
        if stream.index() == index
            && decoder.send_packet(&packet).is_ok()
            && decoder.receive_frame(&mut picture).is_ok()
        {
            return Some(picture);
        }
    }
    panic!("{name} has no picture");
}

/// Level 9's primaries numbered `index`.
fn numbered(index: u8) -> Option<Gamut> {
    Gamut::of_level9(index, [[0; 2]; 3])
}

/// `trim` with tone detail of `code`.
fn detailed(trim: Trim, code: u16) -> Trim {
    Trim {
        tone_detail: code,
        ..trim
    }
}

/// Dolby Vision's samples give their first shot's curve as their RPUs
/// have it: profile 10's for CM v4, its level 8 for 100 nits with a
/// mid-contrast and tone detail, its levels 2 left out, mastered in P3;
/// profile 5's level 2 with chroma and saturation trims; profile 20's for
/// CM v4, its level 8 for the display its level 10 numbers, too short for a
/// mid-contrast, mastered in BT.2020; profile 7's mastered at 4,000 nits,
/// one for CM v2.9 and one for CM v4 mastered in BT.2020, both with tone
/// detail. Level 9 is CM v4's alone. Profile 8.1's in `DV8_TEST.mp4` gives
/// trims but no shot's level 1, so none; the credits on black in
/// `titles-on-black-dv-p7.mkv`, profile 7's, a level 1 whose brightest is
/// under 100 nits, so none.
#[test]
fn dolby_vision_samples_give_their_first_shots_curve() {
    let neutral = [NEUTRAL; 3];
    for (name, curve) in [
        (
            "DVprofile10.mkv",
            Some(
                ShotCurve::new(
                    [0, 1229, 2774],
                    [2048, 1434, 2048],
                    3079,
                    &[detailed(
                        contrasted(2081, [2216, 2048, 2828, 2048, 2048], 2664),
                        2044,
                    )],
                )
                .for_version(CmVersion::V4_0)
                .mastered_in(numbered(0)),
            ),
        ),
        (
            "Mystery Box Dolby Vision Profile 5.mp4",
            Some(ShotCurve::new(
                [12, 1716, 3026],
                neutral,
                3079,
                &[trim(2081, [2310, 2048, 2363, 993, 2089])],
            )),
        ),
        (
            "DVprofile20.mp4",
            Some(
                ShotCurve::new(
                    [12, 1911, 2945],
                    [2255, 2048, 2048],
                    3079,
                    // Its level 10's display: P3, a black of 0.
                    &[Trim {
                        black: 0,
                        primaries: Some(Primaries::DisplayP3),
                        ..trim(2547, NONE)
                    }],
                )
                .for_version(CmVersion::V4_0)
                .mastered_in(numbered(2)),
            ),
        ),
        (
            "DV FEL All Layers Test (Woman at 80s).mkv",
            Some(
                ShotCurve::new(
                    [2, 1170, 3061],
                    neutral,
                    3696,
                    &[detailed(trim(2081, [2097, 2048, 2072, 1835, 2370]), 512)],
                )
                // A 2.39:1 picture in a 4K frame.
                .filling(ActiveArea::new([0, 0, 275, 276], [3840, 2160])),
            ),
        ),
        (
            "DV FEL Test DT DL P7 CMV4.0 4000nits v3.mp4",
            Some(
                ShotCurve::new(
                    [0, 1229, 2081],
                    [2048, 1805, 2048],
                    3696,
                    &[detailed(trim(2081, NONE), 2048)],
                )
                .for_version(CmVersion::V4_0)
                .mastered_in(numbered(2)),
            ),
        ),
        ("DV8_TEST.mp4", None),
        ("titles-on-black-dv-p7.mkv", None),
    ] {
        let Some(picture) = first_picture(name) else {
            continue;
        };
        assert_eq!(ShotCurve::of(&picture), curve, "{name}");
    }
}
