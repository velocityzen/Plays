use dlna::fake::{FakeRenderer, Kind as Renderer};
use futures::executor::LocalPool;
use futures::task::LocalSpawnExt as _;
use network::events::{Events, events, wait};

use super::*;
use crate::cast::listed::Rang;
use crate::cast::target::Cover;
use crate::testing;

#[test]
fn media_starts_at_its_url_from_where_it_is_to_start() {
    let media = Media {
        url: "http://plays/1/sound.aac".into(),
        kind: Kind::Audio,
        mime: "audio/aac".into(),
        features: None,
        title: None,
        artist: None,
        album: None,
        album_artist: None,
        cover: None,
        duration: Some(10.0),
        size: None,
        subtitles: None,
    };
    let from = starting_at(&media, 2.5);
    assert_eq!(from.url, "http://plays/1/sound.aac?start=2.500");
    assert_eq!(from.duration, Some(7.5), "what's left of it");
    assert_eq!(starting_at(&media, 0.0), media);
    let queried = Media {
        url: "http://plays/1/sound.aac?token=1".into(),
        ..media
    };
    assert_eq!(
        starting_at(&queried, 1.0).url,
        "http://plays/1/sound.aac?token=1&start=1.000"
    );
}

/// `learn` on the test's thread, as renderers are found: what it knows,
/// and those it asks, each on a thread of its own as in the app.
struct Learning {
    found: Events<Found>,
    rung: Receiver<Rang>,
    known: Arc<Mutex<Known>>,
    pool: LocalPool,
}

impl Learning {
    fn new() -> Self {
        let (found, finding) = events();
        let (bell, rung) = Bell::new();
        let known = Arc::new(Mutex::new(Known::default()));
        let pool = LocalPool::new();
        let learned = Arc::clone(&known);
        pool.spawner()
            .spawn_local(async move { learn(finding, &learned, &bell).await })
            .unwrap();
        Self {
            found,
            rung,
            known,
            pool,
        }
    }

    /// `learn` told of `found`, and done with it.
    fn find(&mut self, found: Found) {
        assert!(self.found.tell(found));
        self.pool.run_until_stalled();
    }

    /// Once `so`, however long those asked take to answer.
    fn until(&self, so: impl Fn(&Known) -> bool) {
        testing::until(|| so(&self.known.lock()));
    }

    fn learned(&self, id: &str) -> bool {
        self.known.lock().plays.contains_key(id)
    }
}

/// Each renderer's answer held: once asked, it's taken and its answer
/// waits.
fn holding(renderers: &[&FakeRenderer]) {
    for renderer in renderers {
        renderer.state().answers_held = true;
    }
}

fn let_go(renderers: &[&FakeRenderer]) {
    for renderer in renderers {
        renderer.state().answers_held = false;
    }
}

/// Once `renderer` holds its answer to being asked what it plays.
fn asked_and_held(renderer: &FakeRenderer) {
    assert!(renderer.wait_for(|state| {
        state.answers_waiting > 0 && !state.received("GetProtocolInfo").is_empty()
    }));
}

#[test]
fn a_renderer_slow_to_say_what_it_plays_holds_up_no_other() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let speaker = FakeRenderer::start(Renderer::Speaker);
    let (slow, quick) = (tv.device(), speaker.device());
    holding(&[&tv]);
    let mut learning = Learning::new();
    learning.find(Found::Added(slow.clone()));
    learning.find(Found::Added(quick.clone()));
    asked_and_held(&tv);
    learning.until(|known| known.plays.contains_key(&quick.id));
    assert!(!learning.learned(&slow.id), "the slow one still asked");
    let_go(&[&tv]);
    learning.until(|known| known.plays.contains_key(&slow.id));
    learning.until(|known| known.askers == 0);
    assert_eq!(learning.known.lock().counted.get(), 2);
}

/// It rings as what's known of a renderer changes: as it's found, answers,
/// moves and goes.
#[test]
fn the_bell_rings_as_a_renderer_is_found_answers_moves_and_goes() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let device = tv.device();
    holding(&[&tv]);
    let mut learning = Learning::new();
    learning.find(Found::Added(device.clone()));
    assert!(learning.rung.try_recv().is_ok(), "found");
    asked_and_held(&tv);
    assert!(learning.rung.try_recv().is_err(), "nothing new");
    let_go(&[&tv]);
    assert!(wait(&mut learning.rung).is_some());
    assert!(learning.learned(&device.id), "answered");

    let elsewhere = FakeRenderer::start(Renderer::Tv);
    let moved = dlna::Device {
        id: device.id.clone(),
        ..elsewhere.device()
    };
    let there = moved.address();
    // Its address is known at once, before it's asked there.
    learning.find(Found::Changed(moved.clone()));
    let address = |learning: &Learning| {
        let known = learning.known.lock();
        known.found.get(&device.id).and_then(dlna::Device::address)
    };
    assert_ne!(address(&learning), device.address());
    assert_eq!(address(&learning), there);
    assert!(learning.rung.try_recv().is_ok(), "moved");
    learning.find(Found::Removed(moved));
    assert_eq!(address(&learning), None);
    assert!(learning.rung.try_recv().is_ok(), "gone");
}

#[test]
fn a_renderer_gone_while_asked_is_forgotten_once_it_answers() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let device = tv.device();
    let id = device.id.clone();
    holding(&[&tv]);
    let mut learning = Learning::new();
    learning.find(Found::Added(device.clone()));
    asked_and_held(&tv);
    learning.find(Found::Removed(device));
    assert_eq!(learning.known.lock().asking.get(&id), Some(&true), "gone");
    let_go(&[&tv]);
    learning.until(|known| known.askers == 0);
    let known = learning.known.lock();
    assert!(!known.plays.contains_key(&id), "what it said counted");
    assert!(known.asking.is_empty());
    assert_eq!(known.counted.get(), 0);
}

#[test]
fn a_renderer_found_again_and_again_as_its_asked_is_asked_once_more_after() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let device = tv.device();
    holding(&[&tv]);
    let mut learning = Learning::new();
    learning.find(Found::Added(device.clone()));
    asked_and_held(&tv);
    for _ in 0..20 {
        learning.find(Found::Changed(device.clone()));
    }
    // Once, as last found, to be asked again; what it says first not
    // counting: the threads started for it gone, none to ask.
    learning.until(|known| known.askers == 1);
    {
        let known = learning.known.lock();
        assert_eq!(known.askers, 1);
        assert_eq!(known.waiting.len(), 1);
        assert_eq!(known.asking.get(&device.id), Some(&true));
    }
    let_go(&[&tv]);
    learning.until(|known| known.askers == 0);
    assert!(learning.learned(&device.id));
    let asked = tv.state().received("GetProtocolInfo").len();
    assert_eq!(asked, 2, "the first, then once for all found since");
    let known = learning.known.lock();
    assert_eq!(known.counted.get(), 1, "the second answer alone");
    assert!(known.waiting.is_empty() && known.asking.is_empty());
}

