use super::*;
use media::Tags;

#[test]
fn a_receiver_that_turns_this_computer_away_says_what_lets_it_in() {
    let fake = ::airplay::fake::FakeReceiver::start(::airplay::fake::Kind::Speaker);
    let says = |model: &str| {
        let mut receiver = fake.device();
        receiver.model = model.into();
        match failed_at(&receiver, &::airplay::Error::Refused) {
            Error::Failed(why) => why,
            other => panic!("{other}"),
        }
    };
    for mac in [
        "Mac13,2",
        "Mac16,5",
        "MacBookPro18,3",
        "iMac21,1",
        "Macmini9,1",
    ] {
        let why = says(mac);
        assert!(why.starts_with("it lets only some devices play to it. "));
        assert!(
            why.contains("AirDrop & Handoff → Allow AirPlay for"),
            "{mac}"
        );
    }
    for home in ["AppleTV11,1", "AudioAccessory5,1"] {
        assert!(says(home).contains("Home app"), "{home}");
    }
    assert!(says("Phantom").ends_with("Its settings say which."));
    assert!(matches!(
        failed_at(&fake.device(), &::airplay::Error::NeedsPin),
        Error::Failed(why) if why.contains("PIN")
    ));
}

#[test]
fn a_tv_that_turns_this_computer_away_later_says_what_lets_it_in() {
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    let pairings = Arc::new(Pairings::load(&crate::files::Folder::app(), None));
    let target = AirPlayTarget::with(vec![tv.device()], Arc::clone(&pairings));
    let turned_away = |result: Result<(), Error>| match result {
        Err(Error::Failed(why)) => why.starts_with("it lets only some devices play to it"),
        _ => false,
    };
    // Once it has shown its PIN.
    let pairing = AirPlayPairing::start(tv.device(), Arc::clone(&pairings)).unwrap();
    tv.state().refuse_pairing = true;
    assert!(turned_away(pairing.finish("1234")));

    // Paired with before.
    tv.state().refuse_pairing = false;
    AirPlayPairing::start(tv.device(), Arc::clone(&pairings))
        .and_then(|pairing| pairing.finish("1234"))
        .unwrap();
    tv.state().refuse_pairing = true;
    let device = target.devices().remove(0);
    assert!(turned_away(target.connect(&device).map(drop)));
}

/// An Apple TV 3 open to everyone is cast to without a PIN, and the block
/// shows it playing as it plays, though it says its buffer is empty.
/// Without a test's hooks, AirPlay casting finds no receiver but those it
/// looks for, and its sessions go by the system's clock.
#[test]
fn without_a_tests_hooks_airplay_finds_no_more_and_goes_by_the_systems_clock() {
    use ::airplay::fake::{FakeReceiver, Kind};

    use crate::hooks::Unhooked;

    assert!(Unhooked.found().is_empty());
    let tv = FakeReceiver::start(Kind::OldTv);
    let sender = Pairings::load(&crate::files::Folder::app(), None).sender_or_create();
    let ahead = Instant::now() + Duration::from_secs(60 * 60);
    let stepped = Clock::stepped(ahead);
    let (session, _events) =
        VideoSession::connect_with_clock(&tv.device(), None, &sender, stepped).unwrap();
    assert_eq!(Hooked::clock_of(&session).now(), ahead);
    assert!(<Unhooked as Hooks>::clock_of(&session).now() < ahead);
    let (session, _events) = Unhooked.connect(&tv.device(), None, &sender).unwrap();
    assert!(session.clock().now() < ahead, "not the system's clock");
}

/// A test's AirPlay casting finds its fakes, and its sessions go by the
/// clock it steps.
#[test]
fn a_tests_airplay_finds_its_fakes_and_goes_by_its_clock() {
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::OldTv);
    let pairings = Arc::new(Pairings::load(&crate::files::Folder::app(), None));
    let ahead = Instant::now() + Duration::from_secs(60 * 60);
    let target = AirPlayTarget::with(vec![tv.device()], pairings).timed_by(Clock::stepped(ahead));
    let found: Vec<_> = target.found().into_iter().map(|found| found.id).collect();
    assert_eq!(found, [tv.device().id]);
    let receiver = target.receiver(&target.devices()[0]).unwrap();
    let sender = target.pairings.sender_or_create();
    let (session, _events) = target.hooks.connect(&receiver, None, &sender).unwrap();
    assert_eq!(session.clock().now(), ahead);
}

