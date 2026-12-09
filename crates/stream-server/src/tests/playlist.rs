use super::*;

#[test]
fn names_avc_from_either_form() {
    assert_eq!(
        avc(&[1, 0x64, 0x00, 0x28, 0xff]).as_deref(),
        Some("avc1.640028")
    );
    let annex_b = [
        0, 0, 0, 1, 0x67, 0x4d, 0x40, 0x1f, 0xaa, 0, 0, 1, 0x68, 0xce,
    ];
    assert_eq!(avc(&annex_b).as_deref(), Some("avc1.4d401f"));
    assert_eq!(avc(&[]), None);
}

#[test]
fn names_hevc() {
    // Main profile, main tier, level 4.1, progressive and frame-only.
    let mut hvcc = vec![1, 0x01, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 123];
    hvcc.extend([0; 10]);
    assert_eq!(hevc(&hvcc).as_deref(), Some("hvc1.1.6.L123.90"));
    // Main 10, high tier, level 5.1, from a parameter set with an
    // emulation prevention byte among the compatibility flags.
    let sps = [
        0, 0, 1, 0x42, 0x01, 0x01, 0x22, 0x20, 0x00, 0x00, 0x03, 0x00, 0xb0, 0, 0, 0, 0, 0, 153,
    ];
    assert_eq!(hevc(&sps).as_deref(), Some("hvc1.2.4.H153.B0"));
}

#[test]
fn writes_a_master_playlist() {
    let variant = Variant {
        bandwidth: 2_000_000,
        codecs: Some("avc1.640028,mp4a.40.2".into()),
        supplemental: None,
        resolution: Some((1920, 1080)),
        frame_rate: Some(25.0),
        hdr: None,
    };
    let subtitles = SubtitlesRendition {
        language: Some("en".into()),
        name: "English".into(),
    };
    assert_eq!(
        master(&variant, Some(&subtitles)),
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n\
             #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"English\",LANGUAGE=\"en\",\
             DEFAULT=YES,AUTOSELECT=YES,FORCED=NO,URI=\"subs.m3u8\"\n\
             #EXT-X-STREAM-INF:BANDWIDTH=2000000,CODECS=\"avc1.640028,mp4a.40.2\",\
             RESOLUTION=1920x1080,FRAME-RATE=25.000,SUBTITLES=\"subs\",CLOSED-CAPTIONS=NONE\n\
             video.m3u8\n"
    );
}

/// HDR's `VIDEO-RANGE`, without which an Apple TV plays none of it: PQ for
/// HDR10 and Dolby Vision, HLG for HLG, and none for SDR, its default.
#[test]
fn names_the_range_of_hdr_video() {
    let variant = |hdr| Variant {
        bandwidth: 20_000_000,
        codecs: Some("hvc1.2.4.L150.B0".into()),
        supplemental: None,
        resolution: Some((3840, 2160)),
        frame_rate: Some(24.0),
        hdr,
    };
    let stream_info = |hdr| {
        let playlist = master(&variant(hdr), None);
        let line = playlist
            .lines()
            .find(|line| line.starts_with("#EXT-X-STREAM-INF:"));
        line.unwrap().to_owned()
    };
    for (hdr, range) in [
        (Hdr::Hdr10, "PQ"),
        (Hdr::DolbyVision, "PQ"),
        (Hdr::Hlg, "HLG"),
    ] {
        assert_eq!(
            stream_info(Some(hdr)),
            format!(
                "#EXT-X-STREAM-INF:BANDWIDTH=20000000,CODECS=\"hvc1.2.4.L150.B0\",\
                 RESOLUTION=3840x2160,FRAME-RATE=24.000,VIDEO-RANGE={range},\
                 CLOSED-CAPTIONS=NONE"
            )
        );
    }
    assert!(!stream_info(None).contains("VIDEO-RANGE"));
}

#[test]
fn lists_a_files_segments() {
    let timeline = Timeline {
        starts: vec![0.0, 6.0],
        end: 10.5,
        keyframes: None,
        forced: Vec::new(),
    };
    assert_eq!(
        vod(&timeline, Extent::Whole, Segments::Fmp4),
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:0\n\
             #EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-MAP:URI=\"init.mp4\"\n\
             #EXTINF:6.000,\n0.m4s\n#EXTINF:4.500,\n1.m4s\n#EXT-X-ENDLIST\n"
    );
}

/// While its keyframes are found, an event playlist lists those found as
/// they're found, saying its target throughout, and ends once all are.
#[test]
fn lists_a_files_segments_as_they_are_found() {
    let timeline = Timeline {
        starts: vec![0.0, 6.0, 13.0],
        end: 13.0,
        keyframes: None,
        forced: Vec::new(),
    };
    let found = |listed, ended| Extent::Found {
        listed,
        ended,
        target: 30,
    };
    let head = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:30\n#EXT-X-MEDIA-SEQUENCE:0\n\
                #EXT-X-PLAYLIST-TYPE:EVENT\n#EXT-X-START:TIME-OFFSET=0\n";
    assert_eq!(
        vod(&timeline, found(2, false), Segments::Ts),
        format!("{head}#EXT-X-INDEPENDENT-SEGMENTS\n#EXTINF:6.000,\n0.ts\n#EXTINF:7.000,\n1.ts\n")
    );
    assert_eq!(
        subtitles(&timeline, found(2, false)),
        format!("{head}#EXTINF:6.000,\ns0.vtt\n#EXTINF:7.000,\ns1.vtt\n")
    );
    let ended = Timeline {
        end: 15.5,
        ..timeline
    };
    assert!(
        vod(&ended, found(3, true), Segments::Ts)
            .ends_with("1.ts\n#EXTINF:2.500,\n2.ts\n#EXT-X-ENDLIST\n")
    );
    assert!(subtitles(&ended, found(3, true)).ends_with("s2.vtt\n#EXT-X-ENDLIST\n"));
    assert!(Extent::Whole.last() && found(3, true).last());
    assert!(!found(2, false).last());
}

