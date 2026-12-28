use chromecast::fake::{FakeDevice, Kind};
use serde_json::json;

use super::*;
use crate::cast::target::Cover;
use crate::files::Folder;
use crate::testing;
use media::Tags;

fn video(profile: &Profile) -> Vec<VideoCodec> {
    profile.video.clone()
}

#[test]
fn the_first_chromecasts_get_h264_up_to_1080p_and_their_files() {
    let first = profile("Chromecast", true);
    assert_eq!(video(&first), [VideoCodec::H264, VideoCodec::Vp8]);
    assert_eq!(first.audio, SOUND);
    assert_eq!(first.files, FILES);
    assert_eq!(first.max_size, Some(FULL_HD));
    assert_eq!(first.max_bit_depth, 8);
    assert!(first.hdr.is_empty());
    assert_eq!(first.hls, Some(Segments::Ts));
    assert!(first.fetches_urls);
    assert!(!first.hls_subtitles, "they go beside it");
    assert!(!first.stream);
}

#[test]
fn an_ultra_and_a_google_tv_get_hevc_vp9_and_hdr() {
    let ultra = profile("Chromecast Ultra", true);
    assert_eq!(
        video(&ultra),
        [
            VideoCodec::H264,
            VideoCodec::Hevc,
            VideoCodec::Vp9,
            VideoCodec::Vp8
        ]
    );
    assert_eq!(ultra.max_size, Some(UHD));
    assert_eq!(ultra.max_bit_depth, 10);
    assert_eq!(ultra.hdr, [Hdr::Hdr10]);
    assert_eq!(ultra.hls, Some(Segments::Fmp4));

    let google_tv = profile("Chromecast with Google TV", true);
    assert_eq!(video(&google_tv), video(&ultra));
    assert_eq!(google_tv.max_size, Some(UHD));
    assert_eq!(google_tv.hdr, [Hdr::Hdr10, Hdr::Hlg]);

    let hd = profile("Chromecast HD", true);
    assert_eq!(video(&hd), video(&ultra));
    assert_eq!(hd.max_size, Some(FULL_HD), "the HD one");
    assert_eq!(hd.hdr, [Hdr::Hdr10, Hdr::Hlg]);
    assert_eq!(hd.max_bit_depth, 10);
}

#[test]
fn a_google_tv_streamer_gets_av1_too() {
    let streamer = profile("Google TV Streamer", true);
    assert!(streamer.video.contains(&VideoCodec::Av1));
    assert!(streamer.video.contains(&VideoCodec::Hevc));
    assert_eq!(streamer.max_size, Some(UHD));
    assert_eq!(streamer.hls, Some(Segments::Fmp4));
}

#[test]
fn any_other_tv_gets_h264_and_aac() {
    let other = profile("BRAVIA 4K VH2", true);
    assert_eq!(video(&other), [VideoCodec::H264]);
    assert_eq!(other.audio, [AudioCodec::Aac]);
    assert_eq!(other.files, [Container::Mp4]);
    assert_eq!(other.max_size, Some(FULL_HD));
    assert_eq!(other.hls, Some(Segments::Ts));
    assert!(!other.hls_subtitles);
}

#[test]
fn a_speaker_gets_sound_as_files_or_hls() {
    for model in ["Google Nest Mini", "Google Cast Group", "Chromecast"] {
        let speaker = profile(model, false);
        assert_eq!(speaker.files, FILES, "{model}");
        assert_eq!(speaker.audio, SOUND, "{model}");
        assert_eq!(speaker.hls, Some(Segments::Ts), "{model}");
        assert_eq!(speaker.max_channels, 2, "{model}");
    }
}

