use super::*;
use media::details::{AudioDetails, ContainerDetails, VideoDetails};
use media::tracks::Track;

#[test]
fn numbers_read_as_people_write_them() {
    assert_eq!(sample_rate(48_000), "48 kHz");
    assert_eq!(sample_rate(44_100), "44.1 kHz");
    assert_eq!(milliseconds(0.0021), "+2 ms");
    assert_eq!(milliseconds(-0.0001), "+0 ms");
    assert_eq!(milliseconds(-0.003), "-3 ms");
    assert_eq!(seconds(0.05, 2), "+0.05 s");
    assert_eq!(seconds(-0.001, 2), "+0.00 s");
}

fn facts(info: &MediaInfo) -> Facts<'_> {
    Facts {
        source: "/media/clip.mp4".to_owned(),
        info: Some(info),
        stats: PlaybackStats {
            shown_fps: 30.0,
            shown: 300,
            dropped: 2,
            lateness: Some(0.004),
            queued_frames: 8,
            queued_audio: 0.5,
            read_ahead: 1.25,
        },
        position: 12.0,
        duration: Some(60.0),
        picture: Some(("GPU surface", (1280, 720))),
        output_rate: Some(48_000),
        audio_delay: 0.0,
        subtitle_delay: 0.0,
        subtitle_speed: Speed::AsTimed,
        filters: Filters::default(),
        colors: None,
        effects: Effects::default(),
        buffering: false,
        network: false,
    }
}

#[test]
fn shows_the_file_its_streams_and_how_they_play() {
    let info = MediaInfo {
        duration: Some(60.0),
        has_video: true,
        has_audio: true,
        frame_rate: Some(30_000.0 / 1001.0),
        video_codec: Some("h264".to_owned()),
        audio_codec: Some("aac".to_owned()),
        hardware: Some("VideoToolbox"),
        container: ContainerDetails {
            format: "QuickTime / MOV".to_owned(),
            bit_rate: Some(2_500_000),
        },
        video_details: Some(VideoDetails {
            profile: Some("High".to_owned()),
            coded_size: (1280, 720),
            pixel_format: Some("yuv420p"),
            matrix: Some("bt709"),
            primaries: Some("bt709"),
            transfer: Some("bt709"),
            full_range: Some(false),
            ycbcr: None,
            bit_rate: Some(2_300_000),
            interlaced: false,
            dolby_vision: None,
            enhancement: None,
            developed: None,
        }),
        audio_details: Some(AudioDetails {
            profile: Some("LC".to_owned()),
            sample_rate: 48_000,
            channels: 2,
            layout: Some("stereo".to_owned()),
            sample_format: Some("fltp"),
            center: false,
            bits: None,
            bit_rate: Some(128_000),
        }),
        ..MediaInfo::default()
    };
    let sections = sections(&facts(&info));
    let rows: Vec<String> = sections
        .iter()
        .flat_map(|(_, rows)| rows)
        .map(|(label, value)| format!("{label}: {value}"))
        .collect();
    assert_eq!(
        rows,
        [
            "File: /media/clip.mp4",
            "Format: QuickTime / MOV · 2.5 Mb/s",
            "Time: 0:12.0 / 1:00.0",
            "Read: 1.2 s",
            "Video: h264 High · 1280×720 · yuv420p · 29.97 fps · 2.3 Mb/s",
            "Color: bt709 · bt709 · bt709 · video range",
            "Decoder: VideoToolbox → 1280×720 GPU surface",
            "Shown: 30 fps · 2 dropped · +4 ms vs clock",
            "Queued: 8 frames",
            "Audio: aac LC · 48 kHz · stereo · fltp · 128 kb/s",
            "Output: 48 kHz stereo · 0.50 s queued",
            "Delay: +0.00 s",
        ]
    );
    let topics: Vec<Topic> = sections.iter().map(|&(topic, _)| topic).collect();
    assert_eq!(topics, [Topic::File, Topic::Video, Topic::Audio]);
}

#[test]
fn hdr_and_live_streams_say_so() {
    let info = MediaInfo {
        live: true,
        has_video: true,
        video_codec: Some("hevc".to_owned()),
        video_details: Some(VideoDetails {
            coded_size: (3840, 2160),
            transfer: Some("smpte2084"),
            primaries: Some("bt2020"),
            ..VideoDetails::default()
        }),
        ..MediaInfo::default()
    };
    let mut facts = facts(&info);
    facts.network = true;
    facts.buffering = true;
    let rows: Vec<String> = sections(&facts)
        .into_iter()
        .flat_map(|(_, rows)| rows)
        .map(|(label, value)| format!("{label}: {value}"))
        .collect();
    assert!(rows.contains(&"Time: 0:12.0 · live".to_owned()));
    assert!(rows.contains(&"Downloaded: 1.2 s · buffering".to_owned()));
    assert!(rows.contains(&"Color: HDR PQ · bt2020".to_owned()));
}