/// Parameters with a Dolby Vision configuration of `profile`, at `level`,
/// on a base layer of `compatibility`.
fn dolby_vision_of(profile: u8, level: u8, compatibility: u8) -> codec::Parameters {
    let mut parameters = codec::Parameters::new();
    // SAFETY: the parameters are ours; side data FFmpeg allocates, written
    // within its size, at the record's offsets.
    unsafe {
        let raw = parameters.as_mut_ptr();
        let made = ffmpeg::ffi::av_packet_side_data_new(
            &raw mut (*raw).coded_side_data,
            &raw mut (*raw).nb_coded_side_data,
            ffmpeg::ffi::AVPacketSideDataType::AV_PKT_DATA_DOVI_CONF,
            24,
            0,
        );
        assert!(!made.is_null());
        std::ptr::write_bytes((*made).data, 0, 24);
        for (at, value) in [(2, profile), (3, level), (4, 1), (6, 1), (7, compatibility)] {
            (*made).data.add(at).write(value);
        }
    }
    parameters
}

/// Dolby Vision is named `dvh1.PP.LL`, alone where its base layer shows
/// nothing without it, else beside the HDR10 (`db1p`) or HLG (`db4h`) it's
/// on; on SDR, or anything else, it isn't named.
#[test]
fn names_dolby_vision_alone_or_beside_its_base_layer() {
    assert_eq!(
        dolby_vision(&dolby_vision_of(5, 6, 0)),
        Some(("dvh1.05.06".into(), None))
    );
    assert_eq!(
        dolby_vision(&dolby_vision_of(8, 9, 1)),
        Some(("dvh1.08.09".into(), Some("db1p")))
    );
    assert_eq!(
        dolby_vision(&dolby_vision_of(8, 13, 4)),
        Some(("dvh1.08.13".into(), Some("db4h")))
    );
    assert_eq!(dolby_vision(&dolby_vision_of(8, 6, 2)), None);
    assert_eq!(dolby_vision(&codec::Parameters::new()), None);
}

/// Dolby Vision on a base layer goes in `SUPPLEMENTAL-CODECS`, after the
/// codecs it's beside.
#[test]
fn names_dolby_vision_beside_its_base_layers_codec() {
    let variant = Variant {
        bandwidth: 20_000_000,
        codecs: Some("hvc1.2.4.L150.B0,ec-3".into()),
        supplemental: Some("dvh1.08.07/db1p".into()),
        resolution: None,
        frame_rate: None,
        hdr: Some(Hdr::Hdr10),
    };
    assert!(
        master(&variant, None).contains(
            "BANDWIDTH=20000000,CODECS=\"hvc1.2.4.L150.B0,ec-3\",\
             SUPPLEMENTAL-CODECS=\"dvh1.08.07/db1p\",VIDEO-RANGE=PQ,"
        ),
        "{}",
        master(&variant, None)
    );
}

/// The target of segments `segment` seconds long in `playlist`.
fn target(playlist: &str) -> u64 {
    playlist
        .lines()
        .find_map(|line| line.strip_prefix("#EXT-X-TARGETDURATION:"))
        .unwrap()
        .parse()
        .unwrap()
}

/// A live playlist's target is the longest a segment is cut, the same
/// as its segments slide, whatever they last, and so in ones that list a
/// segment that long, or none.
#[test]
fn a_live_playlists_target_holds_as_its_segments_slide() {
    let window = |segments: &[(usize, f64)], ended| LiveWindow {
        segments: segments.to_vec(),
        ended,
    };
    let windows = [
        window(&[(0, 2.0), (1, 2.0)], false),
        window(&[(1, 2.0), (2, 9.6)], false),
        window(&[(2, 9.6), (3, 1.2)], false),
        window(&[(3, 1.2), (4, 2.0)], true),
        window(&[], true),
    ];
    for listed in &windows {
        let playlist = live(listed, Segments::Ts, 2.0);
        assert_eq!(target(&playlist), 10, "{playlist}");
    }
    let playlist = live(&windows[1], Segments::Fmp4, 2.0);
    assert!(playlist.contains("#EXT-X-MEDIA-SEQUENCE:1\n"), "{playlist}");
    assert!(playlist.contains("#EXTINF:9.600,\n2.m4s\n"), "{playlist}");
    assert!(!playlist.contains("#EXT-X-ENDLIST"));
    assert!(live(&windows[3], Segments::Ts, 2.0).ends_with("4.ts\n#EXT-X-ENDLIST\n"));

    assert_eq!(live_target(6.0), 30);
    assert_eq!(live_target(1.1), 6, "a part of a second is a whole one");
    assert_eq!(live_target(0.0), 1, "a second at the least");
}