#[test]
fn a_renderer_gone_before_its_asked_isnt() {
    let speakers: Vec<FakeRenderer> = (0..MAX_ASKING)
        .map(|_| FakeRenderer::start(Renderer::Speaker))
        .collect();
    let tv = FakeRenderer::start(Renderer::Tv);
    let devices: Vec<_> = speakers.iter().map(FakeRenderer::device).collect();
    let gone = tv.device();
    let held: Vec<&FakeRenderer> = speakers.iter().collect();
    holding(&held);
    let mut learning = Learning::new();
    for device in &devices {
        learning.find(Found::Added(device.clone()));
    }
    for speaker in &speakers {
        asked_and_held(speaker);
    }
    // Waiting for those being asked.
    learning.find(Found::Added(gone.clone()));
    learning.find(Found::Removed(gone.clone()));
    let_go(&held);
    learning.until(|known| known.askers == 0);
    for device in &devices {
        assert!(learning.learned(&device.id), "{}", device.id);
    }
    assert!(!learning.learned(&gone.id));
    assert!(tv.state().received("GetProtocolInfo").is_empty());
}

#[test]
fn renderers_are_asked_a_few_at_a_time() {
    let speakers: Vec<FakeRenderer> = (0..MAX_ASKING + 2)
        .map(|_| FakeRenderer::start(Renderer::Speaker))
        .collect();
    let devices: Vec<_> = speakers.iter().map(FakeRenderer::device).collect();
    let held: Vec<&FakeRenderer> = speakers.iter().collect();
    holding(&held);
    let mut learning = Learning::new();
    for device in &devices {
        learning.find(Found::Added(device.clone()));
    }
    let asked = || {
        speakers
            .iter()
            .filter(|speaker| !speaker.state().received("GetProtocolInfo").is_empty())
            .count()
    };
    // The first found first, each by a thread of its own.
    for speaker in &speakers[..MAX_ASKING] {
        asked_and_held(speaker);
    }
    assert_eq!(asked(), MAX_ASKING, "the rest as those answer");
    assert_eq!(learning.known.lock().askers, MAX_ASKING);
    let_go(&held);
    // Each thread gone once there are none to ask.
    learning.until(|known| known.askers == 0);
    for device in &devices {
        assert!(learning.learned(&device.id), "{}", device.id);
    }
    assert_eq!(asked(), devices.len());
}

fn listed(name: &str) -> Option<Vec<Capability>> {
    let list = match name {
        "samsung" => include_str!("../../../crates/dlna/fixtures/samsung-protocol-info.txt"),
        "lg" => include_str!("../../../crates/dlna/fixtures/lg-protocol-info.txt"),
        "sonos" => include_str!("../../../crates/dlna/fixtures/sonos-protocol-info.txt"),
        "devialet" => include_str!("../../../crates/dlna/fixtures/devialet-protocol-info.txt"),
        "visionmaster" => {
            include_str!("../../../crates/dlna/fixtures/visionmaster-protocol-info.txt")
        }
        _ => unreachable!(),
    };
    Some(Capability::parse_list(list))
}

#[test]
fn a_tv_shows_video_and_a_speaker_sound() {
    assert_eq!(shows(listed("samsung").as_deref()), Some(Shows::Video));
    assert_eq!(shows(listed("lg").as_deref()), Some(Shows::Video));
    assert_eq!(shows(listed("sonos").as_deref()), Some(Shows::Sound));
    assert_eq!(shows(listed("devialet").as_deref()), Some(Shows::Sound));
    assert_eq!(shows(None), Some(Shows::Video), "one that doesn't say");
    let frame = Capability::parse_list("http-get:*:image/jpeg:*,http-get:*:image/png:*");
    assert_eq!(shows(Some(&frame)), None, "a picture frame");
    let elsewhere = Capability::parse_list("rtsp-rtp-udp:*:video/H264:*");
    assert_eq!(shows(Some(&elsewhere)), None, "nothing over HTTP");
}

#[test]
fn a_tv_gets_the_files_it_lists_and_else_a_stream() {
    let samsung = profile(listed("samsung").as_deref(), None);
    assert_eq!(
        samsung.files,
        [
            Container::Mp4,
            Container::MpegTs,
            Container::Matroska,
            Container::Avi,
            Container::Mp3,
            Container::Flac,
        ]
    );
    assert!(samsung.stream);
    assert!(
        samsung.sound_stream.is_empty(),
        "a TV gets the MPEG-TS stream"
    );
    assert_eq!(samsung.hls, None, "MPEG-TS rather than HLS");
    assert!(!samsung.fetches_urls);
    assert_eq!(samsung.video, [VideoCodec::H264, VideoCodec::Mpeg2]);
    assert_eq!(
        samsung.audio,
        [
            AudioCodec::Aac,
            AudioCodec::Mp3,
            AudioCodec::Flac,
            AudioCodec::Pcm
        ]
    );
    assert_eq!(samsung.max_channels, 6, "AAC_MULT5");
    assert_eq!(samsung.max_size, Some((1920, 1080)));

    let lg = profile(listed("lg").as_deref(), None);
    assert_eq!(
        lg.files,
        [
            Container::Mp4,
            Container::MpegTs,
            Container::Matroska,
            Container::WebM,
            Container::Mp3,
            Container::Aac,
            Container::Flac,
        ]
    );
    assert_eq!(
        lg.video,
        [
            VideoCodec::H264,
            VideoCodec::Mpeg2,
            VideoCodec::Vp9,
            VideoCodec::Vp8
        ]
    );
    assert_eq!(
        lg.audio,
        [
            AudioCodec::Aac,
            AudioCodec::Mp3,
            AudioCodec::Ac3,
            AudioCodec::Flac,
            AudioCodec::Vorbis,
            AudioCodec::Opus
        ]
    );
    assert_eq!(lg.max_channels, 6, "AC3");
}

