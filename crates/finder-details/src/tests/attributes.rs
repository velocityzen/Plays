use std::collections::BTreeMap;

use super::*;
use media::chapters::Chapter;
use media::probe::{DolbyVision, SubtitleProbe};

/// A stream of `kind` and `codec` that says nothing else of itself.
fn stream(kind: Kind, codec: &str) -> StreamProbe {
    StreamProbe {
        index: 0,
        kind,
        codec: codec.into(),
        codec_name: None,
        codec_tag: None,
        profile: None,
        bit_rate: None,
        language: None,
        title: None,
        default: false,
        forced: false,
        hearing_impaired: false,
        cover: false,
        video: None,
        audio: None,
        subtitle: None,
    }
}

fn pictures(width: u32, height: u32) -> VideoProbe {
    VideoProbe {
        width,
        height,
        display_width: width,
        display_height: height,
        pixel_aspect: None,
        frame_rate: None,
        pixel_format: None,
        bit_depth: None,
        matrix: None,
        primaries: None,
        transfer: None,
        range: None,
        hdr: None,
        dolby_vision: None,
        mastering_peak: None,
        max_cll: None,
        max_fall: None,
        rotation: 0,
        mirrored: false,
        first_field: None,
        enhancement: None,
        developed: None,
    }
}

fn video(codec: &str, video: VideoProbe) -> StreamProbe {
    StreamProbe {
        video: Some(video),
        ..stream(Kind::Video, codec)
    }
}

fn sound(codec: &str, layout: Option<&str>, channels: u32, sample_rate: u32) -> StreamProbe {
    StreamProbe {
        audio: Some(AudioProbe {
            sample_rate,
            channels,
            layout: layout.map(str::to_owned),
            sample_format: None,
            bits: None,
        }),
        ..stream(Kind::Audio, codec)
    }
}

fn words(codec: &str, language: Option<&str>, title: Option<&str>) -> StreamProbe {
    StreamProbe {
        language: language.map(str::to_owned),
        title: title.map(str::to_owned),
        subtitle: Some(SubtitleProbe { text: true }),
        ..stream(Kind::Subtitle, codec)
    }
}

fn file(streams: Vec<StreamProbe>) -> Probe {
    Probe {
        source: "film.mkv".into(),
        format: "Matroska / WebM".into(),
        duration: None,
        size: None,
        bit_rate: None,
        tags: BTreeMap::new(),
        streams,
        chapters: Vec::new(),
        subtitle_files: Vec::new(),
    }
}

fn vision(name: &str, base_layer: bool, enhancement_layer: bool) -> DolbyVision {
    DolbyVision {
        name: name.into(),
        profile: 7,
        level: 6,
        compatibility: 6,
        base_layer,
        enhancement_layer,
    }
}

/// A film with something for every row.
fn film() -> Probe {
    Probe {
        duration: Some(5025.5),
        bit_rate: Some(23_870_000),
        tags: BTreeMap::from([("TITLE".into(), "Awaken (2018)".into())]),
        chapters: [0.0, 60.0]
            .map(|start| Chapter {
                start,
                end: start + 60.0,
                title: None,
            })
            .into(),
        ..file(vec![
            StreamProbe {
                profile: Some("Main 10".into()),
                bit_rate: Some(22_100_000),
                ..video(
                    "hevc",
                    VideoProbe {
                        frame_rate: Some(24_000.0 / 1001.0),
                        pixel_format: Some("yuv420p10le".into()),
                        bit_depth: Some(10),
                        primaries: Some("bt2020"),
                        transfer: Some("smpte2084"),
                        hdr: Some("HDR10"),
                        dolby_vision: Some(vision("8.1", true, false)),
                        mastering_peak: Some(1000.0),
                        max_cll: Some(1000),
                        max_fall: Some(976),
                        ..pictures(3840, 2160)
                    },
                )
            },
            StreamProbe {
                language: Some("eng".into()),
                ..sound("ac3", Some("5.1(side)"), 6, 48_000)
            },
            words("subrip", Some("fre"), None),
        ])
    }
}