#[test]
fn subtitles_look_as_settings_say() {
    let settings = SubtitleStyle {
        font: "Avenir".into(),
        weight: SubtitleWeight::Bold,
        size: 1.5,
        color: Rgb(0xffcc00),
        edge: SubtitleEdge::Shadow,
        edge_color: Rgb(0x102030),
        background: Rgb(0x000000),
        background_opacity: 0.5,
        ..SubtitleStyle::default()
    };
    assert_eq!(
        style(&settings),
        TextTrackStyle {
            foreground: Color([0xff, 0xcc, 0x00, 0xff]),
            background: Color([0, 0, 0, 0x80]),
            edge: Edge::DropShadow,
            edge_color: Color([0x10, 0x20, 0x30, 0xff]),
            font_scale: 1.5,
            font_family: Some("Avenir".into()),
            generic_family: FontFamily::SansSerif,
            bold: true,
            italic: false,
        }
    );
    let plain = style(&SubtitleStyle {
        font: String::new(),
        weight: SubtitleWeight::Medium,
        edge: SubtitleEdge::Outline,
        background_opacity: 0.0,
        ..SubtitleStyle::default()
    });
    assert_eq!(plain.font_family, None, "the device's own");
    assert!(!plain.bold);
    assert_eq!(plain.edge, Edge::Outline);
    assert_eq!(plain.background.0[3], 0, "no box");
    let none = style(&SubtitleStyle {
        edge: SubtitleEdge::None,
        ..SubtitleStyle::default()
    });
    assert_eq!(none.edge, Edge::None);
}

/// The receiver shows the cover with the title, a video's as a song's, and
/// is told of none where there is none.
#[test]
fn a_cover_is_loaded_with_what_it_is_the_cover_of() {
    let load = |sound: bool, cover: Option<Cover>| Load {
        certificate: None,
        url: "http://192.0.2.1:1/t/media".into(),
        mime: if sound { "audio/flac" } else { "video/mp4" }.into(),
        protocol_info: String::new(),
        tags: Tags::titled("America"),
        cover,
        sound,
        duration: Some(60.0),
        live: false,
        segments: None,
        file: true,
        start: 0.0,
        autoplay: true,
        volume: 1.0,
        muted: false,
        subtitles: None,
        picture_here: false,
        starts_at_url: false,
        played: None,
        cast_id: String::new(),
    };
    let cover = Cover {
        certificate: None,
        url: "http://192.0.2.1:1/t/beside1.jpg".into(),
        png: false,
        size: Some((600, 375)),
    };
    for sound in [true, false] {
        let media = media_of(&load(sound, Some(cover.clone())));
        assert_eq!(media.title.as_deref(), Some("America"));
        assert_eq!(
            media.cover,
            Some(Image {
                url: cover.url.clone(),
                size: Some((600, 375)),
            })
        );
        assert_eq!(media_of(&load(sound, None)).cover, None);
    }
}

/// A song says whose it is, by its album's artist where it has none of its
/// own. A video, a film's sound or a radio is no song.
#[test]
fn only_sound_with_an_artist_or_an_album_is_a_song() {
    let named = |text: &str| Some(text.to_owned());
    let tags = Tags {
        title: named("America"),
        artist: named("Simon & Garfunkel"),
        album: named("Bookends"),
        album_artist: named("Various Artists"),
        ..Tags::default()
    };
    assert_eq!(
        song(true, &tags),
        Some(Song {
            artist: named("Simon & Garfunkel"),
            album: named("Bookends"),
            album_artist: named("Various Artists"),
        })
    );
    let by_many = Tags {
        artist: None,
        album: None,
        ..tags.clone()
    };
    assert_eq!(
        song(true, &by_many),
        Some(Song {
            artist: named("Various Artists"),
            album: None,
            album_artist: named("Various Artists"),
        })
    );
    assert_eq!(song(false, &tags), None);
    assert_eq!(song(true, &Tags::titled("News at Ten")), None);
}

/// Without a test's hooks, Chromecast casting finds no device but those it
/// looks for.
#[test]
fn without_a_tests_hooks_chromecast_finds_no_more() {
    use crate::hooks::Unhooked;

    assert_eq!(size_of::<Unhooked>(), 0);
    assert!(Unhooked.found().is_empty());
}