#[test]
fn an_older_apple_tv_open_to_everyone_is_cast_to_without_a_pin() {
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::OldTv);
    let pairings = Arc::new(Pairings::load(&crate::files::Folder::app(), None));
    let target = AirPlayTarget::with(vec![tv.device()], pairings);
    let device = target.devices().remove(0);
    let mut session = target.connect(&device).unwrap();
    assert_eq!(session.profile(), profile("AppleTV3,1", None, true));
    session
        .load(&Load {
            certificate: None,
            url: "http://192.0.2.1:8080/stream/master.m3u8".into(),
            mime: "application/vnd.apple.mpegurl".into(),
            protocol_info: String::new(),
            tags: Tags::titled("Clip"),
            cover: None,
            sound: false,
            duration: Some(60.0),
            live: false,
            segments: Some(Segments::Ts),
            file: false,
            start: 0.0,
            autoplay: true,
            volume: 1.0,
            muted: false,
            subtitles: None,
            picture_here: false,
            starts_at_url: false,
            played: None,
            cast_id: String::new(),
        })
        .unwrap();
    assert_eq!(session.status().unwrap().state, State::Playing);
    assert_eq!(tv.state().requests("POST", "/play").len(), 1);
    session.stop().unwrap();
}

/// An Apple TV 3 plays from where the block is, which it's told as a
/// share of the media's length; a live stream, of no length, from its
/// start.
#[test]
fn an_older_apple_tv_plays_from_where_the_block_is() {
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::OldTv);
    tv.state().duration = 1404.0;
    let pairings = Arc::new(Pairings::load(&crate::files::Folder::app(), None));
    let target = AirPlayTarget::with(vec![tv.device()], pairings);
    let device = target.devices().remove(0);
    let mut session = target.connect(&device).unwrap();
    let load = |duration: Option<f64>| Load {
        certificate: None,
        url: "http://192.0.2.1:8080/stream/master.m3u8".into(),
        mime: "application/vnd.apple.mpegurl".into(),
        protocol_info: String::new(),
        tags: Tags::titled("Episode"),
        cover: None,
        sound: false,
        duration,
        live: duration.is_none(),
        segments: Some(Segments::Ts),
        file: false,
        start: 300.0,
        autoplay: true,
        volume: 1.0,
        muted: false,
        subtitles: None,
        picture_here: false,
        starts_at_url: false,
        played: None,
        cast_id: String::new(),
    };
    session.load(&load(Some(1404.0))).unwrap();
    let given = tv.state().items[0].start;
    assert!((given - 300.0).abs() < 1e-9, "from 300 s: {given}");

    session.load(&load(None)).unwrap();
    assert_eq!(tv.state().items[1].start, 0.0);
    session.stop().unwrap();
}

/// An Apple TV 3 asking for the code it shows is cast to once paired with
/// it, while the app runs; started again, or showing another code, it
/// needs its PIN again.
#[test]
fn an_older_apple_tv_asking_for_its_code_needs_it_while_it_shows_it() {
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::CodeTv { code: "6268" });
    let folder = crate::files::Folder::for_test("airplay-code-tv");
    let pairings = Arc::new(Pairings::load(&folder, None));
    let target = AirPlayTarget::with(vec![tv.device()], Arc::clone(&pairings));
    let device = target.devices().remove(0);
    assert!(matches!(target.connect(&device), Err(Error::NeedsPin)));
    target
        .pair(&device)
        .and_then(|pairing| pairing.finish("6268"))
        .unwrap();
    for _ in 0..2 {
        target.connect(&device).unwrap().stop().unwrap();
    }

    let restarted = AirPlayTarget::with(vec![tv.device()], Arc::new(Pairings::load(&folder, None)));
    assert!(matches!(restarted.connect(&device), Err(Error::NeedsPin)));

    tv.show_code("8259");
    assert!(matches!(target.connect(&device), Err(Error::NeedsPin)));
    target
        .pair(&device)
        .and_then(|pairing| pairing.finish("8259"))
        .unwrap();
    target.connect(&device).unwrap().stop().unwrap();
}

