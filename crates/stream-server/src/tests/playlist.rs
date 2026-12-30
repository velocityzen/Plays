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
        master(std::slice::from_ref(&variant), Some(&subtitles)),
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
        let playlist = master(&[variant(hdr)], None);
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
        master(std::slice::from_ref(&variant), None).contains(
            "BANDWIDTH=20000000,CODECS=\"hvc1.2.4.L150.B0,ec-3\",\
             SUPPLEMENTAL-CODECS=\"dvh1.08.07/db1p\",VIDEO-RANGE=PQ,"
        ),
        "{}",
        master(std::slice::from_ref(&variant), None)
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

/// A name is found once for each key, no more than the most kept at
/// once; one not found isn't kept, but looked for again.
#[test]
fn a_name_is_found_once_for_each_key() {
    let names = Names::default();
    let found = std::cell::Cell::new(0);
    let name = |named: Option<&str>| {
        found.set(found.get() + 1);
        named.map(String::from)
    };
    assert_eq!(
        names.named(1, || name(Some("avc1"))).as_deref(),
        Some("avc1")
    );
    let again = names.named(1, || name(Some("other")));
    assert_eq!(again.as_deref(), Some("avc1"), "kept");
    assert_eq!(found.get(), 1);
    assert_eq!(names.named(2, || name(None)), None);
    let again = names.named(2, || name(Some("hvc1")));
    assert_eq!(again.as_deref(), Some("hvc1"), "looked for again");
    assert_eq!(found.get(), 3);
    for key in 3..MAX_NAMED as u32 + 3 {
        names.named(key, || name(Some("x")));
        assert!(lock(&names.0).len() <= MAX_NAMED);
    }
    let last = MAX_NAMED as u32 + 2;
    assert_eq!(names.named(last, || name(None)).as_deref(), Some("x"));
}

/// An encoded video's codec is named as it was named before for what it's
/// encoded as, without opening an encoder; one no encoder names isn't
/// named, nor kept; copied video isn't named.
#[test]
fn an_encoded_videos_codec_is_named_once_for_what_its_encoded_as() {
    let encoders = Encoders::default();
    let plan = |bit_rate| VideoPlan::Encode {
        stream: 0,
        from: VideoCodec::H264,
        to: VideoCodec::H264,
        encoder: "an encoder there's none of",
        width: 64,
        height: 48,
        ten_bit: false,
        hdr: None,
        bit_rate,
        fitted: None,
        composed: false,
        halved: 0,
    };
    let key = |bit_rate| {
        let rate = Some((25_000, 1000));
        (
            "an encoder there's none of",
            VideoCodec::H264,
            (64, 48),
            false,
            bit_rate,
            rate,
        )
    };
    assert_eq!(encoded_video(&plan(1_234_567), Some(25.0), &encoders), None);
    assert!(
        !lock(&encoders.names.0).contains_key(&key(1_234_567)),
        "not kept"
    );

    lock(&encoders.names.0).insert(key(7_654_321), "avc1.kept".into());
    let named = encoded_video(&plan(7_654_321), Some(25.0), &encoders);
    assert_eq!(named.as_deref(), Some("avc1.kept"), "no encoder opened");
    assert_eq!(
        encoded_video(&plan(7_654_321), Some(30.0), &encoders),
        None,
        "another rate"
    );
    assert_eq!(encoded_video(&plan(7_654_322), Some(25.0), &encoders), None);
    let copied = VideoPlan::Copy {
        stream: 0,
        codec: VideoCodec::H264,
        dolby_vision: false,
    };
    assert_eq!(encoded_video(&copied, Some(25.0), &encoders), None);
    // Another set has none of its names.
    let others = Encoders::default();
    assert_eq!(encoded_video(&plan(7_654_321), Some(25.0), &others), None);
}

/// The clip, opened, and what it holds.
fn clip() -> (Input, MediaInfo) {
    crate::init();
    let path =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.mp4");
    let source = crate::Source::File(path);
    let input = crate::media::Opener::default()
        .open(&source, std::sync::Arc::default())
        .expect("the fixture");
    let info = MediaInfo::read(&input, &source.location());
    (input, info)
}

/// Media sent as `video` and `audio` say.
fn sent(video: VideoPlan, audio: Option<AudioPlan>) -> Plan {
    Plan {
        delivery: crate::plan::Delivery::Hls(Segments::Ts),
        video: Some(video),
        audio,
        subtitles: None,
        audio_delay: 0.0,
        effects: None,
        adjustments: None,
        tone: ::hdr::ToneMapping::default(),
        filters: filters::Filters::default(),
    }
}