/// A session with `device`, as casting to it starts one.
fn session_with(device: &FakeDevice) -> Box<dyn Session> {
    let certificates = Arc::new(Certificates::load(&Folder::default()));
    let target = ChromecastTarget::with(vec![device.device()], certificates);
    let found = target.devices().remove(0);
    target.connect(&found).expect("a session")
}

/// A clip to play, at `name`.
fn clip(name: &str) -> Load {
    Load {
        certificate: None,
        url: format!("http://192.0.2.1:8080/cast/{name}"),
        mime: "video/mp4".into(),
        protocol_info: "http-get:*:video/mp4:*".into(),
        tags: Tags::titled(name),
        cover: None,
        sound: false,
        duration: Some(60.0),
        live: false,
        segments: None,
        file: true,
        start: 0.0,
        autoplay: true,
        volume: 1.0,
        muted: false,
        subtitles: None,
        picture_here: false,
        starts_at_url: false,
        played: None,
        cast_id: String::new(),
    }
}

fn english(name: &str) -> Subtitles {
    Subtitles {
        source: SubtitleSource::Track(0),
        webvtt_url: format!("http://192.0.2.1:8080/cast/{name}.vtt"),
        srt_url: format!("http://192.0.2.1:8080/cast/{name}.srt"),
        language: Some("eng".into()),
        name: "English".into(),
        style: SubtitleStyle::default(),
    }
}

/// How many times `device` was sent `kind` on the media channel.
fn sent(device: &FakeDevice, kind: &str) -> usize {
    let state = device.state();
    (state.received("urn:x-cast:com.google.cast.media", kind)).len()
}

/// The status once `wanted` says so, asked again as the device says more.
fn status_until(session: &mut dyn Session, wanted: impl Fn(&Status) -> bool) -> Status {
    loop {
        let seen = testing::changes();
        let status = session.status().expect("a status");
        if wanted(&status) {
            return status;
        }
        testing::wait_for_change(seen);
    }
}

/// A TV is given what's next once it plays, once, with its subtitles, and
/// goes on to it by itself, which the session says once. That's as loud as
/// the block is, not as loud as each starts, and is what other subtitles
/// and commands are for.
#[test]
fn a_tv_goes_on_to_what_its_given_next() {
    let tv = FakeDevice::start(Kind::Tv);
    let mut session = session_with(&tv);
    let first = Load {
        volume: 0.5,
        ..clip("first.mp4")
    };
    session.load(&first).unwrap();
    let next = Load {
        subtitles: Some(english("next")),
        duration: Some(30.0),
        ..clip("next.mp4")
    };
    session.set_next(Some(&next)).unwrap();
    assert_eq!(sent(&tv, "QUEUE_INSERT"), 0, "not told yet");
    session.status().unwrap();
    session.status().unwrap();
    assert_eq!(sent(&tv, "QUEUE_INSERT"), 1, "once");
    assert!(session.takes_next() && !session.take_went_on());

    tv.go_on();
    let there = session.status().unwrap();
    assert_eq!(
        (there.state, there.position),
        (State::Playing, Seconds(0.0))
    );
    assert_eq!(there.duration, Some(Seconds(30.0)));
    assert!(session.take_went_on());
    assert!(!session.take_went_on(), "once");
    {
        let state = tv.state();
        let playing = state.playing.as_ref().unwrap();
        assert_eq!(playing.media["contentId"], next.url);
        assert_eq!(playing.active_tracks, [TRACK]);
        assert_eq!(playing.volume, 0.5);
    }
    session.pause().unwrap();
    session.play().unwrap();
    // The same subtitles are only shown or not; others are loaded with it.
    let loads = sent(&tv, "LOAD");
    session.set_subtitles(None).unwrap();
    session.set_subtitles(Some(&english("next"))).unwrap();
    assert_eq!(sent(&tv, "LOAD"), loads);
    let other = Subtitles {
        source: SubtitleSource::Track(1),
        ..english("other")
    };
    session.set_subtitles(Some(&other)).unwrap();
    let state = tv.state();
    let media = &state.playing.as_ref().unwrap().media;
    assert_eq!(media["contentId"], next.url);
}