#[test]
fn prores_raw_says_how_its_stored_and_what_it_develops_into() {
    let raw = VideoDetails {
        coded_size: (4112, 2176),
        pixel_format: Some("bayer_rggb16le"),
        transfer: Some("linear"),
        ..VideoDetails::default()
    };
    let rows = |video_details| {
        let info = MediaInfo {
            has_video: true,
            video_codec: Some("prores_raw".to_owned()),
            video_details: Some(video_details),
            ..MediaInfo::default()
        };
        sections(&facts(&info))
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .map(|(label, value)| format!("{label}: {value}"))
            .filter(|row| {
                row.starts_with("Video") || row.starts_with("Color") || row.starts_with("Developed")
            })
            .collect::<Vec<_>>()
    };
    let stored = [
        "Video: prores_raw · 4112×2176 · bayer_rggb16le",
        "Color: linear",
    ];
    assert_eq!(rows(raw.clone()), stored, "till a frame's developed");
    let developed = VideoDetails {
        developed: Some(Developed {
            width: 4096,
            height: 2160,
            pixel_format: "yuv420p10le",
            bit_depth: 10,
            matrix: "bt2020nc",
            primaries: "bt2020",
            transfer: "smpte2084",
            range: "limited",
            hdr: "HDR10",
            max_cll: 2384,
        }),
        ..raw
    };
    assert_eq!(
        rows(developed),
        [
            stored[0],
            stored[1],
            "Developed: 4096×2160 · yuv420p10le · HDR PQ · bt2020 · bt2020nc · video range · \
             MaxCLL 2384 nits",
        ]
    );
}

/// The video says how its frames are deinterlaced, deblocked and debanded,
/// after what they are and before how they're decoded; nothing where they
/// aren't.
#[test]
fn says_how_frames_are_filtered_where_they_are() {
    let info = MediaInfo {
        has_video: true,
        video_codec: Some("mpeg2video".to_owned()),
        video_details: Some(VideoDetails {
            coded_size: (720, 480),
            ..VideoDetails::default()
        }),
        ..MediaInfo::default()
    };
    let rows = |deinterlace, deblock, deband| {
        let facts = Facts {
            filters: Filters {
                deinterlace,
                deblock,
                deband,
            },
            ..facts(&info)
        };
        let (_, rows) = sections(&facts)
            .into_iter()
            .find(|&(topic, _)| topic == Topic::Video)
            .unwrap();
        rows.into_iter()
            .map(|(label, value)| format!("{label}: {value}"))
            .take(2)
            .collect::<Vec<_>>()
    };
    let video = "Video: mpeg2video · 720×480";
    let decoder = "Decoder: software → 1280×720 GPU surface";
    assert_eq!(rows(false, Deblock::Off, Deband::Off), [video, decoder]);
    assert_eq!(
        rows(true, Deblock::Off, Deband::Off),
        [video, "Filters: deinterlaced"]
    );
    assert_eq!(
        rows(false, Deblock::Light, Deband::Off),
        [video, "Filters: deblocked lightly"]
    );
    assert_eq!(
        rows(false, Deblock::Off, Deband::Strong),
        [video, "Filters: debanded strongly"]
    );
    assert_eq!(
        rows(true, Deblock::Strong, Deband::Light),
        [
            video,
            "Filters: deinterlaced · deblocked strongly · debanded lightly"
        ]
    );
}

/// The sound says its effects, after what it's played as: nothing where none
/// is on, nor a boost of a center channel it doesn't have.
#[test]
fn says_the_sounds_effects_where_they_change_it() {
    let effects = |center, night_mode, dialogue_boost| {
        let info = MediaInfo {
            audio_codec: Some("ac3".to_owned()),
            audio_details: Some(AudioDetails {
                center,
                ..AudioDetails::default()
            }),
            ..MediaInfo::default()
        };
        let facts = Facts {
            effects: Effects {
                night_mode,
                dialogue_boost,
                ..Effects::default()
            },
            ..facts(&info)
        };
        sections(&facts)
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .find(|&(label, _)| label == "Effects")
            .map(|(_, value)| value)
    };
    assert_eq!(effects(true, false, false), None);
    assert_eq!(effects(true, true, false).unwrap(), "Night Mode");
    assert_eq!(
        effects(true, true, true).unwrap(),
        "Night Mode · Dialogue Boost"
    );
    assert_eq!(effects(false, true, true).unwrap(), "Night Mode");
    assert_eq!(effects(false, false, true), None);
}

