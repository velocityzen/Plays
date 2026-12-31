use effects::Effects;

use super::*;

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
pub(super) fn with_pictures(codec: VideoCodec) -> MediaInfo {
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
        enhanced: false,
        own: Adjustments::default(),
        container_aspect: false,
        interlaced: false,
        in_band: false,
    };
    let audio = crate::media::AudioInfo {
        codec: AudioCodec::Aac,
        channels: 2,
        sample_rate: 48_000,
        bit_rate: None,
        deep: false,
        center: false,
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

/// Deinterlacing, deblocking and debanding are done only where the video's
/// re-encoded for something else: asked of video copied, or of a file a
/// device plays itself, it goes as it is, a frame each frame.
#[test]
fn filters_never_have_video_re_encoded() {
    let mut media = with_pictures(VideoCodec::H264);
    if let StreamKind::Video(video) = &mut media.streams[0].kind {
        video.interlaced = true;
    }
    let filters = Filters {
        deinterlace: true,
        deblock: Deblock::Strong,
        deband: Deband::Strong,
    };
    let request = |profile: Profile| CastRequest {
        filters,
        ..CastRequest::new(Source::File("film.mkv".into()), profile)
    };
    let copied = plan(&media, &request(Profile::default())).unwrap();
    assert_eq!(copied.delivery, Delivery::Hls(Segments::Ts));
    assert!(matches!(copied.video, Some(VideoPlan::Copy { .. })));
    assert_eq!(copied.filters, Filters::default());
    assert_eq!(copied.frame_rate(&media), Some(24.0));
    assert!(!copied.describe().contains("deinterlaced"));
    let mkv = Profile {
        files: vec![Container::Matroska],
        ..Profile::default()
    };
    let as_is = plan(&media, &request(mkv)).unwrap();
    assert_eq!(as_is.delivery, Delivery::File);
    assert_eq!(as_is.filters, Filters::default());
    assert_eq!(as_is.describe(), "as is");
}

/// `codec` in 10 bits, its HDR `hdr` and, without Dolby Vision, `base_hdr`;
/// in IPT, `ipt`.
pub(super) fn hdr_media(
    codec: VideoCodec,
    hdr: Hdr,
    base_hdr: Option<Hdr>,
    ipt: bool,
) -> MediaInfo {
    let mut media = with_pictures(codec);
    if let StreamKind::Video(video) = &mut media.streams[0].kind {
        video.bit_depth = 10;
        video.hdr = Some(hdr);
        video.base_hdr = base_hdr;
        video.ipt = ipt;
    }
    media
}

/// An Apple TV 4K, as AirPlay says: Dolby Vision profiles 5 and 8, in
/// fragmented MP4.
pub(super) fn apple_tv_4k() -> Profile {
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
pub(super) fn dolby_vision_media(profile: u8, base: Option<Hdr>, ipt: bool) -> MediaInfo {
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

/// Profile 7 whose enhancement layer adds to its base layer is composed,
/// HDR10 for a device that shows that, fitted to SDR for one that doesn't,
/// and never copied as its base layer alone; where
/// there's no encoder for it, it goes as its base layer, as a player
/// without Dolby Vision shows it, to a device that shows that base layer,
/// and to none other.
#[test]
fn composes_a_full_enhancement_layer_where_it_can() {
    use crate::testing::encodes_here;

    let mut media = dolby_vision_media(7, Some(Hdr::Hdr10), false);
    if let StreamKind::Video(video) = &mut media.streams[0].kind {
        video.enhanced = true;
    }
    let sdr = Profile {
        hls: Some(Segments::Ts),
        ..Profile::default()
    };
    // What each device is encoded as, tried in turn, with the HDR it then
    // shows; and whether it shows the base layer alone.
    let hdr10 = [
        (VideoCodec::Hevc, true, Some(Hdr::Hdr10)),
        (VideoCodec::H264, false, None),
    ];
    let sdr_only = [(VideoCodec::H264, false, None)];
    for (profile, encodings, shows_base) in [
        (apple_tv_4k(), &hdr10[..], true),
        (sdr, &sdr_only[..], false),
    ] {
        let request = CastRequest::new(Source::File("film.mkv".into()), profile.clone());
        let planned = plan(&media, &request);
        let encoded = (encodings.iter()).find(|&&(codec, ten_bit, _)| encodes_here(codec, ten_bit));
        let Some(&(_, _, hdr)) = encoded else {
            let base = matches!(
                &planned,
                Ok(Plan {
                    video: Some(VideoPlan::Copy {
                        dolby_vision: false,
                        ..
                    }),
                    ..
                })
            );
            let none = matches!(&planned, Err(Error::NoEncoder));
            assert!(
                if shows_base { base } else { none },
                "{profile:?}: {planned:?}"
            );
            continue;
        };
        let planned = planned.unwrap();
        assert!(
            matches!(
                planned.video,
                Some(VideoPlan::Encode { hdr: planned_hdr, composed: true, .. }) if planned_hdr == hdr
            ),
            "{profile:?}: {planned:?}"
        );
        assert!(planned.composes());
        assert!(
            planned
                .describe()
                .ends_with(", Dolby Vision's layers composed"),
            "{}",
            planned.describe()
        );
    }
}

/// A gamma alone leaves Dolby Vision that the device shows as it is,
/// unbent: repackaged with it, its sound delayed too, or its file sent to
/// a device that plays it.
#[test]
fn leaves_dolby_vision_the_device_shows_as_it_is_for_a_gamma_alone() {
    let gamma = Adjustments {
        gamma: 1.15,
        ..Adjustments::default()
    };
    let bent = |profile: Profile, delay| CastRequest {
        adjustments: Some(gamma),
        audio_delay: delay,
        ..CastRequest::new(Source::File("film.mkv".into()), profile)
    };
    for media in [
        dolby_vision_media(8, Some(Hdr::Hdr10), false),
        dolby_vision_media(5, None, true),
    ] {
        for delay in [0.0, 0.25] {
            let copied = plan(&media, &bent(apple_tv_4k(), delay)).unwrap();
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
            assert_eq!(copied.adjustments, None);
            assert_eq!(copied.audio_delay, delay);
            assert_eq!(copied.describe(), "repackaged");
        }
    }
    let plays_it = Profile {
        files: vec![Container::Matroska],
        ..apple_tv_4k()
    };
    let profile_8_1 = dolby_vision_media(8, Some(Hdr::Hdr10), false);
    let as_is = plan(&profile_8_1, &bent(plays_it, 0.0)).unwrap();
    assert_eq!(as_is.delivery, Delivery::File, "{as_is:?}");
    assert_eq!(as_is.adjustments, None);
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

#[test]
fn a_url_names_a_user_where_one_is_before_its_host_alone() {
    for named in [
        "http://viewer:secret@radio.example/live",
        "https://viewer@radio.example/live",
        "rtsp://admin:1234@192.168.1.9:554/cam",
        "http://:secret@radio.example/",
    ] {
        assert!(names_a_user(named), "{named}");
    }
    for unnamed in [
        "http://radio.example/live",
        "http://radio.example/by/me@home.mp3",
        "http://radio.example/live?from=me@home",
        "http://radio.example/live#me@home",
        "not a url @ all",
    ] {
        assert!(!names_a_user(unnamed), "{unnamed}");
    }
}

/// A player is sent the file as it is, whatever is asked: of any codecs,
/// in any container, with the streams picked, which it plays as it picks
/// them itself, and no subtitles drawn, sound delayed or picture changed,
/// which it shows itself.
#[test]
fn a_player_is_sent_the_file_as_it_is_whatever_is_asked() {
    let mut media = with_pictures(VideoCodec::Other);
    media.container = Container::Other;
    let asked = CastRequest {
        audio: Pick::Off,
        subtitles: Some(SubtitleSource::Track(2)),
        audio_delay: 0.5,
        adjustments: Some(Adjustments {
            turns: 1,
            ..Adjustments::default()
        }),
        filters: Filters {
            deinterlace: true,
            ..Filters::default()
        },
        ..CastRequest::new(Source::File("film.xyz".into()), Profile::player())
    };
    let plan = plan(&media, &asked).unwrap();
    assert_eq!(plan.delivery, Delivery::File);
    assert_eq!(
        plan.video,
        Some(VideoPlan::Copy {
            stream: 0,
            codec: VideoCodec::Other,
            dolby_vision: false,
        })
    );
    assert_eq!(plan.audio, None, "as picked");
    assert_eq!(plan.subtitles, None);
    assert_eq!(plan.audio_delay, 0.0);
    assert_eq!(plan.adjustments, None);
    assert_eq!(plan.filters, Filters::default());
    assert_eq!(plan.describe(), "as is");

    // The same of a stream, by its URL.
    let stream = CastRequest {
        source: Source::Stream {
            url: "https://example.com/live.m3u8".into(),
            certificate: None,
            live: true,
        },
        ..asked
    };
    assert_eq!(
        super::plan(&media, &stream).unwrap().delivery,
        Delivery::Direct
    );
}

/// Night mode, which every sound can have.
fn night_mode() -> Effects {
    Effects {
        night_mode: true,
        ..Effects::default()
    }
}

/// With an effect on, the sound is re-encoded though the device decodes it,
/// and the picture is still copied.
#[test]
fn effects_have_the_sound_re_encoded() {
    let mut mp4 = with_pictures(VideoCodec::H264);
    mp4.container = Container::Mp4;
    let request = |profile: Profile, effects| CastRequest {
        effects,
        ..CastRequest::new(Source::File("film.mp4".into()), profile)
    };
    let without = plan(&mp4, &request(Profile::default(), Effects::default())).unwrap();
    assert_eq!((without.delivery, without.effects), (Delivery::File, None));

    let with = plan(&mp4, &request(Profile::default(), night_mode())).unwrap();
    assert_eq!(with.delivery, Delivery::Hls(Segments::Ts));
    assert!(matches!(with.video, Some(VideoPlan::Copy { .. })));
    assert!(matches!(
        with.audio,
        Some(AudioPlan::Encode {
            to: AudioCodec::Aac,
            channels: 2,
            ..
        })
    ));
    assert!(with.effects.unwrap().shape.night_mode);
    assert_eq!(
        with.describe(),
        "repackaged, sound re-encoded to AAC, with sound effects"
    );

    // One that changes nothing in this sound has the file go as it is.
    let no_center = Effects {
        dialogue_boost: true,
        same_loudness: true,
        skip_silence: true,
        ..Effects::default()
    };
    let as_is = plan(&mp4, &request(Profile::default(), no_center)).unwrap();
    assert_eq!((as_is.delivery, as_is.effects), (Delivery::File, None));

    // Neither has a picture alone.
    let silent = CastRequest {
        audio: Pick::Off,
        ..request(Profile::default(), night_mode())
    };
    assert_eq!(plan(&mp4, &silent).unwrap().effects, None);
}

/// The device gets its own number of channels, the limiter on where that's
/// fewer than there are.
#[test]
fn sound_with_effects_mixed_down_is_limited() {
    let mut media = with_pictures(VideoCodec::H264);
    if let StreamKind::Audio(audio) = &mut media.streams[1].kind {
        audio.channels = 6;
    }
    for (max_channels, channels, limited) in [(2, 2, true), (6, 6, false), (8, 6, false)] {
        let request = CastRequest {
            effects: Effects {
                same_loudness: true,
                ..Effects::default()
            },
            loudness: Some(-10.0),
            ..CastRequest::new(
                Source::File("film.mkv".into()),
                Profile {
                    max_channels,
                    ..Profile::default()
                },
            )
        };
        let sent = plan(&media, &request).unwrap();
        assert!(
            matches!(sent.audio, Some(AudioPlan::Encode { channels: to, .. }) if to == channels)
        );
        assert_eq!(sent.effects.unwrap().shape.too_loud, limited);
    }
}

/// Its sound plays without them, and late as asked still.
#[test]
fn a_device_that_can_be_given_no_effects_plays_without_them() {
    let mut mp4 = with_pictures(VideoCodec::H264);
    mp4.container = Container::Mp4;
    if let StreamKind::Audio(audio) = &mut mp4.streams[1].kind {
        audio.codec = AudioCodec::Mp3;
    }
    let request = |profile: Profile, audio_delay| CastRequest {
        audio_delay,
        effects: night_mode(),
        ..CastRequest::new(Source::File("film.mp4".into()), profile)
    };
    // It takes files alone, or decodes only what isn't encoded here.
    let files = Profile {
        hls: None,
        audio: vec![AudioCodec::Mp3],
        ..Profile::default()
    };
    let sent = plan(&mp4, &request(files, 0.0)).unwrap();
    assert_eq!((sent.delivery, sent.effects), (Delivery::File, None));
    let mp3 = Profile {
        audio: vec![AudioCodec::Mp3],
        ..Profile::default()
    };
    let sent = plan(&mp4, &request(mp3, 0.25)).unwrap();
    assert_eq!(sent.delivery, Delivery::Hls(Segments::Ts));
    assert_eq!((sent.audio_delay, sent.effects), (0.25, None));
    assert!(matches!(sent.audio, Some(AudioPlan::Copy { .. })));
}

/// A job reads the sound from as much earlier as its effects go by, and as
/// it's sent later.
#[test]
fn sound_with_effects_is_read_from_a_little_before() {
    let media = with_pictures(VideoCodec::H264);
    let before = |effects, loudness, audio_delay| {
        let request = CastRequest {
            effects,
            loudness,
            audio_delay,
            ..CastRequest::new(Source::File("film.mkv".into()), Profile::default())
        };
        plan(&media, &request).unwrap().sound_before()
    };
    assert_eq!(before(Effects::default(), None, 0.0), 0.0);
    assert_eq!(before(Effects::default(), None, 0.25), 0.25);
    assert_eq!(before(night_mode(), None, 0.0), 0.5);
    assert_eq!(before(night_mode(), None, 0.25), 0.75);
    assert_eq!(before(night_mode(), None, -0.25), 0.5);
    let as_loud = Effects {
        same_loudness: true,
        ..Effects::default()
    };
    // Turned down, it goes by nothing. Turned up, it's limited.
    assert_eq!(before(as_loud, Some(-10.0), 0.0), 0.0);
    assert_eq!(before(as_loud, Some(-25.0), 0.0), 0.5);
}

/// The profile of a device sent all as it is, which plays none of what is
/// made for it but WAV.
fn all_as_it_is() -> Profile {
    Profile {
        sends_as_is: true,
        files: Vec::new(),
        hls: None,
        sound_stream: vec![Container::Wav],
        audio: vec![AudioCodec::Pcm],
        max_channels: 1,
        ..Profile::default()
    }
}

/// A song of `streams` sounds, of no codec or container known.
fn song(streams: usize) -> MediaInfo {
    let mut media = with_pictures(VideoCodec::Other);
    media.container = Container::Other;
    let mut sound = media.streams.swap_remove(1);
    if let StreamKind::Audio(audio) = &mut sound.kind {
        audio.codec = AudioCodec::Other;
    }
    media.streams = (0..streams)
        .map(|index| crate::media::StreamInfo {
            index,
            ..sound.clone()
        })
        .collect();
    media
}

/// Whatever is in the file, and is to be done to it.
#[test]
fn a_device_sent_all_as_it_is_gets_the_file_untouched() {
    let asked = CastRequest {
        audio_delay: 0.5,
        ..CastRequest::new(Source::File("song.xyz".into()), all_as_it_is())
    };
    for audio in [Pick::Best, Pick::Stream(0)] {
        let asked = CastRequest {
            audio,
            ..asked.clone()
        };
        let sent = plan(&song(2), &asked).unwrap();
        assert_eq!(sent.delivery, Delivery::File);
        assert_eq!(sent.describe(), "as is");
        assert_eq!(sent.audio_delay, 0.0);
    }
}

/// Effects are made in the sound, as the device has none of its own.
#[test]
fn a_device_sent_all_as_it_is_gets_the_effects_in_a_wav() {
    let asked = |effects| CastRequest {
        effects,
        ..CastRequest::new(Source::File("song.xyz".into()), all_as_it_is())
    };
    let sent = plan(&song(1), &asked(night_mode())).unwrap();
    assert_eq!(sent.delivery, Delivery::Sound(Container::Wav));
    assert!(sent.effects.is_some());
    // None that changes it, or a song with no end, which no WAV holds.
    let boost = Effects {
        dialogue_boost: true,
        ..Effects::default()
    };
    let mut endless = song(1);
    endless.duration = None;
    for (song, effects) in [(song(1), boost), (endless, night_mode())] {
        let sent = plan(&song, &asked(effects)).unwrap();
        assert_eq!((sent.delivery, sent.effects), (Delivery::File, None));
    }
}

/// It can't be told of another sound of the file: that's made for it.
#[test]
fn a_device_sent_all_as_it_is_gets_another_sound_picked_made_for_it() {
    let asked = |audio| CastRequest {
        audio,
        ..CastRequest::new(Source::File("song.xyz".into()), all_as_it_is())
    };
    let sent = plan(&song(2), &asked(Pick::Stream(1))).unwrap();
    assert_eq!(sent.delivery, Delivery::Sound(Container::Wav));
    assert_eq!(sent.audio_stream(), Some(1));
    let none = plan(&song(2), &asked(Pick::Off));
    assert!(matches!(none, Err(Error::Unsupported(_))), "{none:?}");
    let empty = plan(&song(0), &asked(Pick::Best));
    assert!(matches!(empty, Err(Error::Unsupported(_))), "{empty:?}");
}

/// The URL of a stream, unless that names a password, or is of a playlist.
#[test]
fn a_device_sent_all_as_it_is_fetches_a_stream_that_is_one_file_itself() {
    let delivery = |url: &str, container| {
        let source = Source::Stream {
            url: url.into(),
            certificate: None,
            live: false,
        };
        let media = MediaInfo {
            container,
            ..song(1)
        };
        plan(&media, &CastRequest::new(source, all_as_it_is()))
            .unwrap()
            .delivery
    };
    let made = Delivery::Sound(Container::Wav);
    let song = "https://example.com/song.xyz";
    assert_eq!(delivery(song, Container::Other), Delivery::Direct);
    let told = "https://me:secret@example.com/song.xyz";
    assert_eq!(delivery(told, Container::Other), made);
    assert_eq!(delivery(song, Container::Hls), made);
}

/// A stream whose server proves its identity with a certificate that no
/// authority signed goes to a device through the server here, because the
/// device gets no certificate and cannot open the URL. Without a
/// certificate, the device gets the URL. Another player gets the URL in both
/// cases, because it also gets the certificate.
#[test]
fn a_stream_with_a_certificate_goes_through_the_server_to_all_but_a_player() {
    let delivery = |media: &MediaInfo, certificate: Option<&str>, profile: Profile| {
        let source = Source::Stream {
            url: "https://192.168.1.9:4000/token/media".into(),
            certificate: certificate.map(str::to_owned),
            live: false,
        };
        plan(media, &CastRequest::new(source, profile))
            .unwrap()
            .delivery
    };
    let film = in_mp4(VideoCodec::H264, false);
    let playlist = MediaInfo {
        container: Container::Hls,
        ..film.clone()
    };
    let hls = Delivery::Hls(Segments::Ts);
    let wav = Delivery::Sound(Container::Wav);
    for (media, profile, served) in [
        (&film, Profile::default(), hls),
        (&playlist, Profile::default(), hls),
        (&song(1), all_as_it_is(), wav),
    ] {
        let container = media.container;
        assert_eq!(
            delivery(media, None, profile.clone()),
            Delivery::Direct,
            "{container:?}"
        );
        assert_eq!(
            delivery(media, Some("PEM"), profile),
            served,
            "{container:?}"
        );
        for certificate in [None, Some("PEM")] {
            assert_eq!(
                delivery(media, certificate, Profile::player()),
                Delivery::Direct,
                "{container:?}"
            );
        }
    }
}

/// Another device, not a player of its own, isn't sent the file of what
/// it can't play.
#[test]
fn a_device_that_is_no_player_isnt_sent_what_it_cant_play() {
    let mut media = with_pictures(VideoCodec::Other);
    media.container = Container::Other;
    let request = CastRequest::new(Source::File("film.xyz".into()), Profile::default());
    assert!(!matches!(
        plan(&media, &request),
        Ok(Plan {
            delivery: Delivery::File,
            ..
        })
    ));
    assert!(!Profile::default().is_player);
    assert!(Profile::player().is_player);
}

/// A file of `codec` in MP4, its parameter sets in its pictures where
/// `in_band`, with text subtitles beside its AAC stereo.
fn in_mp4(codec: VideoCodec, in_band: bool) -> MediaInfo {
    let mut media = with_pictures(codec);
    media.container = Container::Mp4;
    for stream in &mut media.streams {
        match &mut stream.kind {
            StreamKind::Video(video) => video.in_band = in_band,
            StreamKind::Subtitle { text, .. } => *text = true,
            _ => {}
        }
    }
    media
}

/// A device that doesn't play video whose parameter sets come in its
/// pictures, as Apple's players don't, gets a file of it repackaged, as
/// HLS. Tagged as its header holds them, the file goes as it is, and to
/// any other device whatever its tag.
#[test]
fn a_file_tagged_with_its_parameter_sets_in_its_pictures_goes_as_it_is_where_the_device_plays_it() {
    let apple = Profile {
        in_band: false,
        ..Profile::default()
    };
    let file = |media: &MediaInfo, profile: &Profile| {
        let request = CastRequest::new(Source::File("film.mp4".into()), profile.clone());
        plan(media, &request).unwrap()
    };
    assert_eq!(
        file(&in_mp4(VideoCodec::H264, false), &apple).delivery,
        Delivery::File
    );
    let repackaged = file(&in_mp4(VideoCodec::H264, true), &apple);
    assert_eq!(repackaged.delivery, Delivery::Hls(Segments::Ts));
    assert!(
        matches!(repackaged.video, Some(VideoPlan::Copy { .. })),
        "repackaged, not re-encoded: {:?}",
        repackaged.video
    );
    assert_eq!(
        file(&in_mp4(VideoCodec::H264, true), &Profile::default()).delivery,
        Delivery::File
    );

    // The same of a stream it would fetch itself.
    let stream = CastRequest::new(
        Source::Stream {
            url: "https://example.com/film.mp4".into(),
            certificate: None,
            live: false,
        },
        apple,
    );
    assert_eq!(
        plan(&in_mp4(VideoCodec::H264, false), &stream)
            .unwrap()
            .delivery,
        Delivery::Direct
    );
    assert_ne!(
        plan(&in_mp4(VideoCodec::H264, true), &stream)
            .unwrap()
            .delivery,
        Delivery::Direct
    );
}

/// Text subtitles go beside a file to a device that shows them there. One
/// that takes them from the HLS playlist alone gets HLS while it's to show
/// them, and the file again once they're off.
#[test]
fn subtitles_go_beside_a_file_or_in_hls_to_a_device_that_takes_them_only_there() {
    let media = in_mp4(VideoCodec::H264, false);
    let request = |subtitles: Option<SubtitleSource>, profile: Profile| CastRequest {
        subtitles,
        ..CastRequest::new(Source::File("film.mp4".into()), profile)
    };
    let picked = Some(SubtitleSource::Track(2));
    let beside = plan(&media, &request(picked.clone(), Profile::default())).unwrap();
    assert_eq!(beside.delivery, Delivery::File);
    assert_eq!(beside.subtitles, None);

    let playlist_only = Profile {
        subtitles_beside: false,
        ..Profile::default()
    };
    let in_hls = plan(&media, &request(picked, playlist_only.clone())).unwrap();
    assert_eq!(in_hls.delivery, Delivery::Hls(Segments::Ts));
    assert_eq!(in_hls.subtitles, None, "in the playlist, not drawn");
    assert!(matches!(in_hls.video, Some(VideoPlan::Copy { .. })));

    let off = plan(&media, &request(None, playlist_only)).unwrap();
    assert_eq!(off.delivery, Delivery::File);
}

#[test]
fn a_clip_has_more_bits_than_its_file_but_not_without_end() {
    let cast = 8_000_000;
    assert_eq!(clip_bit_rate(cast, Some(6_000_000)), 9_000_000);
    assert_eq!(clip_bit_rate(cast, None), 16_000_000, "unknown");
    assert_eq!(clip_bit_rate(cast, Some(0)), MIN_RATE);
    for rate in [90_000_000, u64::MAX] {
        assert_eq!(clip_bit_rate(cast, Some(rate)), 32_000_000);
    }
    // The smallest a cast has.
    assert_eq!(clip_bit_rate(MIN_RATE, Some(1)), MIN_RATE);
}