/// At full volume, a TV that went on isn't told how loud to be.
#[test]
fn at_full_volume_a_tv_that_went_on_isnt_told_so() {
    let tv = FakeDevice::start(Kind::Tv);
    let mut session = session_with(&tv);
    session.load(&clip("first.mp4")).unwrap();
    session.set_next(Some(&clip("next.mp4"))).unwrap();
    session.status().unwrap();
    tv.go_on();
    session.status().unwrap();
    assert!(session.take_went_on());
    assert_eq!(sent(&tv, "SET_VOLUME"), 0);
}

/// Louder than full here, a TV plays at its full volume, the most it takes.
#[test]
fn above_full_volume_a_tv_is_told_full() {
    let tv = FakeDevice::start(Kind::Tv);
    let mut session = session_with(&tv);
    let loud = Load {
        volume: 1.5,
        ..clip("first.mp4")
    };
    session.load(&loud).unwrap();
    assert_eq!(tv.state().playing.as_ref().unwrap().volume, 1.0);
    session.set_volume(0.5, false).unwrap();
    assert_eq!(tv.state().playing.as_ref().unwrap().volume, 0.5);
    session.set_volume(2.0, false).unwrap();
    assert_eq!(tv.state().playing.as_ref().unwrap().volume, 1.0);
}

/// Loaded again, as with other subtitles, a TV is given what's next again.
#[test]
fn a_tv_loaded_again_is_given_whats_next_again() {
    let tv = FakeDevice::start(Kind::Tv);
    let mut session = session_with(&tv);
    session.load(&clip("first.mp4")).unwrap();
    session.set_next(Some(&clip("next.mp4"))).unwrap();
    session.status().unwrap();
    session.set_subtitles(Some(&english("first"))).unwrap();
    session.status().unwrap();
    assert_eq!(sent(&tv, "QUEUE_INSERT"), 2);
    tv.go_on();
    session.status().unwrap();
    assert!(session.take_went_on());
}

/// A TV that refuses what's next plays on to its end, and is given nothing
/// more to play next.
#[test]
fn a_tv_that_refuses_whats_next_plays_on() {
    let tv = FakeDevice::start(Kind::Tv);
    tv.state().refuse_queue = true;
    let mut session = session_with(&tv);
    session.load(&clip("first.mp4")).unwrap();
    assert!(session.takes_next(), "till it's seen not to");
    session.set_next(Some(&clip("next.mp4"))).unwrap();
    assert_eq!(session.status().unwrap().state, State::Playing);
    assert!(!session.takes_next());
    session.status().unwrap();
    assert_eq!(sent(&tv, "QUEUE_INSERT"), 1, "not asked again");
    tv.finish();
    status_until(&mut *session, |status| status.state == State::Ended);
    assert!(!session.take_went_on());
}

/// What isn't next any more is taken back, or another is given in its
/// place, which the TV goes on to.
#[test]
fn a_tv_is_told_of_whats_next_as_it_changes() {
    let tv = FakeDevice::start(Kind::Tv);
    let mut session = session_with(&tv);
    session.load(&clip("first.mp4")).unwrap();
    session.set_next(Some(&clip("next.mp4"))).unwrap();
    session.set_next(None).unwrap();
    session.status().unwrap();
    assert_eq!(sent(&tv, "QUEUE_INSERT"), 0, "it wasn't given it yet");
    assert_eq!(sent(&tv, "QUEUE_REMOVE"), 0);
    session.set_next(Some(&clip("next.mp4"))).unwrap();
    session.status().unwrap();
    session.set_next(Some(&clip("other.mp4"))).unwrap();
    assert_eq!(sent(&tv, "QUEUE_REMOVE"), 1);
    session.status().unwrap();
    tv.go_on();
    session.status().unwrap();
    assert!(session.take_went_on());
    let state = tv.state();
    let media = &state.playing.as_ref().unwrap().media;
    assert_eq!(media["contentId"], clip("other.mp4").url);
}