/// The attribute `name` of `probe`.
fn of(probe: &Probe, name: &str) -> Option<Value> {
    let mut found = attributes(probe).into_iter();
    found.find(|(known, _)| *known == name).map(|(_, it)| it)
}

fn text(text: &str) -> Option<Value> {
    Some(Value::Text(text.into()))
}

#[test]
fn a_film_says_its_size_colors_tracks_and_chapters() {
    assert_eq!(
        attributes(&film()),
        [
            ("kMDItemTitle", Value::Text("Awaken (2018)".into())),
            ("kMDItemDurationSeconds", Value::Number(5025.5)),
            ("kMDItemTotalBitRate", Value::Number(23_870_000.0)),
            (
                "kMDItemCodecs",
                Value::Texts(["HEVC", "AC-3", "SRT"].map(str::to_owned).into())
            ),
            (
                "com_2dubs_plays_container",
                Value::Text("Matroska / WebM · 23.9 Mb/s".into())
            ),
            ("kMDItemPixelWidth", Value::Number(3840.0)),
            ("kMDItemPixelHeight", Value::Number(2160.0)),
            ("kMDItemProfileName", Value::Text("BT.2020 PQ".into())),
            (
                "com_2dubs_plays_video",
                Value::Text("HEVC Main 10 · 23.976 fps · 4:2:0 10-bit · 22.1 Mb/s".into())
            ),
            (
                "com_2dubs_plays_hdr",
                Value::Text(
                    "Dolby Vision 8.1 · HDR10\nMastered at 1000 nits · MaxCLL 1000 · MaxFALL 976"
                        .into()
                )
            ),
            (
                "com_2dubs_plays_audio",
                Value::Text("English · AC-3 5.1 · 48 kHz".into())
            ),
            (
                "com_2dubs_plays_subtitles",
                Value::Text("SRT: French".into())
            ),
            ("com_2dubs_plays_chapters", Value::Number(2.0)),
        ]
    );
}

#[test]
fn finder_knows_the_rows_of_plays_and_their_names() {
    let schema = include_str!("../../../spotlight/resources/macos/schema.xml");
    let names = include_str!("../../../spotlight/resources/macos/en.lproj/schema.strings");
    let film = attributes(&film());
    let own: Vec<_> = film
        .iter()
        .filter(|(name, _)| name.starts_with("com_2dubs_plays_"))
        .collect();
    for (name, value) in &own {
        let kind = match value {
            Value::Number(_) => "CFNumber",
            Value::Text(_) => "CFString",
            Value::Texts(_) => panic!("{name} is a list"),
        };
        let declared =
            format!("<attribute name=\"{name}\" multivalued=\"false\" type=\"{kind}\"/>");
        assert!(schema.contains(&declared), "{declared}");
        for key in [
            format!("\"{name}\" = "),
            format!("\"{name}.Description\" = "),
        ] {
            assert!(names.contains(&key), "{key}");
        }
    }
    assert_eq!(schema.matches("<attribute name=").count(), own.len());
}

#[test]
fn a_file_that_says_nothing_has_no_empty_rows() {
    let format = [(
        "com_2dubs_plays_container",
        Value::Text("Matroska / WebM".into()),
    )];
    assert_eq!(attributes(&file(Vec::new())), format);
    // An empty title, and an attachment.
    let bare = Probe {
        tags: BTreeMap::from([("title".into(), "  ".into())]),
        ..file(vec![stream(Kind::Attachment, "none")])
    };
    assert_eq!(attributes(&bare), format);
    let unknown = file(vec![
        video("none", pictures(0, 0)),
        sound("none", None, 0, 0),
        words("none", None, None),
    ]);
    assert_eq!(of(&unknown, "kMDItemPixelWidth"), None);
    assert_eq!(of(&unknown, "kMDItemCodecs"), None);
    assert_eq!(of(&unknown, "com_2dubs_plays_video"), text("Unknown"));
    assert_eq!(of(&unknown, "com_2dubs_plays_audio"), text("Unknown"));
    assert_eq!(
        of(&unknown, "com_2dubs_plays_subtitles"),
        text("Unknown: Unknown")
    );
}