/// An Apple TV 3 with a password asks for it, and is cast to once given
/// it, after a restart too, as it's kept; a wrong one isn't kept, and one
/// changed since asks for it again.
#[test]
fn an_older_apple_tv_with_a_password_is_cast_to_once_given_it() {
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::PasswordTv { password: "aaa" });
    let folder = crate::files::Folder::for_test("airplay-password-tv");
    let pairings = Arc::new(Pairings::load(&folder, None));
    let target = AirPlayTarget::with(vec![tv.device()], Arc::clone(&pairings));
    let device = target.devices().remove(0);
    assert_eq!(target.asks(&device), Asks::Password);
    assert!(matches!(target.connect(&device), Err(Error::NeedsPassword)));
    let wrong = target
        .pair(&device)
        .and_then(|pairing| pairing.finish("aab"));
    assert!(
        matches!(&wrong, Err(Error::Failed(why)) if why.contains("the password is wrong")),
        "{wrong:?}"
    );
    assert!(pairings.paired().is_empty(), "a wrong one isn't kept");
    target
        .pair(&device)
        .and_then(|pairing| pairing.finish("aaa"))
        .unwrap();
    for _ in 0..2 {
        target.connect(&device).unwrap().stop().unwrap();
    }

    let restarted = AirPlayTarget::with(vec![tv.device()], Arc::new(Pairings::load(&folder, None)));
    restarted.connect(&device).unwrap().stop().unwrap();
    assert_eq!(
        tv.state().requests("POST", "/play").len(),
        0,
        "nothing played"
    );

    tv.change_password("bbb");
    assert!(matches!(
        restarted.connect(&device),
        Err(Error::NeedsPassword)
    ));
}

/// An Apple TV 4K with a password asks for it, and is cast to once given
/// it, after a restart too, as it's kept; a wrong one isn't kept, and one
/// changed since asks for it again.
#[test]
fn an_apple_tv_4k_with_a_password_is_cast_to_once_given_it() {
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::LockedTv { password: "aaa" });
    let folder = crate::files::Folder::for_test("airplay-locked-tv");
    let pairings = Arc::new(Pairings::load(&folder, None));
    let target = AirPlayTarget::with(vec![tv.device()], Arc::clone(&pairings));
    let device = target.devices().remove(0);
    assert_eq!(target.asks(&device), Asks::Password);
    assert!(matches!(target.connect(&device), Err(Error::NeedsPassword)));
    let wrong = target
        .pair(&device)
        .and_then(|pairing| pairing.finish("aab"));
    assert!(
        matches!(&wrong, Err(Error::Failed(why)) if why.contains("the password is wrong")),
        "{wrong:?}"
    );
    assert!(pairings.paired().is_empty(), "a wrong one isn't kept");
    target
        .pair(&device)
        .and_then(|pairing| pairing.finish("aaa"))
        .unwrap();
    for _ in 0..2 {
        target.connect(&device).unwrap().stop().unwrap();
    }

    let restarted = AirPlayTarget::with(vec![tv.device()], Arc::new(Pairings::load(&folder, None)));
    restarted.connect(&device).unwrap().stop().unwrap();
    assert!(tv.paired().is_empty(), "never kept paired");

    tv.change_password("bbb");
    assert!(matches!(
        restarted.connect(&device),
        Err(Error::NeedsPassword)
    ));
}

/// A TV that shows a PIN is asked for it, not a password.
#[test]
fn a_tv_that_shows_a_pin_is_asked_for_it() {
    use ::airplay::fake::{FakeReceiver, Kind};

    for kind in [Kind::Tv { pin: "1234" }, Kind::CodeTv { code: "1234" }] {
        let tv = FakeReceiver::start(kind);
        let pairings = Arc::new(Pairings::load(
            &crate::files::Folder::for_test("airplay-pin-tv"),
            None,
        ));
        let target = AirPlayTarget::with(vec![tv.device()], pairings);
        let device = target.devices().remove(0);
        assert_eq!(target.asks(&device), Asks::Pin);
    }
}

