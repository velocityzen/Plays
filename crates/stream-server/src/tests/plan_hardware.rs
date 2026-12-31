//! The plans that re-encode, which need a hardware encoder.

use super::tests::{apple_tv_4k, dolby_vision_media, hdr_media, with_pictures};
use super::*;
use crate::testing::encodes_here;
use crate::{FULL_HD, UHD};
use ::hdr::ToneCurve;
use effects::Effects;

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

/// HDR fitted to SDR is by the curve the request asks; and by the video's
/// own where it asks, but only PQ's: HDR10, and Dolby Vision's IPT. HLG
/// fitted has none to follow, and HDR kept nothing to fit, which is as by
/// default whatever's asked.
#[test]
fn fits_hdr_by_the_curve_asked_and_its_own_only_where_pq_is_fitted_to_sdr() {
    if !(encodes_here(VideoCodec::H264, false) && encodes_here(VideoCodec::Hevc, true)) {
        return;
    }
    let device = |hdr: &[Hdr]| Profile {
        files: Vec::new(),
        hls: Some(Segments::Fmp4),
        video: vec![VideoCodec::H264, VideoCodec::Hevc],
        max_bit_depth: 10,
        hdr: hdr.to_vec(),
        ..Profile::default()
    };
    let fitted = |media: &MediaInfo, hdr: &[Hdr], own| {
        let request = CastRequest {
            tone: ToneMapping {
                own,
                curve: ToneCurve::Reinhard,
            },
            ..CastRequest::new(Source::File("film.mkv".into()), device(hdr))
        };
        plan(media, &request).unwrap().tone
    };
    let by = |own| ToneMapping {
        own,
        curve: ToneCurve::Reinhard,
    };
    let hdr10 = hdr_media(VideoCodec::Hevc, Hdr::Hdr10, Some(Hdr::Hdr10), false);
    assert_eq!(fitted(&hdr10, &[], true), by(true));
    assert_eq!(fitted(&hdr10, &[], false), by(false), "not asked");
    assert_eq!(
        fitted(&hdr10, &[Hdr::Hdr10], true),
        ToneMapping::default(),
        "kept"
    );
    let hlg = hdr_media(VideoCodec::Hevc, Hdr::Hlg, Some(Hdr::Hlg), false);
    assert_eq!(fitted(&hlg, &[], true), by(false), "HLG");
    let ipt = hdr_media(VideoCodec::Hevc, Hdr::DolbyVision, None, true);
    assert_eq!(fitted(&ipt, &[], true), by(true), "IPT");
    assert_eq!(
        fitted(&ipt, &[Hdr::Hdr10], false),
        ToneMapping::default(),
        "reshaped into HDR10"
    );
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

/// Dolby Vision re-encoded anyway is bent by the gamma asked too: cropped,
/// with bitmap subtitles drawn in, for a device without Dolby Vision or
/// HDR, or in MPEG-TS, which carries none of it. So is HDR10, which has
/// no Dolby Vision to keep.
#[test]
fn bends_dolby_vision_re_encoded_anyway() {
    if !(encodes_here(VideoCodec::H264, false) && encodes_here(VideoCodec::Hevc, true)) {
        return;
    }
    let gamma = Adjustments {
        gamma: 1.15,
        ..Adjustments::default()
    };
    let cropped = Adjustments {
        crop: Some(1.0),
        ..gamma
    };
    let bitmaps = Some(SubtitleSource::Track(2));
    // The HDR the re-encoding keeps.
    let kept = |media: &MediaInfo, profile: Profile, adjustments, subtitles| {
        let request = CastRequest {
            adjustments: Some(adjustments),
            subtitles,
            ..CastRequest::new(Source::File("film.mkv".into()), profile)
        };
        let planned = plan(media, &request).unwrap();
        let Some(VideoPlan::Encode { hdr, .. }) = planned.video else {
            panic!("{planned:?}");
        };
        assert_eq!(planned.adjustments, Some(adjustments));
        hdr
    };
    let profile_8_1 = dolby_vision_media(8, Some(Hdr::Hdr10), false);
    assert_eq!(
        kept(&profile_8_1, apple_tv_4k(), cropped, None),
        Some(Hdr::Hdr10)
    );
    assert_eq!(
        kept(&profile_8_1, apple_tv_4k(), gamma, bitmaps),
        Some(Hdr::Hdr10)
    );
    let no_dolby_vision = Profile {
        hdr: vec![Hdr::Hdr10, Hdr::Hlg],
        ..apple_tv_4k()
    };
    assert_eq!(
        kept(&profile_8_1, no_dolby_vision, gamma, None),
        Some(Hdr::Hdr10)
    );
    let sdr = Profile {
        hdr: Vec::new(),
        ..apple_tv_4k()
    };
    assert_eq!(kept(&profile_8_1, sdr, gamma, None), None);
    let ts = Profile {
        hls: Some(Segments::Ts),
        ..apple_tv_4k()
    };
    assert_eq!(kept(&profile_8_1, ts, gamma, None), Some(Hdr::Hdr10));
    let hdr10 = hdr_media(VideoCodec::Hevc, Hdr::Hdr10, Some(Hdr::Hdr10), false);
    assert_eq!(kept(&hdr10, apple_tv_4k(), gamma, None), Some(Hdr::Hdr10));
}

/// Text subtitles drawn as the app draws them, always, if so.
fn text_drawing(always: bool) -> crate::TextDrawing {
    let cx = gpui::TestAppContext::with_native_text();
    crate::TextDrawing {
        typesetter: crate::layer::tests::typesetter(&cx, "Helvetica"),
        style: subtitles::SubtitleStyle::default(),
        always,
    }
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

/// Video re-encoded is deinterlaced where it's interlaced and asked to
/// be, a frame each field, at twice the frame rate and bit rate, and
/// deblocked and debanded where asked; progressive video only those; nothing
/// done where nothing's asked. Re-encoded later, for keyframes too far apart,
/// it's filtered then.
#[test]
fn filters_video_it_re_encodes_as_asked() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let media = |interlaced| {
        let mut media = with_pictures(VideoCodec::Mpeg2);
        if let StreamKind::Video(video) = &mut media.streams[0].kind {
            video.interlaced = interlaced;
        }
        media
    };
    let request = |filters| CastRequest {
        filters,
        ..CastRequest::new(Source::File("film.mkv".into()), Profile::default())
    };
    let bit_rate = |plan: &Plan| match plan.video {
        Some(VideoPlan::Encode { bit_rate, .. }) => bit_rate,
        ref other => panic!("{other:?}"),
    };
    let both = Filters {
        deinterlace: true,
        deblock: Deblock::Light,
        deband: Deband::Strong,
    };
    let interlaced = media(true);
    let plain = plan(&interlaced, &request(Filters::default())).unwrap();
    assert_eq!(plain.filters, Filters::default());
    assert_eq!(plain.frame_rate(&interlaced), Some(24.0));
    assert_eq!(plain.describe(), "re-encoded to H.264");

    let fields = plan(&interlaced, &request(both)).unwrap();
    assert_eq!(fields.filters, both);
    assert_eq!(fields.frame_rate(&interlaced), Some(48.0));
    assert_eq!(bit_rate(&fields), bit_rate(&plain) * 2);
    assert_eq!(
        fields.describe(),
        "re-encoded to H.264, deinterlaced, deblocked, debanded"
    );
    let unfiltered = |plan: &Plan| match plan.video.clone() {
        Some(VideoPlan::Encode { .. }) => Plan {
            video: plain.video.clone(),
            filters: Filters::default(),
            ..plan.clone()
        },
        other => panic!("{other:?}"),
    };
    assert_eq!(unfiltered(&fields), plain, "otherwise as it was");

    let progressive = media(false);
    let frames = plan(&progressive, &request(both)).unwrap();
    let smoothed = Filters {
        deinterlace: false,
        ..both
    };
    assert_eq!(frames.filters, smoothed);
    assert_eq!(frames.frame_rate(&progressive), Some(24.0));
    assert_eq!(bit_rate(&frames), bit_rate(&plain));
    assert_eq!(
        frames.describe(),
        "re-encoded to H.264, deblocked, debanded"
    );

    // Copied at first, then re-encoded.
    let h264 = {
        let mut media = with_pictures(VideoCodec::H264);
        if let StreamKind::Video(video) = &mut media.streams[0].kind {
            video.interlaced = true;
        }
        media
    };
    let mut plan = plan(&h264, &request(both)).unwrap();
    assert_eq!(plan.filters, Filters::default());
    re_encode_video(&mut plan, &h264, &request(both)).unwrap();
    assert_eq!(plan.filters, both);
    assert_eq!(plan.frame_rate(&h264), Some(48.0));
}

/// `codec` video `size` large at `rate` frames a second: 10-bit, of HDR
/// on a base layer of it, where `hdr` says.
fn video_at(codec: VideoCodec, size: (u32, u32), rate: f64, hdr: Option<Hdr>) -> MediaInfo {
    let mut media = match hdr {
        Some(hdr) => hdr_media(codec, hdr, Some(hdr), false),
        None => with_pictures(codec),
    };
    if let StreamKind::Video(video) = &mut media.streams[0].kind {
        (video.width, video.height) = size;
        video.frame_rate = Some(rate);
    }
    media
}

/// A cast to `profile`.
fn cast_to(profile: Profile) -> CastRequest {
    CastRequest::new(Source::File("film.mkv".into()), profile)
}

/// What a version re-encodes its video as: its size, its thousandths of
/// frames a second, its codec, whether it's 10-bit, and its HDR.
type Said = ((u32, u32), i64, VideoCodec, bool, Option<Hdr>);

fn said(plan: &Plan, media: &MediaInfo) -> Said {
    let Some(VideoPlan::Encode {
        width,
        height,
        to,
        ten_bit,
        hdr,
        ..
    }) = plan.video
    else {
        panic!("re-encoded: {:?}", plan.video);
    };
    let rate = plan
        .frame_rate(media)
        .map(|rate| (rate * 1000.0).round() as i64);
    ((width, height), rate.unwrap_or(0), to, ten_bit, hdr)
}

/// The cast's own plan, and what each version of its ladder is.
fn laddered(media: &MediaInfo, request: &CastRequest) -> (Plan, Vec<Said>) {
    let top = plan(media, request).unwrap();
    let versions = ladder(media, request, &top);
    let said = versions
        .iter()
        .map(|version| said(version, media))
        .collect();
    (top, said)
}

/// HDR10 HEVC at 4K and 60 frames a second, copied to an Apple TV 4K,
/// has lighter versions in HEVC, 10-bit and HDR10 as it is: smaller at its
/// rate, and 1080p at half it. None is as large as it at its rate. Each
/// goes as it does, with its sound and no subtitles drawn in.
#[test]
fn a_ladder_offers_lighter_versions_in_the_codec_and_range_it_sends() {
    if !encodes_here(VideoCodec::Hevc, true) {
        return;
    }
    let media = video_at(VideoCodec::Hevc, UHD, 59.94, Some(Hdr::Hdr10));
    let request = cast_to(Profile {
        max_size: Some(UHD),
        ..apple_tv_4k()
    });
    let top = plan(&media, &request).unwrap();
    assert!(matches!(top.video, Some(VideoPlan::Copy { .. })));
    let versions = ladder(&media, &request, &top);
    let hevc = |size, rate| (size, rate, VideoCodec::Hevc, true, Some(Hdr::Hdr10));
    let said: Vec<Said> = versions.iter().map(|v| said(v, &media)).collect();
    assert_eq!(
        said,
        [
            hevc((2560, 1440), 59_940),
            hevc(FULL_HD, 59_940),
            hevc(FULL_HD, 29_970),
            hevc((1280, 720), 59_940),
            hevc((960, 540), 59_940),
        ]
    );
    for version in &versions {
        assert_eq!(version.delivery, top.delivery);
        assert_eq!(version.audio, top.audio);
        assert_eq!(version.subtitles, None);
        assert_eq!(version.shown_hdr(&media), Some(Hdr::Hdr10));
    }
}

/// Each version has the sound effects that the cast has.
#[test]
fn a_ladder_has_the_sound_effects_of_the_cast() {
    if !encodes_here(VideoCodec::Hevc, true) {
        return;
    }
    let media = video_at(VideoCodec::Hevc, UHD, 59.94, Some(Hdr::Hdr10));
    let request = CastRequest {
        effects: Effects {
            night_mode: true,
            ..Effects::default()
        },
        ..cast_to(Profile {
            max_size: Some(UHD),
            ..apple_tv_4k()
        })
    };
    let top = plan(&media, &request).unwrap();
    assert!(top.effects.is_some());
    let versions = ladder(&media, &request, &top);
    assert!(!versions.is_empty());
    for version in &versions {
        assert_eq!(version.effects, top.effects);
    }
}

/// A TV that stretches what it's given to fill its screen, sent 4:3
/// video at 60 frames a second re-encoded to 1080p H.264 fitted to it, as
/// a Roku Express was, gets it at half that rate too, and smaller at its
/// rate, each fitted alike. DCI 4K H.264 copied has lighter versions, but
/// none in the 4K box, which H.264's ladder leaves out.
#[test]
fn a_ladder_of_h264_has_a_version_at_half_a_rate_above_30_and_none_at_4k() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let stretches = Profile {
        fills: Some(16.0 / 9.0),
        ..Profile::default()
    };
    let media = video_at(VideoCodec::H264, (1440, 1080), 60.0, None);
    let request = cast_to(stretches);
    let top = plan(&media, &request).unwrap();
    assert_eq!(encoded(&top), Some(FULL_HD));
    let versions = ladder(&media, &request, &top);
    let h264 = |size, rate| (size, rate, VideoCodec::H264, false, None);
    let said: Vec<Said> = versions.iter().map(|v| said(v, &media)).collect();
    assert_eq!(
        said,
        [
            h264(FULL_HD, 30_000),
            h264((1280, 720), 60_000),
            h264((960, 540), 60_000),
        ]
    );
    let fitted: Vec<_> = versions
        .iter()
        .map(|version| match version.video {
            Some(VideoPlan::Encode { fitted, .. }) => fitted,
            _ => None,
        })
        .collect();
    assert_eq!(
        fitted,
        [
            Some([240, 0, 1440, 1080]),
            Some([160, 0, 960, 720]),
            Some([120, 0, 720, 540]),
        ]
    );

    let dci = (4096, 2160);
    let media = video_at(VideoCodec::H264, dci, 30.0, None);
    let (top, said) = laddered(
        &media,
        &cast_to(Profile {
            max_size: Some(dci),
            ..Profile::default()
        }),
    );
    assert!(matches!(top.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(
        said,
        [
            h264((2560, 1350), 30_000),
            h264((1920, 1012), 30_000),
            h264((1280, 676), 30_000),
            h264((960, 506), 30_000),
        ]
    );
}

/// A ladder has a version at half the rate only of video above 30 frames
/// a second: 50's at 25.
#[test]
fn a_ladder_halves_only_a_rate_above_30() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let h264 = |size, rate| (size, rate, VideoCodec::H264, false, None);
    for (rate, versions) in [
        (
            23.976,
            vec![h264((1280, 720), 23_976), h264((960, 540), 23_976)],
        ),
        (
            30.0,
            vec![h264((1280, 720), 30_000), h264((960, 540), 30_000)],
        ),
        (
            50.0,
            vec![
                h264(FULL_HD, 25_000),
                h264((1280, 720), 50_000),
                h264((960, 540), 50_000),
            ],
        ),
    ] {
        let media = video_at(VideoCodec::H264, FULL_HD, rate, None);
        let (_, said) = laddered(&media, &cast_to(Profile::default()));
        assert_eq!(said, versions, "{rate}");
    }
}

/// A cast of a stream from a network has one lighter version at the most:
/// 1080p at 30 frames a second or fewer, for a device that can't play the
/// stream's. None where the stream's is no heavier than that.
#[test]
fn a_ladder_of_a_stream_has_what_nearly_every_device_plays_alone() {
    if !encodes_here(VideoCodec::H264, false) || !encodes_here(VideoCodec::Hevc, false) {
        return;
    }
    let (h264, hevc) = (VideoCodec::H264, VideoCodec::Hevc);
    for (codec, size, rate, versions) in [
        (h264, FULL_HD, 24.0, vec![]),
        (h264, (1440, 1080), 30.0, vec![]),
        (h264, FULL_HD, 60.0, vec![(FULL_HD, 30_000)]),
        (h264, (1280, 720), 50.0, vec![((1280, 720), 25_000)]),
        (h264, (1280, 720), 30.0, vec![]),
        (hevc, UHD, 24.0, vec![(FULL_HD, 24_000)]),
        (hevc, UHD, 60.0, vec![(FULL_HD, 30_000)]),
    ] {
        let media = video_at(codec, size, rate, None);
        let profile = Profile {
            fetches_urls: false,
            video: vec![codec],
            max_size: Some(UHD),
            hls: Some(Segments::Fmp4),
            ..Profile::default()
        };
        let source = Source::Stream {
            url: "https://example.com/film.m3u8".into(),
            certificate: None,
            live: false,
        };
        let (top, said) = laddered(&media, &CastRequest::new(source, profile));
        assert!(matches!(top.video, Some(VideoPlan::Copy { .. })));
        let versions: Vec<Said> = (versions.into_iter())
            .map(|(size, rate)| (size, rate, codec, false, None))
            .collect();
        assert_eq!(said, versions, "{codec:?} {size:?} at {rate}");
    }
}

/// Each version says that it takes less than the one before it, whatever
/// the file it's made from takes: players take the one that says the most
/// for the best, and would leave a file sent as it is for a lighter
/// version that says more. Where a file takes far more, a version's video
/// has the rate it would have alone.
#[test]
fn each_version_of_a_ladder_says_less_than_the_one_before_it() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let laddered = |rate: Option<u64>| {
        let mut media = video_at(VideoCodec::H264, FULL_HD, 60.0, None);
        media.bit_rate = rate;
        let request = cast_to(Profile::default());
        let top = plan(&media, &request).unwrap();
        assert!(matches!(top.video, Some(VideoPlan::Copy { .. })));
        let versions = ladder(&media, &request, &top);
        assert_eq!(versions.len(), 3, "{rate:?}");
        let said: Vec<u64> = std::iter::once(&top)
            .chain(&versions)
            .map(|plan| plan.bandwidth(&media))
            .collect();
        let rates: Vec<u64> = versions
            .iter()
            .map(|version| match version.video {
                Some(VideoPlan::Encode { bit_rate, .. }) => bit_rate,
                _ => panic!("re-encoded: {version:?}"),
            })
            .collect();
        (said, rates)
    };
    for rate in [None, Some(3_000_000), Some(6_000_000), Some(20_000_000)] {
        let (said, rates) = laddered(rate);
        assert_eq!(said[0], rate.unwrap_or(8_000_000) * 11 / 10);
        assert!(
            said.windows(2).all(|pair| pair[1] <= pair[0] / 10 * 9),
            "{rate:?}: {said:?}"
        );
        // No less than it need be.
        assert!(
            said.windows(2).all(|pair| pair[1] >= pair[0] / 2),
            "{rate:?}: {said:?}"
        );
        assert!(rates.iter().all(|rate| *rate > MIN_RATE), "{rates:?}");
    }
    let alone =
        |size: (u32, u32), rate| video_bit_rate(size.0, size.1, Some(rate), VideoCodec::H264);
    let (_, rates) = laddered(Some(100_000_000));
    assert_eq!(
        rates,
        [
            alone(FULL_HD, 30.0),
            alone((1280, 720), 60.0),
            alone((960, 540), 60.0)
        ]
    );
    // Of next to nothing, each still has something to show.
    let (_, rates) = laddered(Some(200_000));
    assert_eq!(rates, [MIN_RATE; 3]);
}

