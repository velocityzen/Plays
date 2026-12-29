use media::probe::DolbyVision;

use super::*;

fn video(transfer: Option<&'static str>) -> VideoDetails {
    VideoDetails {
        transfer,
        ..VideoDetails::default()
    }
}

/// A Dolby Vision video with the profile `name`, over HDR10.
fn dolby_vision(name: &str, enhancement: Option<Enhancement>) -> VideoDetails {
    VideoDetails {
        dolby_vision: Some(DolbyVision {
            name: name.into(),
            profile: 8,
            level: 6,
            compatibility: 1,
            base_layer: true,
            enhancement_layer: enhancement.is_some(),
        }),
        enhancement,
        ..video(Some("smpte2084"))
    }
}

#[test]
fn a_badge_names_the_kind_of_hdr() {
    let named = |transfer, offered| badge(&video(Some(transfer)), offered);
    let is = |name: &str| Some(name.to_owned());
    assert_eq!(named("smpte2084", Offered::Hdr), is("HDR10"));
    assert_eq!(named("smpte2084", Offered::Hdr10Plus), is("HDR10+"));
    assert_eq!(named("arib-std-b67", Offered::Hdr), is("HLG"));
    // Before the first picture.
    assert_eq!(named("smpte2084", Offered::Sdr), is("HDR10"));
}

#[test]
fn sdr_has_no_badge() {
    assert_eq!(badge(&video(Some("bt709")), Offered::Sdr), None);
    assert_eq!(badge(&video(None), Offered::Sdr), None);
}

#[test]
fn the_badge_of_dolby_vision_has_its_profile_and_layer() {
    let named = |name, layer| badge(&dolby_vision(name, layer), Offered::DolbyVision).unwrap();
    assert_eq!(named("5", None), "Dolby Vision 5");
    assert_eq!(named("8.1", None), "Dolby Vision 8.1");
    assert_eq!(named("7", Some(Enhancement::Full)), "Dolby Vision 7 FEL");
    assert_eq!(named("7", Some(Enhancement::Minimal)), "Dolby Vision 7 MEL");
}

#[test]
fn a_layer_with_a_track_of_its_own_is_profile_7() {
    let video = VideoDetails {
        enhancement: Some(Enhancement::Full),
        ..video(Some("smpte2084"))
    };
    let badge = badge(&video, Offered::DolbyVision);
    assert_eq!(badge.as_deref(), Some("Dolby Vision 7 FEL"));
}