#[test]
fn an_apple_tv_4k_gets_hevc_hdr_and_dolby_vision_up_to_2160p_in_fragmented_mp4() {
    for model in ["AppleTV6,2", "AppleTV11,1", "AppleTV14,1"] {
        let tv = profile(model, None, true);
        assert_eq!(tv.video, [VideoCodec::H264, VideoCodec::Hevc], "{model}");
        assert_eq!(tv.max_size, Some(UHD), "{model}");
        assert_eq!(tv.max_bit_depth, 10, "{model}");
        assert_eq!(tv.hdr, [Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision], "{model}");
        assert_eq!(tv.dolby_vision, Some(vec![5, 8]), "{model}");
        assert_eq!(tv.hls, Some(Segments::Fmp4), "{model}");
        assert_eq!(
            tv.audio,
            [
                AudioCodec::Aac,
                AudioCodec::Ac3,
                AudioCodec::Eac3,
                AudioCodec::Alac
            ],
            "{model}"
        );
        assert_eq!(tv.max_channels, 8, "{model}");
    }
}

#[test]
fn an_apple_tv_hd_gets_hevc_without_hdr_up_to_1080p() {
    let hd = profile("AppleTV5,3", None, true);
    assert_eq!(hd.video, [VideoCodec::H264, VideoCodec::Hevc]);
    assert_eq!(hd.max_size, Some(FULL_HD));
    assert_eq!(hd.max_bit_depth, 10);
    assert!(hd.hdr.is_empty());
    assert_eq!(hd.hls, Some(Segments::Fmp4));
    assert_eq!(hd.max_channels, 8);
}

/// An Apple TV 3 refuses a stream whose sound is AC-3 or E-AC-3, and takes
/// AAC 5.1: an older Apple TV gets AAC alone, up to 5.1, and what else
/// there is re-encoded to it; an Apple TV HD and later get all four.
#[test]
fn an_older_apple_tv_gets_aac_sound_alone_up_to_5_1() {
    for model in ["AppleTV2,1", "AppleTV3,1", "AppleTV3,2"] {
        let old = profile(model, None, true);
        assert_eq!(old.audio, [AudioCodec::Aac], "{model}");
        assert_eq!(old.max_channels, 6, "{model}");
    }
    for model in ["AppleTV5,3", "AppleTV6,2", "AppleTV14,1"] {
        let newer = profile(model, None, true);
        assert_eq!(
            newer.audio,
            [
                AudioCodec::Aac,
                AudioCodec::Ac3,
                AudioCodec::Eac3,
                AudioCodec::Alac
            ],
            "{model}"
        );
        assert_eq!(newer.max_channels, 8, "{model}");
    }
}

#[test]
fn an_older_apple_tv_and_any_other_tv_get_h264() {
    let old = profile("AppleTV3,2", None, true);
    assert_eq!(old.video, [VideoCodec::H264]);
    assert_eq!(old.max_size, Some(FULL_HD));
    assert_eq!(old.hls, Some(Segments::Ts));
    for model in ["UN55TU8000", "VisionMaster", "AppleTV", "", "AppleTVx,1"] {
        let other = profile(model, None, true);
        assert_eq!(other.video, [VideoCodec::H264], "{model}");
        assert_eq!(other.audio, [AudioCodec::Aac], "{model}");
        assert_eq!(other.max_channels, 2, "{model}");
        assert_eq!(other.hls, Some(Segments::Ts), "{model}");
    }
}

