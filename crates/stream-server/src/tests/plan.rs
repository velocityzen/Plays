use super::*;
use crate::testing::encodes_here;

#[test]
fn fits_the_picture_in_even_numbers() {
    assert_eq!(fit_size(1920, 1080, None), (1920, 1080));
    assert_eq!(fit_size(3840, 2160, Some((1920, 1080))), (1920, 1080));
    assert_eq!(fit_size(1920, 800, Some((1280, 720))), (1280, 534));
    assert_eq!(fit_size(161, 121, None), (162, 122));
}

#[test]
fn fits_a_picture_of_another_shape_centered_in_even_numbers() {
    assert_eq!(fitted_in(4.0 / 3.0, (1920, 1080)), [240, 0, 1440, 1080]);
    assert_eq!(fitted_in(4.0 / 3.0, (1280, 720)), [160, 0, 960, 720]);
    assert_eq!(fitted_in(2.39, (1920, 1080)), [0, 138, 1920, 804]);
    // Its left and top even: a pixel more to the right where they can't
    // be both.
    assert_eq!(fitted_in(1.0, (726, 720)), [2, 0, 720, 720]);
    assert_eq!(fitted_in(1.0, (720, 726)), [0, 2, 720, 720]);
}

#[test]
fn pads_a_picture_of_another_shape_than_the_screen() {
    let wide = 16.0 / 9.0;
    let padded = |width, height, screen| {
        padded(width, height, screen)
            .map(|(width, height): (f64, f64)| (width.round(), height.round()))
    };
    assert_eq!(padded(1440.0, 1080.0, wide), Some((1920.0, 1080.0)));
    assert_eq!(padded(1920.0, 800.0, wide), Some((1920.0, 1080.0)));
    assert_eq!(padded(1080.0, 1440.0, 4.0 / 3.0), Some((1920.0, 1440.0)));
    // Within a hundredth of it, it's taken as its shape.
    assert_eq!(padded(1920.0, 1080.0, wide), None);
    assert_eq!(padded(1920.0, 1088.0, wide), None);
    assert_eq!(padded(1920.0, 1060.0, wide), Some((1920.0, 1080.0)));
    assert_eq!(padded(0.0, 0.0, wide), None);
    assert_eq!(padded(1440.0, 1080.0, 0.0), None);
    assert_eq!(padded(1440.0, 1080.0, f64::INFINITY), None);
}

/// A Matroska file of 720p `codec`, AAC stereo and bitmap subtitles.
fn with_pictures(codec: VideoCodec) -> MediaInfo {
    let stream = |index, kind| crate::media::StreamInfo {
        index,
        kind,
        language: None,
        title: None,
        default: false,
    };
    let video = VideoInfo {
        codec,
        width: 1280,
        height: 720,
        bit_depth: 8,
        frame_rate: Some(24.0),
        hdr: None,
        base_hdr: None,
        ipt: false,
        dolby_vision: None,
        picture: false,
        layer_only: false,
        own: Adjustments::default(),
        container_aspect: false,
    };
    let audio = crate::media::AudioInfo {
        codec: AudioCodec::Aac,
        channels: 2,
        sample_rate: 48_000,
    };
    MediaInfo {
        container: Container::Matroska,
        duration: Some(10.0),
        start: 0.0,
        bit_rate: None,
        streams: vec![
            stream(0, StreamKind::Video(video)),
            stream(1, StreamKind::Audio(audio)),
            stream(
                2,
                StreamKind::Subtitle {
                    text: false,
                    styled: false,
                },
            ),
        ],
    }
}