/// Video re-encoded above 60 frames a second, which HLS allows no more
/// than, is halved till it's no more than 60, at a bit rate for that: 120
/// and 240 to 60, 100 to 50, 61 to 30.5; 60 and a little over aren't.
/// Copied at 120, it goes as it is, and a ladder of it has it at 60 at
/// 1080p, then at 30.
#[test]
fn re_encodes_video_above_60_frames_a_second_at_half_its_rate() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    for (rate, halvings, sent) in [
        (120.0, 1, 60.0),
        (240.0, 2, 60.0),
        (100.0, 1, 50.0),
        (61.0, 1, 30.5),
        (60.0, 0, 60.0),
        (60.4, 0, 60.4),
    ] {
        // HEVC to a device that plays H.264 alone.
        let media = video_at(VideoCodec::Hevc, (1280, 720), rate, None);
        let plan = plan(&media, &cast_to(Profile::default())).unwrap();
        let Some(VideoPlan::Encode {
            halved,
            bit_rate,
            width,
            height,
            ..
        }) = plan.video
        else {
            panic!("re-encoded: {:?}", plan.video);
        };
        assert_eq!(halved, halvings, "{rate}");
        assert_eq!(plan.frame_rate(&media), Some(sent), "{rate}");
        let expected = video_bit_rate(width, height, Some(sent), VideoCodec::H264);
        assert_eq!(bit_rate, expected, "{rate}");
    }

    let media = video_at(VideoCodec::H264, FULL_HD, 120.0, None);
    let (top, said) = laddered(&media, &cast_to(Profile::default()));
    assert!(matches!(top.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(top.frame_rate(&media), Some(120.0));
    let h264 = |size, rate| (size, rate, VideoCodec::H264, false, None);
    assert_eq!(
        said,
        [
            h264(FULL_HD, 60_000),
            h264(FULL_HD, 30_000),
            h264((1280, 720), 60_000),
            h264((960, 540), 60_000),
        ]
    );
}

/// No ladder where there's nothing lighter to offer, or the media goes
/// otherwise than in HLS segments, has no video, or video in a codec
/// this computer doesn't encode.
#[test]
fn has_no_ladder_where_nothing_is_lighter_or_it_goes_otherwise() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let ladder_of = |media: &MediaInfo, profile: Profile| laddered(media, &cast_to(profile)).1;
    for small in [(960, 540), (640, 360)] {
        let media = video_at(VideoCodec::H264, small, 30.0, None);
        assert_eq!(ladder_of(&media, Profile::default()), [], "{small:?}");
    }
    let full_hd = video_at(VideoCodec::H264, FULL_HD, 60.0, None);
    let mkv = Profile {
        files: vec![Container::Matroska],
        ..Profile::default()
    };
    assert_eq!(ladder_of(&full_hd, mkv), []);
    let stream = Profile {
        hls: None,
        stream: true,
        ..Profile::default()
    };
    assert_eq!(ladder_of(&full_hd, stream), []);
    let mut sound = full_hd.clone();
    sound.streams.remove(0);
    assert_eq!(ladder_of(&sound, Profile::default()), []);
    let vp9 = Profile {
        hls: Some(Segments::Fmp4),
        video: vec![VideoCodec::Vp9],
        ..Profile::default()
    };
    let media = video_at(VideoCodec::Vp9, FULL_HD, 60.0, None);
    assert_eq!(ladder_of(&media, vp9), []);
}