#[test]
fn a_speaker_gets_files_and_a_stream_of_its_sound() {
    let sonos = profile(listed("sonos").as_deref(), None);
    assert_eq!(
        sonos.files,
        [
            Container::Mp4,
            Container::Mp3,
            Container::Flac,
            Container::Wav
        ]
    );
    assert!(!sonos.stream, "no stream of MPEG-TS for a speaker");
    assert_eq!(sonos.sound_stream, [Container::Flac], "it lists no AAC");
    assert_eq!(sonos.hls, None);
    assert_eq!(
        sonos.audio,
        [
            AudioCodec::Aac,
            AudioCodec::Mp3,
            AudioCodec::Flac,
            AudioCodec::Pcm
        ]
    );

    let devialet = profile(listed("devialet").as_deref(), None);
    assert!(!devialet.stream);
    assert_eq!(devialet.sound_stream, [Container::Aac, Container::Flac]);
    assert_eq!(
        devialet.files,
        [
            Container::Mp4,
            Container::Mp3,
            Container::Aac,
            Container::Flac,
            Container::Ogg,
            Container::Wav,
        ]
    );
    assert!(devialet.audio.contains(&AudioCodec::Opus));
    assert!(devialet.audio.contains(&AudioCodec::Ac3), "audio/x-ac3");
}

#[test]
fn one_that_doesnt_say_gets_h264_and_aac_in_mpeg_ts() {
    let anything = Capability::parse_list("http-get:*:*:*");
    for profile in [profile(None, None), profile(Some(&anything), None)] {
        assert_eq!(profile.files, [Container::MpegTs]);
        assert!(profile.stream);
        assert_eq!(profile.hls, None);
        assert_eq!(profile.video, [VideoCodec::H264]);
        assert_eq!(profile.audio, [AudioCodec::Aac]);
        assert_eq!(profile.max_size, Some((1920, 1080)));
    }
}

/// Few show the SRT they're given, so text subtitles are drawn in.
#[test]
fn no_tv_is_taken_to_show_the_subtitles_its_given() {
    let anything = Capability::parse_list("http-get:*:*:*");
    for list in [listed("samsung"), listed("lg"), None, Some(anything)] {
        assert!(!profile(list.as_deref(), None).text_subtitles, "{list:?}");
    }
}

#[test]
fn a_4k_tv_gets_4k() {
    let tv = Capability::parse_list(
        "http-get:*:video/mp4:DLNA.ORG_PN=AVC_MP4_HP_HD_AAC,\
             http-get:*:video/mp4:DLNA.ORG_PN=HEVC_MP4_MP_UHD_AAC",
    );
    let profile = profile(Some(&tv), None);
    assert_eq!(profile.max_size, Some((3840, 2160)));
    assert_eq!(profile.video, [VideoCodec::H264, VideoCodec::Hevc]);
}

/// What a Google TV projector's screen shows, as AirPlay there says: 4K at
/// most, every HDR, and Dolby Vision's profiles 4, 5, 8 and 9.
fn projector_screen() -> Screen {
    Screen {
        max_size: Some((3840, 2160)),
        hdr: vec![
            ::airplay::Hdr::Hdr10,
            ::airplay::Hdr::DolbyVision,
            ::airplay::Hdr::Hlg,
        ],
        dolby_vision: vec![4, 5, 8, 9],
    }
}

#[test]
fn a_tv_naming_no_codecs_gets_hevc_and_the_hdr_its_screen_shows() {
    let projector = listed("visionmaster");
    let projector = projector.as_deref();
    assert!(names_no_codecs(projector));
    let screen = projector_screen();
    let hdr = profile(projector, Some(&screen));
    assert_eq!(
        hdr.video,
        [
            VideoCodec::H264,
            VideoCodec::Hevc,
            VideoCodec::Vp9,
            VideoCodec::Vp8
        ]
    );
    assert_eq!(hdr.max_bit_depth, 10);
    assert_eq!(hdr.hdr, [Hdr::Hdr10, Hdr::DolbyVision, Hdr::Hlg]);
    assert_eq!(hdr.dolby_vision, Some(vec![4, 5, 8, 9]));
    assert_eq!(hdr.max_size, Some((3840, 2160)));
    assert_eq!(
        hdr.files,
        [
            Container::Mp4,
            Container::MpegTs,
            Container::Matroska,
            Container::WebM,
            Container::Avi,
            Container::Mp3,
            Container::Aac,
            Container::Flac,
            Container::Ogg,
            Container::Wav,
        ]
    );
    assert!(hdr.stream);
    let without_size = Screen {
        max_size: None,
        ..screen.clone()
    };
    let without_size = profile(projector, Some(&without_size));
    assert_eq!(without_size.max_size, Some((1920, 1080)));
    assert_eq!(without_size.hdr, [Hdr::Hdr10, Hdr::DolbyVision, Hdr::Hlg]);
    // Listing no profiles it decodes, Dolby Vision goes as the HDR10 under
    // it, or reshaped into HDR10.
    let no_profiles = Screen {
        dolby_vision: Vec::new(),
        ..screen.clone()
    };
    let no_profiles = profile(projector, Some(&no_profiles));
    assert_eq!(no_profiles.hdr, [Hdr::Hdr10, Hdr::Hlg]);
    assert_eq!(no_profiles.dolby_vision, Some(Vec::new()));
    let hevc = Capability::parse_list("http-get:*:video/mp4:*,http-get:*:video/hevc:*");
    assert_eq!(
        profile(Some(&hevc), Some(&screen)).video,
        [VideoCodec::H264, VideoCodec::Hevc],
        "HEVC once"
    );

    // Without a screen that says, or one showing no HDR it's sent: fitted
    // to SDR.
    let showing = |hdr: Vec<::airplay::Hdr>, dolby_vision: Vec<u8>| Screen {
        hdr,
        dolby_vision,
        ..screen.clone()
    };
    for plain in [
        profile(projector, None),
        profile(projector, Some(&showing(Vec::new(), vec![5]))),
        profile(
            projector,
            Some(&showing(vec![::airplay::Hdr::DolbyVision], Vec::new())),
        ),
    ] {
        assert_eq!(
            plain.video,
            [VideoCodec::H264, VideoCodec::Vp9, VideoCodec::Vp8]
        );
        assert_eq!(plain.max_bit_depth, 8);
        assert!(plain.hdr.is_empty());
        assert_eq!(plain.dolby_vision, None);
        assert_eq!(plain.max_size, Some((1920, 1080)));
    }
    let dolby_vision_alone = profile(
        projector,
        Some(&showing(vec![::airplay::Hdr::DolbyVision], vec![5])),
    );
    assert_eq!(dolby_vision_alone.hdr, [Hdr::DolbyVision]);
}