#[test]
fn a_tv_of_another_make_gets_h264_whatever_hdr_its_screen_lists() {
    use ::airplay::fake::{FakeReceiver, Kind};
    use plist::{Dictionary, Value};

    // A Google TV projector lists every HDR up to 4K, yet its player plays
    // HEVC's sound over a black picture.
    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    let mode = |name: &str| {
        let mut mode = Dictionary::new();
        mode.insert("HDRMode".into(), name.into());
        Value::Dictionary(mode)
    };
    let mut display = Dictionary::new();
    display.insert("widthPixelsMax".into(), Value::Integer(3840.into()));
    display.insert("heightPixelsMax".into(), Value::Integer(2160.into()));
    display.insert(
        "HDRSupportedModes".into(),
        Value::Array(vec![mode("SDR"), mode("HDR10"), mode("DoVi"), mode("HLG")]),
    );
    let mut info = Dictionary::new();
    info.insert(
        "displays".into(),
        Value::Array(vec![Value::Dictionary(display)]),
    );
    tv.state().info = Some(info);
    let pairings = Arc::new(Pairings::load(&crate::files::Folder::app(), None));
    AirPlayPairing::start(tv.device(), Arc::clone(&pairings))
        .and_then(|pairing| pairing.finish("1234"))
        .unwrap();

    let mut projector = tv.device();
    projector.model = "VisionMaster".into();
    let target = AirPlayTarget::with(vec![projector], pairings);
    let mut session = target.connect(&target.devices().remove(0)).unwrap();
    let served = session.profile();
    assert_eq!(served, profile("VisionMaster", None, true));
    assert_eq!(served.video, [VideoCodec::H264]);
    assert!(served.hdr.is_empty(), "fitted to SDR");
    assert_eq!(served.max_size, Some(FULL_HD));
    assert_eq!(served.hls, Some(Segments::Ts));
    assert_eq!(
        tv.state().requests("GET", "/info").len(),
        1,
        "asked only its screen's shape"
    );
    session.stop().unwrap();
}

#[test]
fn a_tv_of_another_make_gets_video_of_another_shape_fitted_to_its_screen() {
    use ::airplay::Screen;

    let screen = |max_size| Screen {
        max_size,
        hdr: Vec::new(),
        dolby_vision: Vec::new(),
    };
    let fills = |model: &str, screen: Option<&Screen>| profile(model, screen, true).fills;
    for model in ["VisionMaster", "UN55TU8000", ""] {
        assert_eq!(fills(model, None), Some(16.0 / 9.0), "{model}");
        assert_eq!(
            fills(model, Some(&screen(Some((1024, 768))))),
            Some(4.0 / 3.0),
            "{model}"
        );
        assert_eq!(
            fills(model, Some(&screen(None))),
            Some(16.0 / 9.0),
            "{model}"
        );
    }
    // Apple's show a picture in its shape.
    let square = screen(Some((1080, 1080)));
    for model in [
        "AppleTV11,1",
        "AppleTV3,2",
        "AppleTV",
        "Mac16,5",
        "MacBookPro18,3",
        "iMac21,1",
        "AudioAccessory5,1",
    ] {
        assert_eq!(fills(model, Some(&square)), None, "{model}");
    }
}

#[test]
fn only_a_tv_of_another_make_is_asked_its_screen() {
    use ::airplay::fake::{FakeReceiver, Kind};
    use plist::{Dictionary, Value};

    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    let mut display = Dictionary::new();
    display.insert("widthPixels".into(), Value::Integer(1024.into()));
    display.insert("heightPixels".into(), Value::Integer(768.into()));
    let mut info = Dictionary::new();
    info.insert(
        "displays".into(),
        Value::Array(vec![Value::Dictionary(display)]),
    );
    tv.state().info = Some(info);
    let pairings = Arc::new(Pairings::load(&crate::files::Folder::app(), None));
    AirPlayPairing::start(tv.device(), Arc::clone(&pairings))
        .and_then(|pairing| pairing.finish("1234"))
        .unwrap();
    let fills = |model: &str| {
        let mut receiver = tv.device();
        receiver.model = model.into();
        let target = AirPlayTarget::with(vec![receiver], Arc::clone(&pairings));
        let mut session = target.connect(&target.devices().remove(0)).unwrap();
        let fills = session.profile().fills;
        session.stop().unwrap();
        fills
    };
    assert_eq!(fills("AppleTV11,1"), None);
    assert!(tv.state().requests("GET", "/info").is_empty());
    assert_eq!(fills("Projector"), Some(4.0 / 3.0));
    assert_eq!(tv.state().requests("GET", "/info").len(), 1);
}