#[test]
fn re_encodes_video_for_bitmap_subtitles_where_it_can() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let pictures = SubtitleSource::Track(2);
    let planned = |media: &MediaInfo, profile: &Profile, subtitles: Option<&SubtitleSource>| {
        let request = CastRequest {
            subtitles: subtitles.cloned(),
            ..CastRequest::new(Source::File("film.mkv".into()), profile.clone())
        };
        plan(media, &request).unwrap()
    };

    let h264 = with_pictures(VideoCodec::H264);
    let drawn = planned(&h264, &Profile::default(), Some(&pictures));
    assert!(matches!(
        drawn.video,
        Some(VideoPlan::Encode {
            to: VideoCodec::H264,
            ..
        })
    ));
    assert_eq!(drawn.subtitles, Some(SubtitleSource::Track(2)));
    let plain = planned(&h264, &Profile::default(), None);
    assert!(matches!(plain.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(plain.subtitles, None);
    // One that plays the file itself gets it re-encoded for them too.
    let mkv = Profile {
        files: vec![Container::Matroska],
        ..Profile::default()
    };
    assert_eq!(planned(&h264, &mkv, None).delivery, Delivery::File);
    let drawn = planned(&h264, &mkv, Some(&pictures));
    assert_eq!(drawn.delivery, Delivery::Hls(Segments::Ts));
    assert_eq!(drawn.subtitles, Some(SubtitleSource::Track(2)));
    // Its forced events alone, as it is.
    let forced = SubtitleSource::Forced(2);
    let drawn = planned(&h264, &mkv, Some(&forced));
    assert_eq!(drawn.delivery, Delivery::Hls(Segments::Ts));
    assert_eq!(drawn.subtitles, Some(forced));

    // A device that decodes nothing this computer encodes gets it copied.
    let vp9 = Profile {
        hls: Some(Segments::Fmp4),
        video: vec![VideoCodec::Vp9],
        ..Profile::default()
    };
    let copied = planned(&with_pictures(VideoCodec::Vp9), &vp9, Some(&pictures));
    assert!(matches!(
        copied.video,
        Some(VideoPlan::Copy {
            codec: VideoCodec::Vp9,
            ..
        })
    ));
    assert_eq!(copied.subtitles, None);
    assert_eq!(copied.delivery, Delivery::Hls(Segments::Fmp4));

    // Sound alone has nothing to draw them in, and goes as it would.
    let mut sound = with_pictures(VideoCodec::H264);
    sound.container = Container::Mp4;
    sound.streams.remove(0);
    let alone = planned(&sound, &Profile::default(), Some(&pictures));
    assert_eq!(alone.delivery, Delivery::File);
    assert_eq!(alone.subtitles, None);

    // A file's are drawn in as the media's are; a file of text isn't.
    let file = SubtitleSource::Bitmaps {
        path: "film.sup".into(),
        stream: 0,
        forced: false,
    };
    let drawn = planned(&h264, &Profile::default(), Some(&file));
    assert!(matches!(drawn.video, Some(VideoPlan::Encode { .. })));
    assert_eq!(drawn.subtitles, Some(file.clone()));
    assert_eq!(drawn.describe(), "re-encoded to H.264, subtitles drawn in");
    assert_eq!(
        planned(&sound, &Profile::default(), Some(&file)).subtitles,
        None
    );
    let forced = SubtitleSource::Bitmaps {
        path: "film.sup".into(),
        stream: 0,
        forced: true,
    };
    let drawn = planned(&h264, &Profile::default(), Some(&forced));
    assert_eq!(drawn.subtitles, Some(forced));
    let text = SubtitleSource::File {
        path: "film.srt".into(),
        stream: 0,
        encoding: None,
        class: None,
    };
    let beside = planned(&h264, &Profile::default(), Some(&text));
    assert!(matches!(beside.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(beside.subtitles, None);
}

/// Text subtitles drawn as the app draws them, always, if so.
fn text_drawing(always: bool) -> crate::TextDrawing {
    let cx = gpui::TestAppContext::with_native_text();
    crate::TextDrawing {
        text_system: cx.update(|cx| cx.text_system().clone()),
        style: subtitles::SubtitleStyle::default(),
        font: "Helvetica".into(),
        always,
    }
}

#[test]
fn draws_text_subtitles_into_video_re_encoded_anyway_or_always() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let words = SubtitleSource::Track(2);
    let planned = |media: &MediaInfo,
                   profile: &Profile,
                   subtitles: &SubtitleSource,
                   text: Option<crate::TextDrawing>| {
        let request = CastRequest {
            subtitles: Some(subtitles.clone()),
            text,
            ..CastRequest::new(Source::File("film.mkv".into()), profile.clone())
        };
        plan(media, &request).unwrap()
    };
    let with_words = |codec| {
        let mut media = with_pictures(codec);
        media.streams[2].kind = StreamKind::Subtitle {
            text: true,
            styled: false,
        };
        media
    };
    let (h264, hevc) = (with_words(VideoCodec::H264), with_words(VideoCodec::Hevc));
    let (anyway, always) = (Some(text_drawing(false)), Some(text_drawing(true)));
    let h264_only = Profile {
        video: vec![VideoCodec::H264],
        ..Profile::default()
    };

    // Re-encoded anyway: drawn in, where they're drawn at all.
    let drawn = planned(&hevc, &h264_only, &words, anyway.clone());
    assert!(matches!(drawn.video, Some(VideoPlan::Encode { .. })));
    assert_eq!(drawn.subtitles, Some(words.clone()));
    assert_eq!(drawn.describe(), "re-encoded to H.264, subtitles drawn in");
    assert_eq!(planned(&hevc, &h264_only, &words, None).subtitles, None);
    // Copied: beside it, unless they're always drawn in.
    let beside = planned(&h264, &Profile::default(), &words, anyway.clone());
    assert!(matches!(beside.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(beside.subtitles, None);
    let drawn = planned(&h264, &Profile::default(), &words, always.clone());
    assert!(matches!(drawn.video, Some(VideoPlan::Encode { .. })));
    assert_eq!(drawn.subtitles, Some(words.clone()));
    // A file's and captions, as the media's own are.
    let file = SubtitleSource::File {
        path: "film.srt".into(),
        stream: 0,
        encoding: None,
        class: None,
    };
    let captions = SubtitleSource::Captions(0, subtitles::captions::Kind::Cea608);
    for text in [file, captions] {
        let drawn = planned(&h264, &Profile::default(), &text, always.clone());
        assert_eq!(drawn.subtitles, Some(text.clone()));
        let beside = planned(&h264, &Profile::default(), &text, anyway.clone());
        assert_eq!(beside.subtitles, None);
    }
    // Nor re-encoded for what's neither: a track of video.
    let video = planned(
        &h264,
        &Profile::default(),
        &SubtitleSource::Track(0),
        always.clone(),
    );
    assert!(matches!(video.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(video.subtitles, None);
    // Bitmaps are drawn in however text is.
    let pictures = with_pictures(VideoCodec::H264);
    let drawn = planned(&pictures, &Profile::default(), &words, anyway.clone());
    assert_eq!(drawn.subtitles, Some(words.clone()));
    // Nothing this computer encodes plays there, or there's no video.
    let vp9 = Profile {
        hls: Some(Segments::Fmp4),
        video: vec![VideoCodec::Vp9],
        ..Profile::default()
    };
    let copied = planned(&with_words(VideoCodec::Vp9), &vp9, &words, always.clone());
    assert!(matches!(copied.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(copied.subtitles, None);
    let mut sound = with_words(VideoCodec::H264);
    sound.container = Container::Mp4;
    sound.streams.remove(0);
    let sound_words = SubtitleSource::Track(1);
    assert_eq!(
        planned(&sound, &Profile::default(), &sound_words, always.clone()).subtitles,
        None
    );

    // Re-encoded for keyframes too far apart, drawn in.
    let request = CastRequest {
        subtitles: Some(words.clone()),
        text: anyway,
        ..CastRequest::new(Source::File("film.mkv".into()), Profile::default())
    };
    let mut plan = plan(&h264, &request).unwrap();
    assert_eq!(plan.subtitles, None);
    re_encode_video(&mut plan, &h264, &request).unwrap();
    assert_eq!(plan.subtitles, Some(words));
}

#[test]
fn draws_in_text_subtitles_a_device_cant_show_as_here() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let words = SubtitleSource::Track(2);
    let planned = |media: &MediaInfo,
                   profile: &Profile,
                   subtitles: &SubtitleSource,
                   text: Option<crate::TextDrawing>| {
        let request = CastRequest {
            subtitles: Some(subtitles.clone()),
            text,
            ..CastRequest::new(Source::File("film.mkv".into()), profile.clone())
        };
        plan(media, &request).unwrap()
    };
    let with_words = |codec, styled| {
        let mut media = with_pictures(codec);
        media.streams[2].kind = StreamKind::Subtitle { text: true, styled };
        media
    };
    let (plain, styled) = (
        with_words(VideoCodec::H264, false),
        with_words(VideoCodec::H264, true),
    );
    let anyway = Some(text_drawing(false));
    let dlna = Profile {
        text_subtitles: false,
        ..Profile::default()
    };
    let drawn_in = |plan: &Plan, subtitles: &SubtitleSource| {
        matches!(plan.video, Some(VideoPlan::Encode { .. }))
            && plan.subtitles.as_ref() == Some(subtitles)
    };
    let beside = |plan: &Plan| {
        matches!(plan.video, Some(VideoPlan::Copy { .. })) && plan.subtitles.is_none()
    };

    // Styled ones, re-encoding the video for them.
    let plan = planned(&styled, &Profile::default(), &words, anyway.clone());
    assert!(drawn_in(&plan, &words), "{plan:?}");
    assert_eq!(plan.describe(), "re-encoded to H.264, subtitles drawn in");
    // Any to a device that shows none it's given.
    let plan = planned(&plain, &dlna, &words, anyway.clone());
    assert!(drawn_in(&plan, &words), "{plan:?}");
    // Plain ones to one that shows them go beside it, as they do where
    // they can't be drawn.
    let plan = planned(&plain, &Profile::default(), &words, anyway.clone());
    assert!(beside(&plan), "{plan:?}");
    let plan = planned(&styled, &dlna, &words, None);
    assert!(beside(&plan), "{plan:?}");
    let vp9 = Profile {
        hls: Some(Segments::Fmp4),
        video: vec![VideoCodec::Vp9],
        text_subtitles: false,
        ..Profile::default()
    };
    let plan = planned(
        &with_words(VideoCodec::Vp9, true),
        &vp9,
        &words,
        anyway.clone(),
    );
    assert!(beside(&plan), "{plan:?}");

    // A file's, by what it holds.
    let folder = std::env::temp_dir()
        .join("plays-stream-server-tests")
        .join("plan-styled");
    std::fs::create_dir_all(&folder).unwrap();
    let file = |name: &str, text: &str| {
        let path = folder.join(name);
        std::fs::write(&path, text).unwrap();
        SubtitleSource::File {
            path,
            stream: 0,
            encoding: None,
            class: None,
        }
    };
    let ass = file(
        "film.ass",
        "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontsize\n\
         Style: Default,20\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, \
         MarginR, MarginV, Effect, Text\n\
         Dialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,{\\c&H00FFFF&}Hi\n",
    );
    let srt = file("film.srt", "1\n00:00:00,000 --> 00:00:01,000\nHi\n");
    let plan = planned(&plain, &Profile::default(), &ass, anyway.clone());
    assert!(drawn_in(&plan, &ass), "{plan:?}");
    let plan = planned(&plain, &Profile::default(), &srt, anyway.clone());
    assert!(beside(&plan), "{plan:?}");
    let plan = planned(&plain, &dlna, &srt, anyway);
    assert!(drawn_in(&plan, &srt), "{plan:?}");
}

#[test]
fn re_encodes_video_for_adjustments_at_the_size_it_shows() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let h264 = with_pictures(VideoCodec::H264);
    let turned = Adjustments {
        turns: 1,
        ..Adjustments::default()
    };
    let request = |profile: Profile, adjustments| CastRequest {
        adjustments,
        ..CastRequest::new(Source::File("film.mkv".into()), profile)
    };
    let mkv = Profile {
        files: vec![Container::Matroska],
        max_size: None,
        ..Profile::default()
    };
    let plain = plan(&h264, &request(mkv.clone(), None)).unwrap();
    assert_eq!(plain.delivery, Delivery::File);
    assert_eq!(plain.adjustments, None);

    let adjusted = plan(&h264, &request(mkv, Some(turned))).unwrap();
    assert_eq!(adjusted.delivery, Delivery::Hls(Segments::Ts));
    assert!(matches!(
        adjusted.video,
        Some(VideoPlan::Encode {
            width: 720,
            height: 1280,
            ..
        })
    ));
    assert_eq!(adjusted.adjustments, Some(turned));
    // Fitted to the device on its side too.
    let small = Profile {
        max_size: Some((640, 640)),
        ..Profile::default()
    };
    let cropped = Adjustments {
        crop: Some(1.0),
        ..turned
    };
    let fitted = plan(&h264, &request(small, Some(cropped))).unwrap();
    assert!(matches!(
        fitted.video,
        Some(VideoPlan::Encode {
            width: 640,
            height: 640,
            ..
        })
    ));

    // Where it can't be re-encoded, it's copied as it is.
    let vp9 = Profile {
        hls: Some(Segments::Fmp4),
        video: vec![VideoCodec::Vp9],
        ..Profile::default()
    };
    let copied = plan(&with_pictures(VideoCodec::Vp9), &request(vp9, Some(turned))).unwrap();
    assert!(matches!(copied.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(copied.adjustments, None);
}

#[test]
fn re_encoding_video_for_its_keyframes_does_its_adjustments() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let h264 = with_pictures(VideoCodec::H264);
    let gamma = Adjustments {
        gamma: 1.5,
        ..Adjustments::default()
    };
    let mut request = CastRequest::new(Source::File("film.mkv".into()), Profile::default());
    let mut plan = plan(&h264, &request).unwrap();
    assert!(matches!(plan.video, Some(VideoPlan::Copy { .. })));
    request.adjustments = Some(gamma);
    re_encode_video(&mut plan, &h264, &request).unwrap();
    assert!(matches!(plan.video, Some(VideoPlan::Encode { .. })));
    assert_eq!(plan.adjustments, Some(gamma));
}

/// `with_pictures`' H.264, its file asking for `own`, a shape its
/// container alone gives if `container_aspect`.
fn shown_as(own: Adjustments, container_aspect: bool) -> MediaInfo {
    let mut media = with_pictures(VideoCodec::H264);
    if let StreamKind::Video(video) = &mut media.streams[0].kind {
        video.own = own;
        video.container_aspect = container_aspect;
    }
    media
}

/// A cast to `profile`, `adjustments` asked for.
fn asking(profile: Profile, adjustments: Option<Adjustments>) -> CastRequest {
    CastRequest {
        adjustments,
        ..CastRequest::new(Source::File("film.mkv".into()), profile)
    }
}

/// The size `plan` re-encodes its video at, if it does.
fn encoded(plan: &Plan) -> Option<(u32, u32)> {
    match plan.video {
        Some(VideoPlan::Encode { width, height, .. }) => Some((width, height)),
        _ => None,
    }
}

/// `with_pictures`' H.264, `width` × `height`.
fn sized(width: u32, height: u32) -> MediaInfo {
    let mut media = with_pictures(VideoCodec::H264);
    if let StreamKind::Video(video) = &mut media.streams[0].kind {
        video.width = width;
        video.height = height;
    }
    media
}

#[test]
fn re_encodes_video_of_another_shape_fitted_to_a_screen_that_stretches_it() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let stretches = Profile {
        fills: Some(16.0 / 9.0),
        ..Profile::default()
    };
    let fitted = |plan: &Plan| match plan.video {
        Some(VideoPlan::Encode {
            width,
            height,
            fitted,
            ..
        }) => Some(((width, height), fitted)),
        _ => None,
    };
    // 4:3 goes in 16:9, black either side of it.
    let four_three = plan(&sized(960, 720), &asking(stretches.clone(), None)).unwrap();
    assert_eq!(
        fitted(&four_three),
        Some(((1280, 720), Some([160, 0, 960, 720])))
    );
    assert_eq!(
        four_three.describe(),
        "re-encoded to H.264, fitted to the screen"
    );
    // Made smaller as it's fitted, where it's larger than the device takes.
    let large = plan(&sized(2880, 2160), &asking(stretches.clone(), None)).unwrap();
    assert_eq!(
        fitted(&large),
        Some(((1920, 1080), Some([240, 0, 1440, 1080])))
    );
    // Its shape, or a device that shows it in its own, and it goes as it is.
    let wide = plan(&sized(1280, 720), &asking(stretches.clone(), None)).unwrap();
    assert_eq!(fitted(&wide), None);
    let shown = plan(&sized(960, 720), &asking(Profile::default(), None)).unwrap();
    assert_eq!(fitted(&shown), None);
    // As it shows: turned on its side, it's fitted tall.
    let turned = Adjustments {
        turns: 1,
        ..Adjustments::default()
    };
    let tall = plan(&sized(1280, 720), &asking(stretches.clone(), Some(turned))).unwrap();
    assert_eq!(
        fitted(&tall),
        Some(((1920, 1080), Some([656, 0, 608, 1080])))
    );
    // Re-encoded anyway, it's fitted as well.
    let subtitled = CastRequest {
        subtitles: Some(SubtitleSource::Track(2)),
        ..asking(stretches, None)
    };
    let drawn = plan(&sized(960, 720), &subtitled).unwrap();
    assert_eq!(
        fitted(&drawn),
        Some(((1280, 720), Some([160, 0, 960, 720])))
    );
    assert_eq!(
        drawn.describe(),
        "re-encoded to H.264, fitted to the screen, subtitles drawn in"
    );
}

#[test]
fn re_encodes_turned_video_a_copy_would_show_sideways() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let own = Adjustments {
        turns: 3,
        ..Adjustments::default()
    };
    let turned = shown_as(own, false);
    // As it is, the device turns it.
    let mkv = Profile {
        files: vec![Container::Matroska],
        ..Profile::default()
    };
    assert_eq!(
        plan(&turned, &asking(mkv, None)).unwrap().delivery,
        Delivery::File
    );
    // Fragmented MP4 keeps its display matrix.
    let fmp4 = Profile {
        hls: Some(Segments::Fmp4),
        ..Profile::default()
    };
    let copied = plan(&turned, &asking(fmp4, None)).unwrap();
    assert_eq!(encoded(&copied), None);
    assert_eq!(copied.adjustments, None);
    // MPEG-TS, in HLS or a stream, has none: it's turned, and fitted to
    // the device on its side.
    let ts = plan(&turned, &asking(Profile::default(), None)).unwrap();
    assert_eq!(encoded(&ts), Some((608, 1080)));
    assert_eq!(ts.adjustments, Some(own));
    let streams = Profile {
        hls: None,
        stream: true,
        ..Profile::default()
    };
    let streamed = plan(&turned, &asking(streams, None)).unwrap();
    assert_eq!(streamed.delivery, Delivery::Stream);
    assert_eq!(encoded(&streamed), Some((608, 1080)));
    let mirrored = shown_as(
        Adjustments {
            mirrored: true,
            ..Adjustments::default()
        },
        false,
    );
    let ts = plan(&mirrored, &asking(Profile::default(), None)).unwrap();
    assert_eq!(encoded(&ts), Some((1280, 720)));
    // Nothing is done to one its file asks nothing of.
    let subtitled = CastRequest {
        subtitles: Some(SubtitleSource::Track(2)),
        ..asking(Profile::default(), None)
    };
    let drawn = plan(&with_pictures(VideoCodec::H264), &subtitled).unwrap();
    assert_eq!(encoded(&drawn), Some((1280, 720)));
    assert_eq!(drawn.adjustments, None);
    // Where it can't be re-encoded, it's copied as it is.
    let mpeg2 = Profile {
        video: vec![VideoCodec::Mpeg2],
        ..Profile::default()
    };
    let mut turned_mpeg2 = shown_as(own, false);
    if let StreamKind::Video(video) = &mut turned_mpeg2.streams[0].kind {
        video.codec = VideoCodec::Mpeg2;
    }
    let copied = plan(&turned_mpeg2, &asking(mpeg2, None)).unwrap();
    assert_eq!(encoded(&copied), None);
    assert_eq!(copied.adjustments, None);
}

#[test]
fn re_encodes_video_at_its_pixels_shape() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    // A shape in its coded pictures a copy keeps, and only re-encoded is
    // it drawn at; one its container alone gives, it loses.
    let wider = Adjustments {
        aspect: Some(2.0),
        ..Adjustments::default()
    };
    let fmp4 = Profile {
        hls: Some(Segments::Fmp4),
        ..Profile::default()
    };
    let coded = shown_as(wider, false);
    assert_eq!(
        encoded(&plan(&coded, &asking(fmp4.clone(), None)).unwrap()),
        None
    );
    assert_eq!(
        encoded(&plan(&coded, &asking(Profile::default(), None)).unwrap()),
        None
    );
    let contained = plan(&shown_as(wider, true), &asking(fmp4, None)).unwrap();
    assert_eq!(encoded(&contained), Some((1440, 720)));
    assert_eq!(contained.adjustments, Some(wider));

    // Adjustments asked for are turned after its own already, and keep its
    // shape where they ask none.
    let gamma = Adjustments {
        gamma: 1.5,
        ..Adjustments::default()
    };
    let bent = plan(
        &shown_as(Adjustments { turns: 3, ..wider }, false),
        &asking(Profile::default(), Some(gamma)),
    )
    .unwrap();
    assert_eq!(encoded(&bent), Some((1440, 720)));
    assert_eq!(
        bent.adjustments,
        Some(Adjustments {
            aspect: Some(2.0),
            ..gamma
        })
    );
    let square = Adjustments {
        aspect: Some(1.0),
        ..gamma
    };
    let squared = plan(&coded, &asking(Profile::default(), Some(square))).unwrap();
    assert_eq!(encoded(&squared), Some((720, 720)));
    assert_eq!(squared.adjustments, Some(square));
}

#[test]
fn re_encoding_video_for_its_keyframes_shows_it_as_its_file_says() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let own = Adjustments {
        turns: 1,
        aspect: Some(2.0),
        ..Adjustments::default()
    };
    let media = shown_as(own, false);
    let fmp4 = Profile {
        hls: Some(Segments::Fmp4),
        ..Profile::default()
    };
    let request = CastRequest::new(Source::File("film.mkv".into()), fmp4);
    let mut plan = plan(&media, &request).unwrap();
    assert!(matches!(plan.video, Some(VideoPlan::Copy { .. })));
    re_encode_video(&mut plan, &media, &request).unwrap();
    assert!(matches!(
        plan.video,
        Some(VideoPlan::Encode {
            width: 540,
            height: 1080,
            ..
        })
    ));
    assert_eq!(plan.adjustments, Some(own));
}

#[test]
fn never_plays_an_enhancement_layer_alone() {
    let mut media = with_pictures(VideoCodec::Hevc);
    if let StreamKind::Video(video) = &mut media.streams[0].kind {
        video.layer_only = true;
    }
    let request = CastRequest {
        video: Pick::Stream(0),
        ..CastRequest::new(Source::File("film.mkv".into()), Profile::default())
    };
    assert!(matches!(plan(&media, &request), Err(Error::Unsupported(_))));
}

#[test]
fn delays_the_sound_where_the_media_isnt_sent_as_it_is() {
    let mut mp4 = with_pictures(VideoCodec::H264);
    mp4.container = Container::Mp4;
    let request = |profile: Profile, delay| CastRequest {
        audio_delay: delay,
        ..CastRequest::new(Source::File("film.mp4".into()), profile)
    };
    let plain = plan(&mp4, &request(Profile::default(), 0.0)).unwrap();
    assert_eq!(plain.delivery, Delivery::File);
    let delayed = plan(&mp4, &request(Profile::default(), 0.25)).unwrap();
    assert_eq!(delayed.delivery, Delivery::Hls(Segments::Ts));
    assert_eq!(delayed.audio_delay, 0.25);
    assert!(matches!(delayed.video, Some(VideoPlan::Copy { .. })));
    assert!(matches!(delayed.audio, Some(AudioPlan::Copy { .. })));

    // A device that takes only files gets the file, as it is.
    let files = Profile {
        hls: None,
        ..Profile::default()
    };
    let as_is = plan(&mp4, &request(files, -0.5)).unwrap();
    assert_eq!(as_is.delivery, Delivery::File);
    assert_eq!(as_is.audio_delay, 0.0);

    // Without sound, there's none to delay.
    let silent = CastRequest {
        audio: Pick::Off,
        ..request(Profile::default(), 0.25)
    };
    let picture = plan(&mp4, &silent).unwrap();
    assert_eq!(picture.audio_delay, 0.0);
}

/// `codec` in 10 bits, its HDR `hdr` and, without Dolby Vision, `base_hdr`;
/// in IPT, `ipt`.
fn hdr_media(codec: VideoCodec, hdr: Hdr, base_hdr: Option<Hdr>, ipt: bool) -> MediaInfo {
    let mut media = with_pictures(codec);
    if let StreamKind::Video(video) = &mut media.streams[0].kind {
        video.bit_depth = 10;
        video.hdr = Some(hdr);
        video.base_hdr = base_hdr;
        video.ipt = ipt;
    }
    media
}

/// HDR stays HDR in a re-encoding only as the device shows it, 10-bit:
/// Dolby Vision as its base layer, HDR10 or HLG, as its reshaping is lost,
/// or as the HDR10 its IPT is reshaped into. Else the plan keeps none, and
/// the picture is fitted to SDR.
#[test]
fn keeps_hdr_in_a_re_encoding_only_as_the_device_shows_it() {
    if !(encodes_here(VideoCodec::H264, false) && encodes_here(VideoCodec::Hevc, true)) {
        return;
    }
    let media = |hdr, base_hdr| hdr_media(VideoCodec::Av1, hdr, base_hdr, false);
    let device = |hdr: &[Hdr]| Profile {
        video: vec![VideoCodec::H264, VideoCodec::Hevc],
        max_bit_depth: 10,
        hdr: hdr.to_vec(),
        ..Profile::default()
    };
    let kept = |media: &MediaInfo, profile: Profile| {
        let request = CastRequest::new(Source::File("film.mkv".into()), profile);
        match plan(media, &request).unwrap().video {
            Some(VideoPlan::Encode { ten_bit, hdr, .. }) => (ten_bit, hdr),
            other => panic!("{other:?}"),
        }
    };

    let hdr10 = media(Hdr::Hdr10, Some(Hdr::Hdr10));
    assert_eq!(
        kept(&hdr10, device(&[Hdr::Hdr10])),
        (true, Some(Hdr::Hdr10))
    );
    assert_eq!(kept(&hdr10, device(&[Hdr::Hlg])), (true, None));
    assert_eq!(kept(&hdr10, device(&[])), (true, None));
    assert_eq!(kept(&hdr10, Profile::default()), (false, None));

    let profile_8_1 = media(Hdr::DolbyVision, Some(Hdr::Hdr10));
    let every = [Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision];
    assert_eq!(kept(&profile_8_1, device(&every)), (true, Some(Hdr::Hdr10)));
    assert_eq!(
        kept(&profile_8_1, device(&[Hdr::Hdr10])),
        (true, Some(Hdr::Hdr10))
    );
    let profile_8_4 = media(Hdr::DolbyVision, Some(Hdr::Hlg));
    assert_eq!(kept(&profile_8_4, device(&[Hdr::Hdr10])), (true, None));
    assert_eq!(kept(&profile_8_4, device(&every)), (true, Some(Hdr::Hlg)));
    let profile_8_2 = media(Hdr::DolbyVision, None);
    assert_eq!(kept(&profile_8_2, device(&every)), (true, None));
    let profile_10_0 = hdr_media(VideoCodec::Av1, Hdr::DolbyVision, None, true);
    assert_eq!(
        kept(&profile_10_0, device(&every)),
        (true, Some(Hdr::Hdr10))
    );
    assert_eq!(
        kept(&profile_10_0, device(&[Hdr::Hdr10])),
        (true, Some(Hdr::Hdr10))
    );
    assert_eq!(kept(&profile_10_0, device(&[Hdr::Hlg])), (true, None));
    assert_eq!(kept(&profile_10_0, Profile::default()), (false, None));
}

/// Repackaged, Dolby Vision loses its signalling, and a device shows its
/// base layer: copied where that's HDR10 the device shows, IPT re-encoded,
/// as without its RPU it's green and purple. A file the device plays as it
/// is keeps its Dolby Vision, for one that shows it. The HDR shown, which
/// the master playlist names, is the base layer's or the encoding's.
#[test]
fn repackages_dolby_vision_as_its_base_layer() {
    if !(encodes_here(VideoCodec::H264, false) && encodes_here(VideoCodec::Hevc, true)) {
        return;
    }
    let apple_tv = |hdr: &[Hdr]| Profile {
        files: Vec::new(),
        hls: Some(Segments::Fmp4),
        video: vec![VideoCodec::H264, VideoCodec::Hevc],
        max_bit_depth: 10,
        hdr: hdr.to_vec(),
        ..Profile::default()
    };
    let planned = |media: &MediaInfo, profile: Profile| {
        let request = CastRequest::new(Source::File("film.mkv".into()), profile);
        plan(media, &request).unwrap()
    };
    let every = [Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision];
    let profile_8_1 = hdr_media(VideoCodec::Hevc, Hdr::DolbyVision, Some(Hdr::Hdr10), false);
    let profile_20 = hdr_media(VideoCodec::Hevc, Hdr::DolbyVision, None, true);

    for hdr in [&every[..], &[Hdr::Hdr10]] {
        let copied = planned(&profile_8_1, apple_tv(hdr));
        assert!(
            matches!(copied.video, Some(VideoPlan::Copy { .. })),
            "{copied:?}"
        );
        assert_eq!(copied.shown_hdr(&profile_8_1), Some(Hdr::Hdr10));
    }
    let profile_8_4 = hdr_media(VideoCodec::Hevc, Hdr::DolbyVision, Some(Hdr::Hlg), false);
    let copied = planned(&profile_8_4, apple_tv(&every));
    assert!(matches!(copied.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(copied.shown_hdr(&profile_8_4), Some(Hdr::Hlg));
    let sdr_copy = planned(&profile_8_1, apple_tv(&[]));
    assert!(matches!(
        sdr_copy.video,
        Some(VideoPlan::Encode { hdr: None, .. })
    ));
    assert_eq!(sdr_copy.shown_hdr(&profile_8_1), None);
    let reshaped = planned(&profile_20, apple_tv(&every));
    assert!(
        matches!(
            reshaped.video,
            Some(VideoPlan::Encode {
                to: VideoCodec::Hevc,
                ten_bit: true,
                hdr: Some(Hdr::Hdr10),
                ..
            })
        ),
        "{reshaped:?}"
    );
    assert_eq!(reshaped.shown_hdr(&profile_20), Some(Hdr::Hdr10));
    let fitted = planned(&profile_20, apple_tv(&[]));
    assert!(matches!(
        fitted.video,
        Some(VideoPlan::Encode { hdr: None, .. })
    ));
    assert_eq!(fitted.shown_hdr(&profile_20), None);

    let dolby_vision_tv = Profile {
        files: vec![Container::Matroska],
        video: vec![VideoCodec::Hevc],
        max_bit_depth: 10,
        hdr: every.to_vec(),
        ..Profile::default()
    };
    let of_profile = |media: &MediaInfo, profile: Option<u8>| {
        let mut media = media.clone();
        if let StreamKind::Video(video) = &mut media.streams[0].kind {
            video.dolby_vision = profile;
        }
        media
    };
    assert_eq!(
        planned(&of_profile(&profile_20, Some(20)), dolby_vision_tv.clone()).delivery,
        Delivery::File
    );

    // One that lists the profiles it shows gets a file as it is only of
    // those, the others as one without Dolby Vision does.
    let listing = Profile {
        dolby_vision: Some(vec![5, 8]),
        ..dolby_vision_tv
    };
    for (media, profile) in [(&profile_20, 5), (&profile_8_1, 8)] {
        let shown = planned(&of_profile(media, Some(profile)), listing.clone());
        assert_eq!(shown.delivery, Delivery::File, "{profile}");
    }
    for profile in [Some(20), None] {
        let reshaped = planned(&of_profile(&profile_20, profile), listing.clone());
        assert_ne!(reshaped.delivery, Delivery::File, "{profile:?}");
        assert!(
            matches!(
                reshaped.video,
                Some(VideoPlan::Encode {
                    hdr: Some(Hdr::Hdr10),
                    ..
                })
            ),
            "{reshaped:?}"
        );
    }
    let hdr10 = hdr_media(VideoCodec::Hevc, Hdr::Hdr10, Some(Hdr::Hdr10), false);
    assert_eq!(planned(&hdr10, listing).delivery, Delivery::File);
}

/// An Apple TV 4K, as AirPlay says: Dolby Vision profiles 5 and 8, in
/// fragmented MP4.
fn apple_tv_4k() -> Profile {
    Profile {
        files: Vec::new(),
        hls: Some(Segments::Fmp4),
        video: vec![VideoCodec::H264, VideoCodec::Hevc],
        max_bit_depth: 10,
        hdr: vec![Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision],
        dolby_vision: Some(vec![5, 8]),
        ..Profile::default()
    }
}

/// HEVC Dolby Vision of `profile`, on a `base` layer, IPT or not.
fn dolby_vision_media(profile: u8, base: Option<Hdr>, ipt: bool) -> MediaInfo {
    let mut media = hdr_media(VideoCodec::Hevc, Hdr::DolbyVision, base, ipt);
    if let StreamKind::Video(video) = &mut media.streams[0].kind {
        video.dolby_vision = Some(profile);
    }
    media
}

/// The video `media` is copied as for `profile`, where it's copied:
/// whether it keeps its Dolby Vision. None where it's re-encoded, or
/// can't be here, without an encoder.
fn copied_dolby_vision(media: &MediaInfo, profile: Profile) -> Option<bool> {
    let request = CastRequest::new(Source::File("film.mkv".into()), profile);
    match plan(media, &request).ok()?.video {
        Some(VideoPlan::Copy { dolby_vision, .. }) => Some(dolby_vision),
        _ => None,
    }
}

/// Repackaged into fragmented MP4 for a device that shows its profile,
/// Dolby Vision keeps its signalling where HLS names it: profile 5, IPT
/// copied as it is, and 8 on HDR10 or HLG, the master playlist's range
/// their base layer's.
#[test]
fn repackages_dolby_vision_as_it_is_where_hls_names_it() {
    for (media, shown) in [
        (dolby_vision_media(5, None, true), Hdr::DolbyVision),
        (dolby_vision_media(8, Some(Hdr::Hdr10), false), Hdr::Hdr10),
        (dolby_vision_media(8, Some(Hdr::Hlg), false), Hdr::Hlg),
    ] {
        let request = CastRequest::new(Source::File("film.mkv".into()), apple_tv_4k());
        let copied = plan(&media, &request).unwrap();
        assert!(
            matches!(
                copied.video,
                Some(VideoPlan::Copy {
                    dolby_vision: true,
                    ..
                })
            ),
            "{copied:?}"
        );
        assert_eq!(copied.shown_hdr(&media), Some(shown));
    }
}

/// Elsewhere Dolby Vision goes as before: 8.2's SDR, 7, 5 on a base layer
/// that shows (as its configuration says no 5 is) and those of no profile
/// said as their base layer, as 8.1 does for a device without Dolby
/// Vision; and not kept where the device doesn't show the profile, or
/// takes MPEG-TS, nor for AV1's profile 10 or H.264 saying it's 8.
#[test]
fn repackages_other_dolby_vision_as_before() {
    let no_dolby_vision = Profile {
        hdr: vec![Hdr::Hdr10, Hdr::Hlg],
        ..apple_tv_4k()
    };
    for (media, profile) in [
        (dolby_vision_media(8, None, false), apple_tv_4k()),
        (
            dolby_vision_media(7, Some(Hdr::Hdr10), false),
            apple_tv_4k(),
        ),
        (
            dolby_vision_media(5, Some(Hdr::Hdr10), false),
            apple_tv_4k(),
        ),
        (
            hdr_media(VideoCodec::Hevc, Hdr::DolbyVision, Some(Hdr::Hdr10), false),
            apple_tv_4k(),
        ),
        (
            dolby_vision_media(8, Some(Hdr::Hdr10), false),
            no_dolby_vision.clone(),
        ),
    ] {
        assert_eq!(
            copied_dolby_vision(&media, profile),
            Some(false),
            "{media:?}"
        );
    }
    let only_8 = Profile {
        dolby_vision: Some(vec![8]),
        ..apple_tv_4k()
    };
    let ts = Profile {
        hls: Some(Segments::Ts),
        ..apple_tv_4k()
    };
    let profile_5 = dolby_vision_media(5, None, true);
    for profile in [only_8, no_dolby_vision, ts] {
        assert_ne!(
            copied_dolby_vision(&profile_5, profile.clone()),
            Some(true),
            "{profile:?}"
        );
    }
    let only_5 = Profile {
        dolby_vision: Some(vec![5]),
        ..apple_tv_4k()
    };
    let profile_8_1 = dolby_vision_media(8, Some(Hdr::Hdr10), false);
    assert_ne!(copied_dolby_vision(&profile_8_1, only_5), Some(true));
    for (codec, profile) in [(VideoCodec::Av1, 10), (VideoCodec::H264, 8)] {
        let mut media = dolby_vision_media(profile, Some(Hdr::Hdr10), false);
        if let StreamKind::Video(video) = &mut media.streams[0].kind {
            video.codec = codec;
        }
        assert_ne!(
            copied_dolby_vision(&media, apple_tv_4k()),
            Some(true),
            "{codec:?}"
        );
    }
}