#[test]
fn a_cover_is_no_video() {
    let song = file(vec![
        StreamProbe {
            cover: true,
            ..video("mjpeg", pictures(600, 900))
        },
        sound("flac", Some("stereo"), 2, 44_100),
    ]);
    assert_eq!(of(&song, "com_2dubs_plays_video"), None);
    assert_eq!(of(&song, "kMDItemPixelWidth"), None);
    assert_eq!(
        of(&song, "kMDItemCodecs"),
        Some(Value::Texts(vec!["FLAC".into()]))
    );
    assert_eq!(
        of(&song, "com_2dubs_plays_audio"),
        text("FLAC Stereo · 44.1 kHz")
    );
}

#[test]
fn the_size_is_the_one_that_shows() {
    let size = |video_probe| {
        let film = file(vec![video("h264", video_probe)]);
        [
            of(&film, "kMDItemPixelWidth"),
            of(&film, "kMDItemPixelHeight"),
        ]
    };
    let turned = VideoProbe {
        rotation: 90,
        ..pictures(1920, 1080)
    };
    let shown = |width, height| [width, height].map(|it| Some(Value::Number(it)));
    assert_eq!(size(turned), shown(1080.0, 1920.0));
    let upside_down = VideoProbe {
        rotation: 180,
        ..pictures(1920, 1080)
    };
    assert_eq!(size(upside_down), shown(1920.0, 1080.0));
    let wide = VideoProbe {
        display_width: 1024,
        ..pictures(720, 576)
    };
    assert_eq!(size(wide), shown(1024.0, 576.0));
}

#[test]
fn dolby_vision_says_its_layer_even_from_a_track_of_its_own() {
    let hdr = |streams| of(&file(streams), "com_2dubs_plays_hdr");
    let base = |enhancement, dolby_vision| VideoProbe {
        hdr: Some("HDR10"),
        enhancement,
        dolby_vision,
        ..pictures(3840, 2160)
    };
    let one = |enhancement| {
        let both = Some(vision("7", true, true));
        vec![video("hevc", base(enhancement, both))]
    };
    assert_eq!(
        hdr(one(Some(Enhancement::Full))),
        text("Dolby Vision 7 FEL · HDR10")
    );
    assert_eq!(
        hdr(one(Some(Enhancement::Minimal))),
        text("Dolby Vision 7 MEL · HDR10")
    );
    assert_eq!(hdr(one(None)), text("Dolby Vision 7 · HDR10"));

    let layer = VideoProbe {
        dolby_vision: Some(vision("7", false, true)),
        ..pictures(1920, 1080)
    };
    let two = vec![
        video("hevc", layer),
        video("hevc", base(Some(Enhancement::Full), None)),
    ];
    assert_eq!(hdr(two.clone()), text("Dolby Vision 7 FEL · HDR10"));
    assert_eq!(
        of(&file(two), "kMDItemPixelWidth"),
        Some(Value::Number(3840.0)),
        "of the video, not of its layer"
    );
    assert_eq!(hdr(vec![video("h264", pictures(1920, 1080))]), None, "SDR");
}

#[test]
fn colors_have_the_names_people_know() {
    let profile = |primaries, transfer| {
        let probe = VideoProbe {
            primaries,
            transfer,
            ..pictures(1920, 1080)
        };
        of(&file(vec![video("h264", probe)]), "kMDItemProfileName")
    };
    assert_eq!(profile(Some("bt709"), Some("bt709")), text("BT.709"));
    assert_eq!(
        profile(Some("bt2020"), Some("arib-std-b67")),
        text("BT.2020 HLG")
    );
    assert_eq!(profile(Some("film"), None), text("film"));
    assert_eq!(profile(None, Some("smpte2084")), None);
}

