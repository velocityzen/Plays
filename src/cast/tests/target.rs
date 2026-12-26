use super::*;

const PROTOCOLS: [Protocol; 6] = [
    Protocol::AirPlay,
    Protocol::Chromecast,
    Protocol::Dlna,
    Protocol::Plays,
    Protocol::Roon,
    Protocol::Fake,
];

#[test]
fn each_protocol_is_kept_in_the_file_by_its_name() {
    for protocol in PROTOCOLS {
        assert_eq!(
            serde_json::to_value(protocol).unwrap(),
            protocol.name(),
            "the key of whether it looks is its name"
        );
    }
}

/// A music player is offered a song alone, and a speaker anything with
/// sound; what's not known yet isn't taken for a song.
#[test]
fn what_a_file_holds_decides_which_devices_take_it() {
    let file = |has_audio, has_video, live| MediaInfo {
        has_audio,
        has_video,
        live,
        ..MediaInfo::default()
    };
    let song = file(true, false, false);
    let clip = file(true, true, false);
    let silent = file(false, true, false);
    let radio = file(true, false, true);
    for (info, holds, [video, sound, music]) in [
        (Some(&song), Holds::Music, [true, true, true]),
        (Some(&clip), Holds::Any, [true, true, false]),
        (Some(&silent), Holds::Picture, [true, false, false]),
        (Some(&radio), Holds::Any, [true, true, false]),
        (None, Holds::Any, [true, true, false]),
    ] {
        assert_eq!(Holds::of(info), holds);
        let takes = [Shows::Video, Shows::Sound, Shows::Music].map(|shows| shows.takes(holds));
        assert_eq!(takes, [video, sound, music], "{holds:?}");
    }
}

/// A cover's kind and size are read from it; one cut short is still
/// served, of a size not known.
#[test]
fn a_cover_is_a_png_or_a_jpeg_of_its_size() {
    let coded = |format| {
        let mut coded = Cursor::new(Vec::new());
        let picture = image::RgbImage::new(30, 20);
        picture.write_to(&mut coded, format).unwrap();
        coded.into_inner()
    };
    let (jpeg, png) = (
        coded(image::ImageFormat::Jpeg),
        coded(image::ImageFormat::Png),
    );
    for (picture, is_png, size) in [
        (&jpeg[..], false, Some((30, 20))),
        (&png[..], true, Some((30, 20))),
        (&jpeg[..12], false, None),
        (&png[..12], true, None),
        (b"words", false, None),
    ] {
        let expected = Cover {
            certificate: None,
            url: "http://h/c".into(),
            png: is_png,
            size,
        };
        assert_eq!(Cover::served(picture, "http://h/c".into(), None), expected);
    }
}

#[test]
fn each_protocol_says_it_finds_its_own_devices() {
    for (protocol, finds) in [
        (Protocol::AirPlay, "AirPlay"),
        (Protocol::Chromecast, "Chromecasts"),
        (Protocol::Dlna, "network"),
        (Protocol::Fake, "fake"),
    ] {
        assert!(
            protocol.finds().contains(finds),
            "{protocol}: {}",
            protocol.finds()
        );
    }
}