#[test]
fn a_tv_naming_codecs_or_none_gets_no_hdr_whatever_its_screen_shows() {
    let screen = projector_screen();
    let anything = Capability::parse_list("http-get:*:*:*");
    let hevc = Capability::parse_list(
        "http-get:*:video/mp4:*,http-get:*:video/mp4:DLNA.ORG_PN=HEVC_MP4_MP_UHD_AAC",
    );
    let speaker = Capability::parse_list("http-get:*:audio/mpeg:*,http-get:*:audio/flac:*");
    let lists = [
        listed("samsung"),
        listed("lg"),
        listed("sonos"),
        None,
        Some(anything),
        Some(hevc),
        Some(speaker),
    ];
    for list in &lists {
        assert!(!names_no_codecs(list.as_deref()), "{list:?}");
        assert_eq!(
            profile(list.as_deref(), Some(&screen)),
            profile(list.as_deref(), None),
            "{list:?}"
        );
    }
}

/// What AirPlay on a Google TV projector answers `GET /info` with.
fn projector_info() -> plist::Dictionary {
    use plist::{Dictionary, Value};
    let mode = |name: &str| {
        let mut mode = Dictionary::new();
        mode.insert("HDRMode".into(), name.into());
        mode
    };
    let mut dolby_vision = mode("DoVi");
    let codecs = ["dvhe.05.09", "hev1.08.09"].map(Value::from);
    dolby_vision.insert("codecStrings".into(), Value::Array(codecs.to_vec()));
    let mut display = Dictionary::new();
    display.insert("widthPixelsMax".into(), Value::Integer(3840.into()));
    display.insert("heightPixelsMax".into(), Value::Integer(2160.into()));
    display.insert(
        "HDRSupportedModes".into(),
        Value::Array(
            [mode("SDR"), mode("HDR10"), dolby_vision, mode("HLG")]
                .map(Value::Dictionary)
                .to_vec(),
        ),
    );
    let mut info = Dictionary::new();
    info.insert(
        "displays".into(),
        Value::Array(vec![Value::Dictionary(display)]),
    );
    info
}

#[test]
fn a_tv_naming_no_codecs_is_asked_by_airplay_what_its_screen_shows() {
    use ::airplay::fake::{FakeReceiver, Kind as Receiver};
    use dlna::fake::{FakeRenderer, Kind as Renderer};

    let airplay = FakeReceiver::start(Receiver::Tv { pin: "1234" });
    airplay.state().info = Some(projector_info());
    let asked = || airplay.state().requests("GET", "/info").len();
    let cast_to = |renderer: &FakeRenderer| {
        let mut target = DlnaTarget::start_at(renderer.search_at());
        target.screens_on = Some(airplay.device().addresses[0].port());
        let mut session = target.connect(&found(&target)).expect("a session");
        let profile = session.profile();
        session.stop().unwrap();
        profile
    };

    let projector = FakeRenderer::start(Renderer::Tv);
    projector.state().sink =
        include_str!("../../../crates/dlna/fixtures/visionmaster-protocol-info.txt").into();
    let served = cast_to(&projector);
    assert_eq!(asked(), 1);
    assert_eq!(served.hdr, [Hdr::Hdr10, Hdr::DolbyVision, Hdr::Hlg]);
    assert_eq!(served.dolby_vision, Some(vec![5, 8]));
    assert_eq!(served.max_size, Some((3840, 2160)));
    assert!(served.video.contains(&VideoCodec::Hevc));

    let samsung = FakeRenderer::start(Renderer::Tv);
    let served = cast_to(&samsung);
    assert_eq!(asked(), 1, "one naming codecs isn't asked");
    assert!(served.hdr.is_empty());

    // Nor is anything where tests run, whose AirPlay may answer.
    let target = DlnaTarget::start_at(projector.search_at());
    assert_eq!(target.screens_on, None);
}

#[test]
fn a_mime_goes_by_the_name_the_renderer_lists() {
    let samsung = listed("samsung");
    let lg = listed("lg");
    let sonos = listed("sonos");
    let devialet = listed("devialet");
    assert_eq!(named_as("video/mp2t", samsung.as_deref()), "video/mpeg");
    assert_eq!(named_as("video/mp2t", lg.as_deref()), "video/mpeg");
    assert_eq!(named_as("video/mp4", samsung.as_deref()), "video/mp4");
    assert_eq!(named_as("audio/flac", samsung.as_deref()), "audio/x-flac");
    assert_eq!(named_as("audio/mpeg", sonos.as_deref()), "audio/mpeg");
    assert_eq!(named_as("audio/mp4", devialet.as_deref()), "audio/mp4");
    assert_eq!(named_as("audio/aac", lg.as_deref()), "audio/vnd.dlna.adts");
    assert_eq!(
        named_as("video/webm", samsung.as_deref()),
        "video/webm",
        "as it is, where it lists no other name"
    );
    assert_eq!(named_as("video/mp2t", None), "video/mp2t");
}

/// A muted block mutes the TV as it's cast there; turned on its remote, the
/// TV's volume is what the block's scales from then on.
#[test]
fn the_blocks_volume_scales_the_tvs_as_its_turned() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    let muted = Load {
        muted: true,
        ..clip(0.0, true)
    };
    session.load(&muted).unwrap();
    assert_eq!(tv.state().received("SetMute").len(), 1);
    session.set_volume(1.0, true).unwrap();
    assert_eq!(tv.state().received("SetMute").len(), 1, "it is already");
    session.set_volume(0.5, false).unwrap();
    assert_eq!(tv.state().received("SetMute").len(), 2);
    assert_eq!(tv.state().volume, 10, "half of its 20");

    tv.turn_volume(30);
    // It says one thing at a time, so once it was heard to say that it's
    // paused, its volume was taken in.
    tv.state().transport = "PAUSED_PLAYBACK".into();
    tv.turn_volume(30);
    session.set_volume(0.25, false).unwrap();
    assert_eq!(tv.state().volume, 15, "half of that");
}

/// The first device `target` finds, once it's learned what it plays.
fn found(target: &DlnaTarget) -> Device {
    let mut found = None;
    testing::until(|| {
        found = target.devices().into_iter().next();
        found.is_some()
    });
    found.expect("found")
}

/// A session with `renderer`, as casting to it starts one.
fn session_with(renderer: &dlna::fake::FakeRenderer) -> Box<dyn Session> {
    let target = DlnaTarget::start_at(renderer.search_at());
    target.connect(&found(&target)).expect("a session")
}