/// A TV that plays files is given an MP4 or MOV it plays as it is, but
/// with subtitles, which go in the playlist of HLS alone, and video whose
/// parameter sets may come in its pictures, which Apple's players show no
/// picture of. One that doesn't play files gets HLS.
#[test]
fn a_tv_that_plays_files_gets_an_mp4_as_it_is_and_hls_with_subtitles() {
    for model in ["AppleTV11,1", "AppleTV5,3", "AppleTV3,2", "UN55TU8000"] {
        let tv = profile(model, None, true);
        assert_eq!(tv.files, [Container::Mp4], "{model}");
        assert!(tv.hls_subtitles && !tv.subtitles_beside, "{model}");
        assert!(!tv.in_band, "{model}");
        assert!(tv.fetches_urls, "{model}");
        assert!(!tv.stream && tv.sound_stream.is_empty(), "{model}");
        let hls_alone = Profile {
            files: Vec::new(),
            ..tv
        };
        assert_eq!(profile(model, None, false), hls_alone, "{model}");
    }
}

/// A TV is given files where it lists feature bit 0 and hasn't failed to
/// play one: one with AirPlay built in that lists bit 49 alone, or one
/// given HLS alone, gets HLS.
#[test]
fn only_a_tv_that_lists_files_and_hasnt_failed_one_is_given_them() {
    use ::airplay::Features;
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::OldTv);
    assert!(plays_files(&tv.device()));
    let mut built_in = tv.device();
    built_in.features =
        Features(built_in.features.0 & !(1 << Features::VIDEO) | 1 << Features::VIDEO_V2);
    assert!(built_in.shows_video());
    assert!(!plays_files(&built_in));

    let pairings = Arc::new(Pairings::load(&crate::files::Folder::app(), None));
    let files = |hls_only: Arc<HlsOnly>| {
        let target =
            AirPlayTarget::with(vec![tv.device()], Arc::clone(&pairings)).hls_only(hls_only);
        let mut session = target.connect(&target.devices().remove(0)).unwrap();
        let files = session.profile().files;
        session.stop().unwrap();
        files
    };
    assert_eq!(files(Arc::default()), [Container::Mp4]);
    let hls_only = Arc::new(HlsOnly::default());
    hls_only.add(&tv.device().id);
    assert!(files(hls_only).is_empty());
}

const FILE_URL: &str = "http://192.0.2.1:8080/stream/clip.mp4";
const HLS_URL: &str = "http://192.0.2.1:8080/stream/master.m3u8";

/// Media at `url` from `start`, played: a file as it is where `file`, else
/// HLS.
fn given(url: &str, file: bool, start: f64) -> Load {
    Load {
        certificate: None,
        url: url.into(),
        mime: if file {
            "video/mp4"
        } else {
            "application/vnd.apple.mpegurl"
        }
        .into(),
        protocol_info: String::new(),
        tags: Tags::titled("Clip"),
        cover: None,
        sound: false,
        duration: Some(60.0),
        live: false,
        segments: (!file).then_some(Segments::Ts),
        file,
        start,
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

/// Louder than full here, a TV plays at its full volume, the most it takes.
#[test]
fn above_full_volume_a_tv_is_told_full() {
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::OldTv);
    let pairings = Arc::new(Pairings::load(&crate::files::Folder::app(), None));
    let target = AirPlayTarget::with(vec![tv.device()], pairings);
    let device = target.devices().remove(0);
    let mut session = target.connect(&device).unwrap();
    let loud = Load {
        volume: 1.5,
        ..given(HLS_URL, false, 0.0)
    };
    session.load(&loud).unwrap();
    session.set_volume(0.5, false).unwrap();
    session.set_volume(2.0, false).unwrap();
    let state = tv.state();
    let told: Vec<_> = (state.requests.iter())
        .filter(|request| request.method == "SET_PARAMETER")
        .map(|request| String::from_utf8_lossy(&request.body).trim().to_owned())
        .collect();
    // It plays at full from the start, so it isn't told so.
    assert_eq!(told, ["volume: -15.000000", "volume: 0.000000"]);
}

/// `tv` says it can't play what it was given.
fn cant_play(tv: &::airplay::fake::FakeReceiver) {
    let mut error = plist::Dictionary::new();
    error.insert("domain".into(), "AVFoundationErrorDomain".into());
    error.insert("code".into(), plist::Value::Integer((-11828).into()));
    tv.state()
        .playback
        .insert("error".into(), plist::Value::Dictionary(error));
}

/// A TV that says it can't play a file as it is goes on, to be given it as
/// HLS from where it was, and is given HLS alone from then on, on the next
/// connection too. Given HLS it can't play, it's stopped, as before.
#[test]
fn a_tv_that_cant_play_a_file_is_given_hls_from_then_on() {
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::OldTv);
    let pairings = Arc::new(Pairings::load(&crate::files::Folder::app(), None));
    let hls_only = Arc::new(HlsOnly::default());
    let target = AirPlayTarget::with(vec![tv.device()], pairings).hls_only(Arc::clone(&hls_only));
    let device = target.devices().remove(0);
    let mut session = target.connect(&device).unwrap();
    session.load(&given(FILE_URL, true, 12.0)).unwrap();
    cant_play(&tv);
    assert!(
        matches!(
            session.status(),
            Err(Error::FileRefused { from, playing: true }) if (from - 12.0).abs() < 1e-9
        ),
        "to be given it again from where it was, playing"
    );
    assert!(
        tv.state().requests("POST", "/stop").is_empty(),
        "not stopped"
    );
    assert!(session.profile().files.is_empty());
    assert!(hls_only.contains(&device.id));

    session.load(&given(HLS_URL, false, 12.0)).unwrap();
    assert_eq!(session.status().unwrap().state, State::Playing);
    cant_play(&tv);
    assert_eq!(session.status().err(), Some(Error::Unplayable));
    assert_eq!(tv.state().requests("POST", "/stop").len(), 1);

    let mut again = target.connect(&device).unwrap();
    assert!(again.profile().files.is_empty(), "HLS alone");
    again.stop().unwrap();
}