/// The clip's video re-encoded at `bit_rate` by `encoder`, to 64 × 48.
fn encoded(encoder: &'static str, bit_rate: u64, hdr: Option<Hdr>) -> VideoPlan {
    VideoPlan::Encode {
        stream: 0,
        from: VideoCodec::H264,
        to: VideoCodec::H264,
        encoder,
        width: 64,
        height: 48,
        ten_bit: false,
        hdr,
        bit_rate,
        fitted: None,
        composed: false,
        halved: 0,
    }
}

/// The clip's sound re-encoded to `to` at `bit_rate`.
fn sound_encoded(to: AudioCodec, bit_rate: u64) -> AudioPlan {
    AudioPlan::Encode {
        stream: 1,
        from: AudioCodec::Aac,
        to,
        channels: 2,
        sample_rate: 48_000,
        bit_rate,
    }
}

/// What re-encoded media's master playlist says: twice the video's bit
/// rate and the sound's, a tenth more, each codec named, the size it's
/// encoded at, the clip's rate and the HDR it's encoded to. Where its
/// video's codec can't be named, none is, nor a list without it.
#[test]
fn re_encoded_medias_variant_says_what_it_is_encoded_as() {
    let (input, info) = clip();
    let rate = info.video(0).and_then(|video| video.frame_rate);
    let key = (
        "a named encoder",
        VideoCodec::H264,
        (64, 48),
        false,
        3_333_333,
        rate.map(|rate| ((rate * 1000.0).round() as i32, 1000)),
    );
    let encoders = Encoders::default();
    lock(&encoders.names.0).insert(key, "avc1.named".into());
    let video = encoded("a named encoder", 3_333_333, Some(Hdr::Hdr10));

    let aac = sent(video.clone(), Some(sound_encoded(AudioCodec::Aac, 128_000)));
    let said = variant(&input, &info, &aac, &encoders);
    assert_eq!(said.bandwidth, (3_333_333 * 2 + 128_000) * 11 / 10);
    assert_eq!(said.codecs.as_deref(), Some("avc1.named,mp4a.40.2"));
    assert_eq!(said.resolution, Some((64, 48)));
    assert_eq!(said.frame_rate, rate);
    assert_eq!(said.hdr, Some(Hdr::Hdr10));
    assert_eq!(said.supplemental, None);
    for (to, named) in [(AudioCodec::Ac3, "ac-3"), (AudioCodec::Eac3, "ec-3")] {
        let said = variant(
            &input,
            &info,
            &sent(video.clone(), Some(sound_encoded(to, 1))),
            &encoders,
        );
        assert_eq!(said.codecs, Some(format!("avc1.named,{named}")));
    }

    let unnamed = encoded("an encoder there's none of", 3_333_333, None);
    let sound = sound_encoded(AudioCodec::Aac, 128_000);
    let said = variant(
        &input,
        &info,
        &sent(unnamed, Some(sound)),
        &Encoders::default(),
    );
    assert_eq!(
        said.codecs, None,
        "none, as the sound's alone would mislead"
    );
    assert_eq!(said.bandwidth, (3_333_333 * 2 + 128_000) * 11 / 10);
    assert_eq!(said.hdr, None);
}

/// What copied media's master playlist says: the file's bit rate, a
/// tenth more, the codecs it has, at its size and rate, SDR.
#[test]
fn copied_medias_variant_says_what_the_file_has() {
    let (input, info) = clip();
    let copied = VideoPlan::Copy {
        stream: 0,
        codec: VideoCodec::H264,
        dolby_vision: false,
    };
    let audio = AudioPlan::Copy {
        stream: 1,
        codec: AudioCodec::Aac,
    };
    let said = variant(
        &input,
        &info,
        &sent(copied, Some(audio)),
        &Encoders::default(),
    );
    let file = info.bit_rate.unwrap_or(8_000_000);
    assert_eq!(said.bandwidth, file * 11 / 10);
    let codecs = said.codecs.expect("both named");
    let (video, sound) = codecs.split_once(',').expect("two");
    assert!(
        video.starts_with("avc1.") && sound.starts_with("mp4a."),
        "{codecs}"
    );
    let shown = info.video(0).unwrap();
    assert_eq!(said.resolution, Some((shown.width, shown.height)));
    assert_eq!((said.frame_rate, said.hdr), (shown.frame_rate, None));
}