#[test]
fn a_renderer_over_ipv6_is_where_it_was_found() {
    let at = (std::net::Ipv6Addr::LOCALHOST, 0).into();
    let renderer = dlna::fake::FakeRenderer::start_at(dlna::fake::Kind::Tv, at);
    let target = DlnaTarget::start_at(renderer.search_at());
    let device = found(&target);
    assert!(
        renderer
            .location()
            .starts_with(&format!("http://{}/", device.address)),
        "{} at {}",
        renderer.location(),
        device.address
    );
}

/// A clip to play from `start`.
fn clip(start: f64, autoplay: bool) -> Load {
    Load {
        certificate: None,
        url: "http://192.0.2.1:8080/cast/clip.mp4".into(),
        mime: "video/mp4".into(),
        protocol_info: "http-get:*:video/mp4:*".into(),
        tags: Tags::titled("Clip"),
        cover: None,
        sound: false,
        duration: Some(60.0),
        live: false,
        segments: None,
        file: true,
        start,
        autoplay,
        volume: 1.0,
        muted: false,
        subtitles: None,
        picture_here: false,
        starts_at_url: false,
        played: None,
        cast_id: String::new(),
    }
}

/// The cover goes along where there is one, a video's as a song's.
#[test]
fn a_cover_is_loaded_with_what_it_is_the_cover_of() {
    let renderer = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&renderer);
    assert!(session.shows_cover());
    for (sound, mime) in [(true, "audio/flac"), (false, "video/mp4")] {
        let mut load = Load {
            mime: mime.into(),
            sound,
            ..clip(0.0, false)
        };
        session.load(&load).unwrap();
        assert!(!renderer.state().metadata.contains("albumArtURI"));
        load.cover = Some(Cover {
            certificate: None,
            url: "http://192.0.2.1:1/t/beside1.png".into(),
            png: true,
            size: Some((600, 600)),
        });
        session.load(&load).unwrap();
        let metadata = renderer.state().metadata.clone();
        let said = "<upnp:albumArtURI dlna:profileID=\"PNG_LRG\">\
                    http://192.0.2.1:1/t/beside1.png</upnp:albumArtURI>";
        assert!(metadata.contains(said), "{metadata}");
    }
}

/// A song is shown with whose it is and its album, by the album's artist
/// where it has none of its own; a video by its title alone.
#[test]
fn a_song_is_loaded_with_whose_it_is_and_a_video_by_its_title() {
    let renderer = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&renderer);
    let mut shown = |sound: bool, artist: Option<&str>| {
        let load = Load {
            mime: if sound { "audio/flac" } else { "video/mp4" }.into(),
            tags: Tags {
                title: Some("America".into()),
                artist: artist.map(str::to_owned),
                album: Some("Bookends".into()),
                album_artist: Some("Various Artists".into()),
                ..Tags::default()
            },
            sound,
            ..clip(0.0, false)
        };
        session.load(&load).unwrap();
        renderer.state().metadata.clone()
    };
    let song = shown(true, Some("Simon & Garfunkel"));
    for said in [
        "<dc:title>America</dc:title>",
        "<upnp:class>object.item.audioItem.musicTrack</upnp:class>",
        "<upnp:artist>Simon &amp; Garfunkel</upnp:artist>",
        "<upnp:album>Bookends</upnp:album>",
        "<upnp:albumArtist>Various Artists</upnp:albumArtist>",
    ] {
        assert!(song.contains(said), "{said} in {song}");
    }
    let by_many = shown(true, None);
    assert!(by_many.contains("<upnp:artist>Various Artists</upnp:artist>"));
    let video = shown(false, Some("Simon & Garfunkel"));
    assert!(video.contains("<dc:title>America</dc:title>"));
    for unsaid in ["upnp:artist", "upnp:album", "upnp:albumArtist"] {
        assert!(!video.contains(&format!("<{unsaid}>")), "{video}");
    }
}

/// The first status `wanted` picks. The renderer is asked each time: again
/// while it says more, and then once an event of its comes.
fn status_until(session: &mut dyn Session, wanted: impl Fn(&Status) -> bool) -> Status {
    let mut before = None;
    loop {
        let seen = testing::changes();
        let status = session.status().expect("a status");
        if wanted(&status) {
            return status;
        }
        let said = (
            status.state,
            status.position,
            status.duration,
            status.at.is_some(),
        );
        if before == Some(said) {
            testing::wait_for_change(seen);
        }
        before = Some(said);
    }
}

/// Whether `status` was heard where it says, no sooner than `sent`.
fn heard_since(status: &Status, sent: Instant) -> bool {
    status
        .at
        .inspect(|&at| {
            assert!(at >= sent, "heard there before it was sent: {status:?}");
        })
        .is_some()
}

/// A TV that starts playing somewhere new, saying so by event, isn't heard
/// playing where it was before.
#[test]
fn a_tv_that_plays_from_elsewhere_is_heard_playing_only_there() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    session.load(&clip(0.0, false)).unwrap();
    session.status().unwrap();
    tv.state().plays_after = Some(("Play".into(), 30.0));
    session.play().unwrap();
    let playing = status_until(&mut *session, |status| status.state == State::Playing);
    assert_eq!(playing.position, Seconds(30.0));
}

/// A TV that plays again once it came to the end, as from its remote,
/// plays: it isn't left at the end.
#[test]
fn a_tv_that_plays_again_after_the_end_plays() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    status_until(&mut *session, |status| status.state == State::Playing);
    tv.finish();
    status_until(&mut *session, |status| status.state == State::Ended);
    tv.play_again();
    let playing = status_until(&mut *session, |status| status.state == State::Playing);
    assert_eq!(playing.position, Seconds(0.0));
}

/// A TV that took that it's to pause, or to play on, isn't said to do what
/// it did before, however late its event comes.
#[test]
fn a_tv_told_to_pause_or_play_on_is_never_heard_doing_what_it_did() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    status_until(&mut *session, |status| status.state == State::Playing);
    tv.state().silent = true;
    for _ in 0..2 {
        session.pause().unwrap();
        assert_eq!(session.status().expect("a status").state, State::Paused);
        session.play().unwrap();
        status_until(&mut *session, |status| {
            assert_ne!(status.state, State::Paused, "{status:?}");
            status.state == State::Playing
        });
    }
}

/// A TV that stops as its status is read is heard to be at its end along
/// with that: it's never said to be paused there.
#[test]
fn a_tv_is_heard_at_its_end_along_with_that_it_stopped() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let target = DlnaTarget::start_at(tv.search_at());
    let mut session = target.session_with(&found(&target)).expect("a session");
    session.load(&clip(0.0, true)).unwrap();
    status_until(&mut session, |status| status.state == State::Playing);
    tv.finish();
    testing::until(|| {
        let does = session.does().expect("still there");
        let has_stopped = does.state == TransportState::Stopped;
        assert_eq!(session.finished, has_stopped, "heard with it");
        has_stopped
    });
    let status = session.status().expect("a status");
    assert_eq!(status.state, State::Ended);
    assert_eq!(status.position, Seconds(60.0));
}