/// A TV that goes on to what it doesn't take back is paused there, and what
/// it played is at its end; it plays what it's given then.
#[test]
fn a_tv_that_goes_on_to_what_isnt_next_any_more_is_paused() {
    let tv = FakeDevice::start(Kind::Tv);
    let mut session = session_with(&tv);
    session.load(&clip("first.mp4")).unwrap();
    session.set_next(Some(&clip("next.mp4"))).unwrap();
    session.status().unwrap();
    tv.state().refuse_queue = true;
    session.set_next(None).unwrap();
    tv.go_on();
    for _ in 0..2 {
        let ended = session.status().unwrap();
        assert_eq!((ended.state, ended.position), (State::Ended, Seconds(60.0)));
    }
    assert!(!session.take_went_on());
    assert_eq!(tv.state().playing.as_ref().unwrap().state, "PAUSED");

    // What it said of that may come after it's given something else.
    let strayed_to = tv.state().playing.as_ref().unwrap().media_session;
    session.load(&clip("first.mp4")).unwrap();
    let late = json!({
        "mediaSessionId": strayed_to,
        "playerState": "PAUSED",
        "currentTime": 0.0,
        "media": {"contentId": clip("next.mp4").url},
    });
    let late = json!({"type": "MEDIA_STATUS", "requestId": 0, "status": [late]});
    tv.say("urn:x-cast:com.google.cast.media", &late);
    // Which it has by the time it's told something more.
    session.set_volume(0.5, false).unwrap();
    assert_eq!(session.status().unwrap().state, State::Playing);
}

/// A TV that went on by itself just before it's given another file, to what
/// was next or to what isn't any more, plays that file: it isn't said to have
/// gone on, over, or paused.
#[test]
fn a_tv_given_a_file_as_it_goes_on_plays_that_file() {
    for called_off in [true, false] {
        let tv = FakeDevice::start(Kind::Tv);
        let mut session = session_with(&tv);
        session.load(&clip("first.mp4")).unwrap();
        session.set_next(Some(&clip("next.mp4"))).unwrap();
        session.status().unwrap();
        if called_off {
            tv.state().refuse_queue = true;
            session.set_next(None).unwrap();
        }
        tv.go_on();
        // It's heard to have by the time it's told something more.
        session.set_volume(0.5, false).unwrap();
        session.load(&clip("other.mp4")).unwrap();
        assert!(!session.take_went_on(), "called off: {called_off}");
        assert_eq!(session.status().unwrap().state, State::Playing);
        let state = tv.state();
        let playing = state.playing.as_ref().unwrap();
        assert_eq!(playing.media["contentId"], clip("other.mp4").url);
        assert_eq!(playing.state, "PLAYING", "called off: {called_off}");
    }
}

/// A TV that goes on in a media session of its own is asked there; and how
/// long the file before was isn't said of one that's of no known length.
#[test]
fn a_tv_that_goes_on_in_another_media_session_is_asked_there() {
    let tv = FakeDevice::start(Kind::Tv);
    let mut session = session_with(&tv);
    session.load(&clip("first.mp4")).unwrap();
    let next = Load {
        duration: None,
        ..clip("next.mp4")
    };
    session.set_next(Some(&next)).unwrap();
    assert_eq!(session.status().unwrap().duration, Some(Seconds(60.0)));
    tv.go_on_anew();
    tv.state().playing.as_mut().unwrap().position = 3.0;
    let there = session.status().unwrap();
    assert_eq!(
        (there.state, there.position),
        (State::Playing, Seconds(3.0))
    );
    assert_eq!(there.duration, None);
    assert!(session.take_went_on());
}