/// The master playlist lists each version of the video, the cast's own
/// first at `video.m3u8`, then lighter ones under their numbers, each
/// with the subtitles, which it lists once.
#[test]
fn lists_each_version_of_the_video_with_a_playlist_of_its_own() {
    let variant = |height: u32, rate: f64| Variant {
        bandwidth: u64::from(height) * 10_000,
        codecs: Some("avc1.640028,mp4a.40.2".into()),
        supplemental: None,
        resolution: Some((height * 16 / 9, height)),
        frame_rate: Some(rate),
        hdr: None,
    };
    let variants = [variant(1080, 60.0), variant(1080, 30.0), variant(720, 60.0)];
    let subtitles = SubtitlesRendition {
        language: None,
        name: "Subtitles".into(),
    };
    let master = master(&variants, Some(&subtitles));
    assert_eq!(master.matches("#EXT-X-MEDIA:").count(), 1, "{master}");
    let lines: Vec<&str> = master
        .lines()
        .skip_while(|line| !line.starts_with("#EXT-X-STREAM-INF:"))
        .collect();
    let listed: Vec<(&str, &str)> = lines.chunks(2).map(|pair| (pair[0], pair[1])).collect();
    assert_eq!(
        listed,
        [
            (
                "#EXT-X-STREAM-INF:BANDWIDTH=10800000,CODECS=\"avc1.640028,mp4a.40.2\",\
                 RESOLUTION=1920x1080,FRAME-RATE=60.000,SUBTITLES=\"subs\",CLOSED-CAPTIONS=NONE",
                "video.m3u8"
            ),
            (
                "#EXT-X-STREAM-INF:BANDWIDTH=10800000,CODECS=\"avc1.640028,mp4a.40.2\",\
                 RESOLUTION=1920x1080,FRAME-RATE=30.000,SUBTITLES=\"subs\",CLOSED-CAPTIONS=NONE",
                "1/video.m3u8"
            ),
            (
                "#EXT-X-STREAM-INF:BANDWIDTH=7200000,CODECS=\"avc1.640028,mp4a.40.2\",\
                 RESOLUTION=1280x720,FRAME-RATE=60.000,SUBTITLES=\"subs\",CLOSED-CAPTIONS=NONE",
                "2/video.m3u8"
            ),
        ]
    );
}

/// Video re-encoded with its sound copied, as a ladder's versions are,
/// goes at the encoder's most and the sound's own bit rate, not the whole
/// file's: AC-3's most where the sound doesn't say its own.
#[test]
fn re_encoded_video_goes_with_its_copied_sounds_own_bit_rate() {
    let (input, mut info) = clip();
    let video = encoded("an encoder there's none of", 3_333_333, None);
    let copied = AudioPlan::Copy {
        stream: 1,
        codec: AudioCodec::Aac,
    };
    let sound = info.audio(1).and_then(|audio| audio.bit_rate);
    let sound = sound.expect("the clip's sound says its bit rate");
    let said = variant(
        &input,
        &info,
        &sent(video.clone(), Some(copied.clone())),
        &Encoders::default(),
    );
    assert_eq!(said.bandwidth, (3_333_333 * 2 + sound) * 11 / 10);
    if let crate::media::StreamKind::Audio(audio) = &mut info.streams[1].kind {
        audio.bit_rate = None;
    }
    let said = variant(
        &input,
        &info,
        &sent(video, Some(copied)),
        &Encoders::default(),
    );
    assert_eq!(said.bandwidth, (3_333_333 * 2 + 640_000) * 11 / 10);
}

/// A version is told in a log by its size, rate, codecs and bandwidth,
/// as far as they're known.
#[test]
fn tells_a_version_by_its_size_rate_codecs_and_bandwidth() {
    let variant = Variant {
        bandwidth: 13_700_000,
        codecs: Some("avc1.640028,mp4a.40.2".into()),
        supplemental: None,
        resolution: Some((1920, 1080)),
        frame_rate: Some(29.97),
        hdr: None,
    };
    assert_eq!(
        variant.to_string(),
        "1920x1080 at 29.970 fps in avc1.640028,mp4a.40.2, 13.7 Mbit/s at most"
    );
    let unknown = Variant {
        bandwidth: 128_000,
        codecs: None,
        resolution: None,
        frame_rate: None,
        ..variant
    };
    assert_eq!(unknown.to_string(), "of a size unknown, 0.1 Mbit/s at most");
}