/// One that said it's stopped before it played, and is paused before that's
/// heard, is paused: it isn't at its end.
#[test]
fn a_tv_stopped_till_it_played_is_not_at_its_end_once_paused() {
    let tv = FakeRenderer::start(Renderer::Tv);
    tv.state().silent = true;
    let target = DlnaTarget::start_at(tv.search_at());
    let mut session = target.session_with(&found(&target)).expect("a session");
    session.load(&clip(0.0, false)).unwrap();
    tv.state().silent = false;
    tv.finish();
    tv.state().silent = true;
    session.play().unwrap();
    session.pause().unwrap();
    assert_eq!(session.status().expect("a status").state, State::Paused);
}

/// One that takes a pause though it was never told to play, as some do
/// while stopped, isn't at its end as it says it's stopped.
#[test]
fn a_tv_paused_though_never_told_to_play_is_not_at_its_end() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let target = DlnaTarget::start_at(tv.search_at());
    let mut session = target.session_with(&found(&target)).expect("a session");
    let stopped = |session: &mut DlnaSession| {
        testing::until(|| session.does().expect("still there").state == TransportState::Stopped);
    };
    session.load(&clip(0.0, false)).unwrap();
    stopped(&mut session);
    // As the fake takes a pause: it says nothing of this.
    tv.state().transport = "PLAYING".into();
    session.pause().unwrap();
    tv.finish();
    stopped(&mut session);
    assert_eq!(session.status().expect("a status").state, State::Paused);
}

/// One paused before it was heard to play did play: once it stops, it's at
/// the end.
#[test]
fn a_tv_paused_before_it_is_heard_to_play_ends_as_it_stops() {
    let tv = FakeRenderer::start(Renderer::Tv);
    tv.state().silent = true;
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    session.pause().unwrap();
    assert_eq!(session.status().expect("a status").state, State::Paused);
    tv.state().silent = false;
    tv.finish();
    status_until(&mut *session, |status| status.state == State::Ended);
}

/// Have `tv` say again what it does, though it does what it did, and wait
/// till that's taken in: its events are one at a time, its volume's last.
fn say_again(tv: &FakeRenderer) {
    let volume = {
        let mut state = tv.state();
        state.silent = false;
        state.duration += 1.0;
        state.volume + 1
    };
    tv.turn_volume(volume);
}

/// A TV that's given its film again as it plays, and says late that it
/// stopped for that, isn't at its end: what it was heard playing till then
/// was what it had before. Once it played and stops, it is.
#[test]
fn a_tv_given_its_film_again_that_says_late_that_it_stopped_is_not_at_its_end() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    tv.state().plays_after = Some(("Play".into(), 5.0));
    session.load(&clip(0.0, true)).unwrap();
    playing(&mut *session);
    tv.state().silent = true;
    let sent = Instant::now();
    session.load(&clip(0.0, false)).unwrap();
    let not_ended = |status: &Status| assert_ne!(status.state, State::Ended, "{status:?}");
    // Asked where it is, with none of its events come yet.
    status_until(&mut *session, |status| {
        not_ended(status);
        heard_since(status, sent)
    });
    say_again(&tv);
    status_until(&mut *session, |status| {
        not_ended(status);
        status.state == State::Paused
    });
    session.play().unwrap();
    playing(&mut *session);
    tv.finish();
    status_until(&mut *session, |status| status.state == State::Ended);
}

/// One that's given its film again and is through with it at once, as near
/// its end, is at its end, whenever it says so.
#[test]
fn a_tv_given_its_film_again_that_ends_at_once_is_at_its_end() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    playing(&mut *session);
    // Said by event too, which its volume's comes after.
    say_again(&tv);
    session.load(&clip(0.0, true)).unwrap();
    tv.finish();
    status_until(&mut *session, |status| status.state == State::Ended);
}

/// One that says it plays as it's being given its film again says that of
/// what it had: stopped by that, it isn't at its end.
#[test]
fn a_tv_that_says_it_plays_as_its_given_its_film_again_is_not_at_its_end() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    playing(&mut *session);
    tv.state().held_from = Some("SetAVTransportURI".into());
    thread::scope(|scope| {
        let sending = scope.spawn(|| session.load(&clip(0.0, false)));
        assert!(tv.wait_for(|state| state.held_from.is_none()));
        tv.state().transport = "PLAYING".into();
        say_again(&tv);
        tv.state().transport = "STOPPED".into();
        tv.state().answers_held = false;
        sending.join().unwrap().unwrap();
    });
    status_until(&mut *session, |status| {
        assert_ne!(status.state, State::Ended, "{status:?}");
        status.state == State::Paused
    });
}

/// A TV that won't seek till it plays is sent there once it does: till
/// it's heard since, it's where it was sent, not where it was. Sent
/// between seconds, it's at the whole second its seek goes to, as it's
/// heard after.
#[test]
fn a_tv_sent_somewhere_once_it_plays_is_there_till_heard_since() {
    let tv = FakeRenderer::start(Renderer::Tv);
    tv.state().refuse.push(("Seek".into(), 711));
    let mut session = session_with(&tv);
    session.load(&clip(1.4, true)).unwrap();
    assert!(tv.wait_for(|state| state.transport == "PLAYING"));
    let cleared = Instant::now();
    tv.state().refuse.clear();
    let heard = status_until(&mut *session, |status| {
        assert_eq!(
            status.position,
            Seconds(1.0),
            "where it was sent: {status:?}"
        );
        heard_since(status, cleared)
    });
    assert_eq!(heard.state, State::Playing);
    assert_eq!(tv.state().position, 1.0, "it went");
}

/// A TV is asked where it is about once a second, however often it's asked
/// for its status, and at once as it's given something; each time while a
/// picture here follows it.
#[test]
fn a_tv_is_asked_where_it_is_each_second_or_as_often_as_a_picture_follows_it() {
    let tv = FakeRenderer::start(Renderer::Tv);
    tv.state().silent = true;
    let target = DlnaTarget::start_at(tv.search_at());
    let mut session = target.session_with(&found(&target)).expect("a session");
    session.hooks.passes = Duration::from_millis(500);
    let mut asked = |picture_here: bool| -> Vec<usize> {
        let load = Load {
            picture_here,
            ..clip(0.0, false)
        };
        session.load(&load).unwrap();
        let before = tv.state().received("GetPositionInfo").len();
        let each = (0..5).map(|_| {
            session.status().expect("a status");
            tv.state().received("GetPositionInfo").len() - before
        });
        each.collect()
    };
    assert_eq!(asked(false), [1, 1, 2, 2, 3]);
    assert_eq!(asked(true), [1, 2, 3, 4, 5]);
    assert_eq!(asked(false), [1, 1, 2, 2, 3]);
}