/// A ladder's versions draw in what the cast's own does: the bitmap
/// subtitles it draws, but not text it shows beside the video, which
/// would show twice.
#[test]
fn a_ladders_versions_draw_in_what_the_cast_does_and_no_more() {
    if !encodes_here(VideoCodec::H264, false) {
        return;
    }
    let media = video_at(VideoCodec::H264, FULL_HD, 24.0, None);
    let drawn = CastRequest {
        subtitles: Some(SubtitleSource::Track(2)),
        ..cast_to(Profile::default())
    };
    let top = plan(&media, &drawn).unwrap();
    assert_eq!(top.subtitles, Some(SubtitleSource::Track(2)));
    let versions = ladder(&media, &drawn, &top);
    assert_eq!(versions.len(), 2);
    for version in &versions {
        assert_eq!(version.subtitles, Some(SubtitleSource::Track(2)));
    }

    let mut texts = media.clone();
    texts.streams[2].kind = StreamKind::Subtitle {
        text: true,
        styled: false,
    };
    let beside = CastRequest {
        text: Some(text_drawing(false)),
        ..drawn
    };
    let top = plan(&texts, &beside).unwrap();
    assert!(matches!(top.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(top.subtitles, None);
    let versions = ladder(&texts, &beside, &top);
    assert_eq!(versions.len(), 2);
    for version in &versions {
        assert_eq!(version.subtitles, None);
    }
}

/// How a clip's video is encoded: into what, its size, its HDR, and how often
/// its frame rate is halved.
type ClipVideo = (VideoCodec, (u32, u32), Option<Hdr>, u32);

/// How the video of a clip of `media` is encoded, with `adjustments`.
fn clip_video(media: &MediaInfo, adjustments: Option<Adjustments>) -> Option<ClipVideo> {
    let plan = for_a_clip(
        media,
        0,
        adjustments,
        Filters::default(),
        &Encoders::default(),
    )?;
    match plan.video {
        Some(VideoPlan::Encode {
            to,
            width,
            height,
            hdr,
            halved,
            ..
        }) => Some((to, (width, height), hdr, halved)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_clip_is_encoded_as_its_video_is() {
    let video = |codec, change: fn(&mut VideoInfo)| {
        let mut media = with_pictures(codec);
        if let StreamKind::Video(video) = &mut media.streams[0].kind {
            change(video);
        }
        media
    };
    if encodes_here(VideoCodec::H264, false) {
        // At its own frame rate too, which casts halve for some devices.
        let fast = video(VideoCodec::Hevc, |video| video.frame_rate = Some(120.0));
        let as_it_is = Some((VideoCodec::H264, (1280, 720), None, 0));
        assert_eq!(clip_video(&fast, None), as_it_is);
        // Turned as its file says, and as the user turned it instead.
        let turned = video(VideoCodec::H264, |video| {
            video.own = Adjustments {
                turns: 1,
                ..Adjustments::default()
            };
        });
        let size = |adjustments| clip_video(&turned, adjustments).unwrap().1;
        assert_eq!(size(None), (720, 1280));
        assert_eq!(size(Some(Adjustments::default())), (1280, 720));
    }
    if encodes_here(VideoCodec::Hevc, true) {
        for hdr in [Hdr::Hdr10, Hdr::Hlg] {
            let media = hdr_media(VideoCodec::Hevc, hdr, Some(hdr), false);
            let kept = Some((VideoCodec::Hevc, (1280, 720), Some(hdr), 0));
            assert_eq!(clip_video(&media, None), kept);
        }
        // Its colors have no meaning without its Dolby Vision.
        let media = hdr_media(VideoCodec::Hevc, Hdr::DolbyVision, None, false);
        assert_eq!(clip_video(&media, None), None);
    }
}

/// None has the subtitles or the sound of the file to encode.
#[test]
fn only_video_is_encoded_for_a_clip() {
    let media = with_pictures(VideoCodec::H264);
    for stream in [1, 2, 99] {
        let plan = for_a_clip(
            &media,
            stream,
            None,
            Filters::default(),
            &Encoders::default(),
        );
        assert!(plan.is_none(), "stream {stream}");
    }
}

/// Read as other colors than its label says, a video is encoded with those,
/// also for a device that would play its file: HDR where the device shows
/// that kind, else fitted to SDR. It is no Dolby Vision then.
#[test]
fn re_encodes_video_read_as_other_colors_than_its_label() {
    use ::hdr::ColorFormat;
    if !(encodes_here(VideoCodec::H264, false) && encodes_here(VideoCodec::Hevc, true)) {
        return;
    }
    let device = |hdr: &[Hdr]| Profile {
        files: vec![Container::Matroska],
        video: vec![VideoCodec::H264, VideoCodec::Hevc],
        audio: vec![AudioCodec::Aac],
        max_bit_depth: 10,
        hdr: hdr.to_vec(),
        ..Profile::default()
    };
    let every = [Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision];
    let by = |own| ToneMapping {
        own,
        curve: ToneCurve::Reinhard,
    };
    let as_by_default = ToneMapping::default();
    let planned = |media: &MediaInfo, hdr: &[Hdr], format| {
        let adjustments = Some(Adjustments {
            colors: Some(format),
            ..Adjustments::default()
        });
        let request = CastRequest {
            tone: by(true),
            ..asking(device(hdr), adjustments)
        };
        let plan = plan(media, &request).unwrap();
        assert_eq!(plan.adjustments, adjustments);
        match plan.video {
            Some(VideoPlan::Encode {
                hdr,
                ten_bit,
                composed,
                ..
            }) => {
                assert!(!composed);
                (hdr, ten_bit, plan.tone)
            }
            other => panic!("{other:?}"),
        }
    };
    let sdr = with_pictures(VideoCodec::H264);
    let hdr10 = hdr_media(VideoCodec::Hevc, Hdr::Hdr10, Some(Hdr::Hdr10), false);
    let ipt = hdr_media(VideoCodec::Hevc, Hdr::DolbyVision, None, true);
    let layered = dolby_vision_media(7, Some(Hdr::Hdr10), false);
    for media in [&sdr, &hdr10, &ipt, &layered] {
        for (format, kind) in [
            (ColorFormat::Hdr10, Hdr::Hdr10),
            (ColorFormat::HdrP3, Hdr::Hdr10),
            (ColorFormat::Hlg, Hdr::Hlg),
        ] {
            let kept = (Some(kind), true, as_by_default);
            assert_eq!(planned(media, &every, format), kept, "{format:?}");
            // Fitted to SDR, by its own curves too where it's PQ.
            let fitted = (None, true, by(kind == Hdr::Hdr10));
            assert_eq!(planned(media, &[], format), fitted, "{format:?}");
        }
        let (hdr, _, tone) = planned(media, &every, ColorFormat::Sdr);
        assert_eq!((hdr, tone), (None, as_by_default), "nothing to fit");
    }
    // As its label says, it's sent as it is.
    let plain = plan(&sdr, &asking(device(&every), None)).unwrap();
    assert_eq!(plain.delivery, Delivery::File);
}

/// A device whose video can't be encoded here gets it as its label says.
#[test]
fn copies_video_read_as_other_colors_where_it_cant_be_re_encoded() {
    use ::hdr::ColorFormat;
    let vp9 = Profile {
        hls: Some(Segments::Fmp4),
        video: vec![VideoCodec::Vp9],
        ..Profile::default()
    };
    let read_as = Adjustments {
        colors: Some(ColorFormat::Hdr10),
        ..Adjustments::default()
    };
    let copied = plan(&with_pictures(VideoCodec::Vp9), &asking(vp9, Some(read_as))).unwrap();
    assert!(matches!(copied.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(copied.adjustments, None);
}