#[test]
fn a_profile_and_a_title_do_not_repeat_what_is_said() {
    let line = |codec: &str, profile: Option<&str>, title: Option<&str>| {
        let track = StreamProbe {
            profile: profile.map(str::to_owned),
            title: title.map(str::to_owned),
            language: Some("eng".into()),
            ..sound(codec, Some("7.1"), 8, 48_000)
        };
        let Some(Value::Text(line)) = of(&file(vec![track]), "com_2dubs_plays_audio") else {
            panic!("no line");
        };
        line
    };
    assert_eq!(
        line("dts", Some("DTS-HD MA"), Some("DTS-HD MA 7.1")),
        "English · DTS-HD MA 7.1 · 48 kHz"
    );
    assert_eq!(
        line(
            "truehd",
            Some("Dolby TrueHD + Dolby Atmos"),
            Some("english")
        ),
        "English · TrueHD Atmos 7.1 · 48 kHz"
    );
    assert_eq!(
        line("eac3", None, Some(" Commentary ")),
        "English · E-AC-3 7.1 · 48 kHz · Commentary"
    );
    assert_eq!(
        line("aac", Some("LC"), Some("")),
        "English · AAC LC 7.1 · 48 kHz"
    );
}

#[test]
fn the_brand_says_which_of_the_mp4_formats_it_is() {
    let format = |format: &str, brand: Option<&str>| {
        let brand = brand.map(|brand| ("major_brand".to_owned(), brand.to_owned()));
        let probe = Probe {
            format: format.into(),
            tags: brand.into_iter().collect(),
            ..file(Vec::new())
        };
        of(&probe, "com_2dubs_plays_container")
    };
    assert_eq!(format("QuickTime / MOV", Some("isom")), text("MP4"));
    assert_eq!(format("QuickTime / MOV", Some("mp42")), text("MP4"));
    assert_eq!(format("QuickTime / MOV", Some("M4V ")), text("MP4"));
    assert_eq!(format("QuickTime / MOV", Some("3gp4")), text("3GP"));
    assert_eq!(format("QuickTime / MOV", Some("3g2a")), text("3G2"));
    let movie = text("QuickTime / MOV");
    assert_eq!(format("QuickTime / MOV", Some("qt  ")), movie);
    assert_eq!(format("QuickTime / MOV", None), movie, "an old one");
    let other = text("Matroska / WebM");
    assert_eq!(format("Matroska / WebM", Some("isom")), other);
}

#[test]
fn channels_in_an_uncommon_order_are_counted() {
    let film = file(vec![sound(
        "pcm_s16le",
        Some("2 channels (FR+FL)"),
        2,
        8000,
    )]);
    assert_eq!(
        of(&film, "com_2dubs_plays_audio"),
        text("PCM 2 channels · 8 kHz")
    );
}

#[test]
fn each_sound_has_a_line_and_each_kind_of_subtitles() {
    let film = file(vec![
        sound("ac3", None, 3, 48_000),
        sound("opus", Some("mono"), 1, 48_000),
        words("hdmv_pgs_subtitle", Some("eng"), None),
        StreamProbe {
            hearing_impaired: true,
            ..words("subrip", Some("eng"), None)
        },
        StreamProbe {
            forced: true,
            ..words("subrip", Some("ger"), Some("Signs"))
        },
        // Its title says it.
        StreamProbe {
            forced: true,
            ..words("hdmv_pgs_subtitle", None, Some("Forced lines"))
        },
    ]);
    assert_eq!(
        of(&film, "com_2dubs_plays_audio"),
        text("1. AC-3 3 channels · 48 kHz\n2. Opus Mono · 48 kHz")
    );
    assert_eq!(
        of(&film, "com_2dubs_plays_subtitles"),
        text("PGS: English, Forced lines\nSRT: English (SDH), German – Signs (Forced)")
    );
}