/// Sent somewhere, sought or given media, it's there at once, till it's
/// heard since: never where it was heard before that.
#[test]
fn a_tv_sent_somewhere_is_never_where_it_was() {
    for sought in [true, false] {
        let tv = FakeRenderer::start(Renderer::Tv);
        let mut session = session_with(&tv);
        session.load(&clip(0.0, true)).unwrap();
        tv.state().position = 5.0;
        status_until(&mut *session, |status| {
            status.state == State::Playing && status.position == Seconds(5.0)
        });
        let sent = Instant::now();
        // Between seconds: where its seek goes.
        let there = if sought {
            session.seek(Seconds(20.6)).unwrap();
            20.0
        } else {
            session.load(&clip(0.0, true)).unwrap();
            0.0
        };
        status_until(&mut *session, |status| {
            assert_eq!(status.position, Seconds(there), "{status:?}");
            heard_since(status, sent) && status.state == State::Playing
        });
    }
}

/// How a cast came to its end is said by the status that finds it out.
#[test]
fn a_tv_that_plays_something_else_is_over_as_it_is_asked() {
    let tv = FakeRenderer::start(Renderer::Tv);
    tv.state().silent = true;
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    session.status().unwrap();
    tv.play_something_else();
    for _ in 0..2 {
        assert!(matches!(session.status(), Err(Error::Replaced)));
    }
}

/// Subtitles changed once it's sought give it the media again from where
/// it was sought, before it's heard there.
#[test]
fn subtitles_changed_once_sought_go_from_there() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    status_until(&mut *session, |status| status.state == State::Playing);
    session.seek(Seconds(20.0)).unwrap();
    let subtitles = Subtitles {
        source: stream_server::SubtitleSource::Track(0),
        webvtt_url: "http://192.0.2.1:8080/cast/subs.vtt".into(),
        srt_url: "http://192.0.2.1:8080/cast/subs.srt".into(),
        language: None,
        name: "English".into(),
        style: crate::settings::SubtitleStyle::default(),
    };
    session.set_subtitles(Some(&subtitles)).unwrap();
    let state = tv.state();
    let given = state
        .calls
        .iter()
        .rposition(|call| call.action == "SetAVTransportURI")
        .unwrap();
    let seek = state.calls[given..]
        .iter()
        .find(|call| call.action == "Seek");
    assert_eq!(seek.and_then(|seek| seek.arg("Target")), Some("0:00:20"));
}

/// The clip that plays after `clip`.
fn after() -> Load {
    Load {
        certificate: None,
        url: "http://192.0.2.1:8080/cast/after.mp4".into(),
        tags: Tags::titled("After"),
        duration: Some(30.0),
        ..clip(0.0, true)
    }
}

/// The URLs `renderer` was given to play next, in turn: empty for nothing.
fn given_next(renderer: &FakeRenderer) -> Vec<String> {
    (renderer.state().received("SetNextAVTransportURI"))
        .iter()
        .map(|call| call.arg("NextURI").unwrap_or_default().to_owned())
        .collect()
}

/// The status once it plays and was heard where: till then, that it plays is
/// only what an event said, and it may be said to get going yet.
fn playing(session: &mut dyn Session) -> Status {
    status_until(session, |status| {
        status.state == State::Playing && status.at.is_some()
    })
}

/// What `session` says once it heard that the TV went on to what's next,
/// playing all along: the TV's event is taken in after it's answered.
fn goes_on(session: &mut dyn Session) -> Status {
    loop {
        let seen = testing::changes();
        let status = session.status().expect("a status");
        assert_eq!(status.state, State::Playing);
        if session.take_went_on() {
            return status;
        }
        testing::wait_for_change(seen);
    }
}

/// A TV is given what's next once it plays, once, and goes on to it by
/// itself, which the session says once: that plays from its start, as long
/// as it is, and is what other subtitles are for.
#[test]
fn a_tv_goes_on_to_what_its_given_next() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    playing(&mut *session);
    session.pause().unwrap();
    status_until(&mut *session, |status| status.state == State::Paused);
    session.set_next(Some(&after())).unwrap();
    session.status().unwrap();
    assert!(given_next(&tv).is_empty(), "not till it plays");
    session.play().unwrap();
    playing(&mut *session);
    playing(&mut *session);
    assert_eq!(given_next(&tv), [after().url], "once");
    assert!(session.takes_next() && !session.take_went_on());

    tv.state().position = 59.0;
    status_until(&mut *session, |status| status.position == Seconds(59.0));
    tv.go_on();
    let there = goes_on(&mut *session);
    assert_eq!(there.position, Seconds(0.0), "{there:?}");
    assert!(!session.take_went_on(), "once");
    let subtitles = Subtitles {
        source: stream_server::SubtitleSource::Track(0),
        webvtt_url: "http://192.0.2.1:8080/cast/subs.vtt".into(),
        srt_url: "http://192.0.2.1:8080/cast/subs.srt".into(),
        language: None,
        name: "English".into(),
        style: crate::settings::SubtitleStyle::default(),
    };
    session.set_subtitles(Some(&subtitles)).unwrap();
    assert_eq!(tv.state().uri, after().url);
    tv.finish();
    status_until(&mut *session, |status| status.state == State::Ended);
}

/// Given what it plays again, as with other subtitles, a TV is given what's
/// next again too, once it plays.
#[test]
fn a_tv_given_the_media_again_is_given_whats_next_again() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    session.set_next(Some(&after())).unwrap();
    playing(&mut *session);
    session.load(&clip(0.0, true)).unwrap();
    // Its events are taken in one at a time: once that of its volume is, so
    // are those of what it did till now, as it was given it again.
    tv.turn_volume(30);
    playing(&mut *session);
    assert_eq!(given_next(&tv), [after().url, after().url]);
    tv.go_on();
    goes_on(&mut *session);
}

