use super::*;
use crate::media::hdr::ToneCurve;

fn labels(reel: &Reel) -> Vec<&str> {
    reel.rows.iter().map(|row| row.label.as_str()).collect()
}

/// The reel H rolls shows the video's own first, saying whose they are,
/// then Plays' curves, at the one picked, rolling the way it went.
#[test]
fn the_tone_reel_lists_the_videos_own_then_plays_curves() {
    let reinhard = Tone::Curve(ToneCurve::Reinhard);
    let reel = tone_reel(reinhard, Offered::DolbyVision, Roll::Back).unwrap();
    assert_eq!(
        labels(&reel),
        [
            "Video (Dolby Vision)",
            "BT.2390",
            "Dolby static",
            "Dolby static, 203 nits",
            "Reinhard"
        ]
    );
    assert_eq!((reel.at, reel.roll), (4, Roll::Back));
    assert!(reel.rows.iter().all(|row| row.detail.is_none()));
}

/// Where the video has no curves of its own, BT.2390's stands for them,
/// once, saying so.
#[test]
fn the_tone_reel_says_where_a_video_has_no_curves_of_its_own() {
    for tone in [Tone::Own, Tone::Curve(ToneCurve::Bt2390)] {
        let reel = tone_reel(tone, Offered::Hdr, Roll::Forward).unwrap();
        assert_eq!(
            labels(&reel),
            [
                "Video (none, so BT.2390)",
                "Dolby static",
                "Dolby static, 203 nits",
                "Reinhard"
            ]
        );
        assert_eq!(reel.at, 0, "{tone:?}");
    }
}

#[test]
fn sdr_has_no_tone_reel() {
    assert!(tone_reel(Tone::Own, Offered::Sdr, Roll::Still).is_none());
}

/// X and C roll a reel of what they go round: as the file is, then each
/// shape, saying which it is.
#[test]
fn the_shape_reels_list_none_then_each_shape() {
    let reel = ratio_reel(Shape::Aspect, Some(ASPECT_RATIOS[3]), Roll::Forward);
    assert_eq!(
        labels(&reel),
        [
            "Aspect as the file is",
            "Aspect 1:1",
            "Aspect 4:3",
            "Aspect 16:10",
            "Aspect 16:9",
            "Aspect 1.85:1",
            "Aspect 2.35:1"
        ]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (4, Roll::Forward, false));
    let reel = ratio_reel(Shape::Crop, None, Roll::Back);
    assert_eq!(labels(&reel)[..2], ["No crop", "Crop 1:1"]);
    assert_eq!(reel.rows.len(), CROPS.len() + 1);
    assert_eq!((reel.at, reel.roll), (0, Roll::Back));
}