/// A file with this loudness.
fn with_loudness(loudness: f32) -> MediaInfo {
    MediaInfo {
        tracks: vec![Track {
            index: 1,
            kind: TrackKind::Audio,
            language: None,
            title: None,
            codec: "flac".to_owned(),
            format: None,
            default: true,
            forced: false,
            hearing_impaired: false,
            file: None,
            class: None,
            loudness: Some(loudness),
            captions: None,
        }],
        audio_track: Some(1),
        ..MediaInfo::default()
    }
}

/// Playing every file at the same loudness, it says the file's own.
#[test]
fn says_the_loudness_of_the_sound_once_its_known() {
    let sound = AudioDetails::default();
    let same = Effects {
        same_loudness: true,
        ..Effects::default()
    };
    let unknown = MediaInfo::default();
    let known = with_loudness(-9.26);
    let row = |info| effects_row(same, &sound, info).unwrap();
    assert_eq!(row(&known), "Same Loudness (-9.3 LUFS)");
    assert_eq!(row(&unknown), "Same Loudness (not known yet)");
    assert_eq!(effects_row(Effects::default(), &sound, &known), None);
    let mut equalized = same;
    equalized.equalizer.on = true;
    assert_eq!(
        effects_row(equalized, &sound, &known).unwrap(),
        "Same Loudness (-9.3 LUFS) · Equalizer"
    );
}

/// A live stream plays its pauses as long as they are.
#[test]
fn says_its_silence_is_skipped_but_not_a_live_streams() {
    let skips = Effects {
        skip_silence: true,
        ..Effects::default()
    };
    let row = |live| {
        let info = MediaInfo {
            live,
            ..MediaInfo::default()
        };
        effects_row(skips, &AudioDetails::default(), &info)
    };
    assert_eq!(row(false).unwrap(), "Skip Silence");
    assert_eq!(row(true), None);
}

#[test]
fn says_the_subtitles_speed_where_theyre_sped_up_or_slowed_down() {
    use media::fitting::speeds;

    let info = MediaInfo {
        tracks: vec![Track {
            index: 2,
            kind: TrackKind::Subtitle,
            language: Some("eng".to_owned()),
            title: None,
            codec: "subrip".to_owned(),
            format: None,
            default: false,
            forced: false,
            hearing_impaired: false,
            file: None,
            class: None,
            loudness: None,
            captions: None,
        }],
        subtitle_track: Some(2),
        ..MediaInfo::default()
    };
    let subtitles = |speed| {
        let facts = Facts {
            subtitle_delay: -0.5,
            subtitle_speed: speed,
            ..facts(&info)
        };
        let sections = sections(&facts);
        let (_, rows) = sections
            .into_iter()
            .find(|&(topic, _)| topic == Topic::Subtitles)
            .unwrap();
        rows.into_iter()
            .skip(1)
            .map(|(label, value)| format!("{label}: {value}"))
            .collect::<Vec<_>>()
    };
    assert_eq!(subtitles(Speed::AsTimed), ["Delay: -0.5 s"]);
    let pal = speeds()
        .into_iter()
        .find(|speed| matches!(speed, Speed::Rates { from: "25", .. }))
        .unwrap();
    assert_eq!(subtitles(pal), ["Delay: -0.5 s", "Speed: 25 → 23.976 fps"]);
}

/// Read as another color format, the video says which, beside what its label
/// says.
#[test]
fn says_what_color_format_the_video_is_read_as() {
    let info = MediaInfo {
        has_video: true,
        video_details: Some(VideoDetails::default()),
        ..MediaInfo::default()
    };
    let read_as = |colors| {
        let facts = Facts {
            colors,
            ..facts(&info)
        };
        (sections(&facts).into_iter())
            .flat_map(|(_, rows)| rows)
            .find(|(label, _)| *label == "Read as")
            .map(|(_, value)| value)
    };
    assert_eq!(read_as(None), None);
    assert_eq!(read_as(Some(ColorFormat::HdrP3)).as_deref(), Some("HDR P3"));
}