/// A TV that doesn't start a file within `START_LIMIT` is given it as HLS,
/// from where it was sent meanwhile, paused as it was; HLS it doesn't
/// start in time, it's stopped.
#[test]
fn a_tv_that_doesnt_start_a_file_in_time_is_given_hls() {
    use ::airplay::fake::{FakeReceiver, Kind};

    let tv = FakeReceiver::start(Kind::Tv { pin: "1234" });
    tv.state().never_ready = true;
    let clock = Clock::stepped(Instant::now());
    let pairings = Arc::new(Pairings::load(&crate::files::Folder::app(), None));
    AirPlayPairing::start(tv.device(), Arc::clone(&pairings))
        .and_then(|pairing| pairing.finish("1234"))
        .unwrap();
    let hls_only = Arc::new(HlsOnly::default());
    let target = AirPlayTarget::with(vec![tv.device()], pairings)
        .hls_only(Arc::clone(&hls_only))
        .timed_by(clock.clone());
    let device = target.devices().remove(0);
    let mut session = target.connect(&device).unwrap();
    session.load(&given(FILE_URL, true, 0.0)).unwrap();
    session.seek(Seconds(5.0)).unwrap();
    session.pause().unwrap();
    clock.step(START_LIMIT - Duration::from_secs(1));
    assert_eq!(session.status().unwrap().state, State::Buffering);
    assert!(!hls_only.contains(&device.id), "not yet");

    clock.step(Duration::from_secs(1));
    assert!(
        matches!(
            session.status(),
            Err(Error::FileRefused { from, playing: false }) if (from - 5.0).abs() < 1e-9
        ),
        "from where it was sent, paused"
    );
    assert!(hls_only.contains(&device.id));
    assert!(tv.state().requests("POST", "/stop").is_empty());

    session.load(&given(HLS_URL, false, 5.0)).unwrap();
    clock.step(START_LIMIT);
    assert_eq!(session.status().err(), Some(Error::NotStarted));
    assert_eq!(tv.state().requests("POST", "/stop").len(), 1);
}

#[test]
fn what_it_says_its_doing_is_what_the_block_shows() {
    assert_eq!(state(PlaybackState::Loading), State::Buffering);
    assert_eq!(state(PlaybackState::Playing), State::Playing);
    assert_eq!(state(PlaybackState::Paused), State::Paused);
    assert_eq!(state(PlaybackState::Ended), State::Ended);
}