/// A TV that can't go on by itself isn't given anything more to play next;
/// one that won't go on to this file may to another. Both play on.
#[test]
fn a_tv_that_refuses_whats_next_plays_on() {
    for (fault, takes) in [(401, false), (602, false), (716, true), (701, true)] {
        let tv = FakeRenderer::start(Renderer::Tv);
        (tv.state().refuse).push(("SetNextAVTransportURI".into(), fault));
        let mut session = session_with(&tv);
        session.load(&clip(0.0, true)).unwrap();
        assert!(session.takes_next(), "till it's seen not to");
        session.set_next(Some(&after())).unwrap();
        playing(&mut *session);
        assert_eq!(session.takes_next(), takes, "{fault}");
        playing(&mut *session);
        assert_eq!(given_next(&tv).len(), 1, "{fault}: not asked again");
        session.set_next(None).unwrap();
        assert_eq!(given_next(&tv).len(), 1, "{fault}: nothing to take back");
        tv.finish();
        status_until(&mut *session, |status| status.state == State::Ended);
        assert!(!session.take_went_on());
    }
}

/// What isn't next any more is taken back, or another is given in its
/// place, which the TV goes on to.
#[test]
fn a_tv_is_told_of_whats_next_as_it_changes() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    session.set_next(Some(&after())).unwrap();
    session.set_next(None).unwrap();
    playing(&mut *session);
    assert!(given_next(&tv).is_empty(), "it wasn't given it yet");
    session.set_next(Some(&after())).unwrap();
    playing(&mut *session);
    session.set_next(None).unwrap();
    assert_eq!(given_next(&tv), [after().url.as_str(), ""]);
    assert_eq!(tv.state().next, None);

    session.set_next(Some(&after())).unwrap();
    playing(&mut *session);
    let other = Load {
        certificate: None,
        url: "http://192.0.2.1:8080/cast/other.mp4".into(),
        ..after()
    };
    session.set_next(Some(&other)).unwrap();
    playing(&mut *session);
    assert_eq!(given_next(&tv)[2..], [after().url, other.url.clone()]);
    tv.go_on();
    goes_on(&mut *session);
    assert_eq!(tv.state().uri, other.url);
}

/// A TV that goes on to what it doesn't take back, or already had, is
/// paused there, and what it played is at its end; it plays what it's given
/// then.
#[test]
fn a_tv_that_goes_on_to_what_isnt_next_any_more_is_paused() {
    let tv = FakeRenderer::start(Renderer::Tv);
    let mut session = session_with(&tv);
    session.load(&clip(0.0, true)).unwrap();
    session.set_next(Some(&after())).unwrap();
    playing(&mut *session);
    (tv.state().refuse).push(("SetNextAVTransportURI".into(), 701));
    session.set_next(None).unwrap();
    tv.go_on();
    let ended = status_until(&mut *session, |status| status.state == State::Ended);
    assert_eq!(ended.position, ended.duration.unwrap());
    assert!(!session.take_went_on());
    assert_eq!(tv.state().transport, "PAUSED_PLAYBACK");
    let status = session.status().unwrap();
    assert_eq!(status.state, State::Ended, "still");

    session.load(&clip(0.0, true)).unwrap();
    assert_eq!(playing(&mut *session).position, Seconds(0.0));
}

/// A TV that went on by itself just before it's given another file, to what
/// was next or to what isn't any more, has that file: it isn't said to have
/// gone on, over, or told to pause.
#[test]
fn a_tv_given_a_file_once_it_went_on_has_that_file() {
    for called_off in [true, false] {
        let tv = FakeRenderer::start(Renderer::Tv);
        let mut session = session_with(&tv);
        session.load(&clip(0.0, true)).unwrap();
        session.set_next(Some(&after())).unwrap();
        playing(&mut *session);
        if called_off {
            (tv.state().refuse).push(("SetNextAVTransportURI".into(), 701));
            session.set_next(None).unwrap();
        }
        tv.go_on();
        let other = Load {
            certificate: None,
            url: "http://192.0.2.1:8080/cast/other.mp4".into(),
            ..clip(0.0, false)
        };
        session.load(&other).unwrap();
        assert!(!session.take_went_on(), "called off: {called_off}");
        let status = session.status().unwrap();
        assert_ne!(status.state, State::Ended, "called off: {called_off}");
        assert!(tv.state().received("Pause").is_empty());
        session.play().unwrap();
        playing(&mut *session);
        assert_eq!(tv.state().uri, other.url);
    }
}

/// A TV that goes on to what isn't next any more, or to what is, just as
/// it's given another file plays that file: it isn't paused, over, or said
/// to have gone on.
#[test]
fn a_tv_given_a_file_as_it_goes_on_plays_that_file() {
    for called_off in [true, false] {
        let tv = FakeRenderer::start(Renderer::Tv);
        let mut session = session_with(&tv);
        session.load(&clip(0.0, true)).unwrap();
        session.set_next(Some(&after())).unwrap();
        playing(&mut *session);
        if called_off {
            (tv.state().refuse).push(("SetNextAVTransportURI".into(), 701));
            session.set_next(None).unwrap();
        }
        let other = Load {
            certificate: None,
            url: "http://192.0.2.1:8080/cast/other.mp4".into(),
            ..clip(0.0, true)
        };
        tv.state().answers_held = true;
        thread::scope(|scope| {
            let loading = scope.spawn(|| session.load(&other));
            assert!(tv.wait_for(|state| state.uri == other.url));
            // Heard of before the answer, which is of the file given after.
            let given = {
                let mut state = tv.state();
                state.next = Some((after().url, String::new()));
                (state.uri.clone(), state.metadata.clone())
            };
            tv.go_on();
            {
                let mut state = tv.state();
                (state.uri, state.metadata) = given;
                state.answers_held = false;
            }
            loading.join().unwrap().unwrap();
        });
        assert!(!session.take_went_on(), "called off: {called_off}");
        let status = session.status().unwrap();
        assert_ne!(status.state, State::Ended, "called off: {called_off}");
        playing(&mut *session);
        assert!(tv.state().received("Pause").is_empty());
        assert_eq!(tv.state().uri, other.url);
    }
}

/// A speaker with no events that names what it plays itself wouldn't be
/// heard going on: it's given nothing next.
#[test]
fn one_that_names_what_it_plays_itself_is_given_nothing_next() {
    let speaker = FakeRenderer::start(Renderer::Speaker);
    speaker.state().track = Some("http://192.0.2.7/its-own-name.mp4".into());
    let mut session = session_with(&speaker);
    session.load(&clip(0.0, true)).unwrap();
    session.set_next(Some(&after())).unwrap();
    playing(&mut *session);
    playing(&mut *session);
    assert!(given_next(&speaker).is_empty());
}
