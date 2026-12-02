use std::time::Instant;

use super::*;

#[cfg(target_os = "macos")]
#[path = "server+macos.rs"]
mod macos;

/// A cast of the clip to a device that takes an MPEG-TS stream.
fn streamed(server: &Server) -> Cast {
    let clip = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.mp4");
    let profile = Profile {
        files: Vec::new(),
        hls: None,
        stream: true,
        ..Profile::default()
    };
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    server
        .add(CastRequest::new(Source::File(clip), profile), here)
        .unwrap()
}

/// Where a device reaches this computer: over its IP version.
#[test]
fn the_way_back_from_a_device() {
    let any_v6 = SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0));
    let any_v4 = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    let at = |text: &str| text.parse::<SocketAddr>().unwrap();
    assert_eq!(
        local_address(at("[::1]:8009"), any_v6).unwrap(),
        IpAddr::from(Ipv6Addr::LOCALHOST)
    );
    assert_eq!(
        local_address(at("127.0.0.1:8009"), any_v6).unwrap(),
        IpAddr::from(Ipv4Addr::LOCALHOST)
    );
    assert!(matches!(
        local_address(at("[::1]:8009"), any_v4),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn a_stream_past_the_most_stops_the_oldest_still_made() {
    let server = Server::start_with((Ipv4Addr::LOCALHOST, 0).into(), 1.0).unwrap();
    let cast = streamed(&server);
    let state = &cast.state;
    let stopped = |stop: &Arc<AtomicBool>| stop.load(Ordering::Relaxed);
    let made: Vec<_> = (0..MOST_STREAMS).map(|_| state.new_stream()).collect();
    assert!(!made.iter().any(stopped));

    let newer = state.new_stream();
    assert!(stopped(&made[0]), "the oldest stopped");
    assert!(!made[1..].iter().any(stopped));
    assert!(!stopped(&newer));

    // One that's ended leaves room: the oldest still made goes on.
    drop(newer);
    let newest = state.new_stream();
    assert!(!made[1..].iter().any(stopped) && !stopped(&newest));

    // Closing the cast stops them all, and any asked for after.
    state.close();
    assert!(made[1..].iter().all(stopped) && stopped(&newest));
    assert!(stopped(&state.new_stream()));
}

#[test]
fn a_stream_asked_for_as_the_cast_closes_is_stopped_too() {
    let server = Server::start_with((Ipv4Addr::LOCALHOST, 0).into(), 1.0).unwrap();
    let cast = streamed(&server);
    let state = Arc::clone(&cast.state);
    // As `close` does, while a stream is being asked for.
    let streams = lock(&state.streams);
    let asked = thread::spawn({
        let state = Arc::clone(&state);
        move || state.new_stream()
    });
    thread::sleep(Duration::from_millis(100));
    state.stop.store(true, Ordering::Relaxed);
    for stream in streams.iter() {
        stream.store(true, Ordering::Relaxed);
    }
    drop(streams);
    assert!(asked.join().unwrap().load(Ordering::Relaxed));
}

#[test]
fn subtitles_switched_from_are_no_longer_read() {
    let server = Server::start_with((Ipv4Addr::LOCALHOST, 0).into(), 1.0).unwrap();
    let cast = streamed(&server);
    let state = &cast.state;
    let srt = SubtitleSource::File {
        path: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.srt"),
        stream: 0,
        encoding: None,
        class: None,
    };
    let read = |source: Option<SubtitleSource>| {
        state.set_subtitles(source);
        lock(&state.subtitles).clone()
    };
    let stopped = |subtitles: &Subtitles| subtitles.stop.load(Ordering::Relaxed);
    let first = read(Some(srt.clone())).unwrap();
    let second = read(Some(srt.clone())).unwrap();
    let third = read(Some(srt.clone())).unwrap();
    assert!(stopped(&first) && stopped(&second), "those switched from");
    assert!(!stopped(&third), "the one read");
    assert!(read(None).is_none());
    assert!(stopped(&third), "switched off");

    let last = read(Some(srt.clone())).unwrap();
    assert!(!stopped(&last));
    state.close();
    assert!(stopped(&last), "the cast closed");
    assert!(stopped(&read(Some(srt)).unwrap()), "asked for after");
}

#[test]
fn a_cast_called_off_while_its_media_is_read_is_given_up_on_soon() {
    let server = Server::start_with((Ipv4Addr::LOCALHOST, 0).into(), 1.0).unwrap();
    // A host that takes the request and sends nothing back.
    let host = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}/recording.ts", host.local_addr().unwrap());
    let request = CastRequest::new(Source::Stream { url, live: false }, Profile::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    thread::scope(|scope| {
        let adding = scope.spawn(|| server.add_unless(request, here, &cancel));
        let _held = host.accept().unwrap();
        thread::sleep(Duration::from_millis(300));
        assert!(!adding.is_finished(), "waits on the host");
        cancel.store(true, Ordering::Relaxed);
        let called_off = Instant::now();
        while !adding.is_finished() {
            assert!(called_off.elapsed() < Duration::from_secs(5), "reads on");
            thread::sleep(Duration::from_millis(20));
        }
        assert!(adding.join().unwrap().is_err());
    });
    assert!(server.casts().is_empty());
}

/// The cast `state` is, its segments found as far as `cuts` says.
fn found_as(state: &CastState, cuts: Arc<segments::Cuts>) -> CastState {
    CastState {
        token: state.token.clone(),
        device: state.device,
        base: state.base.clone(),
        file_name: state.file_name.clone(),
        media: Arc::clone(&state.media),
        output: Output::Vod(Vod::new(Arc::clone(&state.media), cuts)),
        variant: Variant {
            bandwidth: 1,
            codecs: None,
            supplemental: None,
            resolution: None,
            frame_rate: None,
            hdr: None,
        },
        hls_subtitles: true,
        request: state.request.clone(),
        stop: Arc::default(),
        streams: Mutex::default(),
        subtitles: Mutex::default(),
    }
}

/// A response's text and whether it's to be asked for again each time.
fn listed(response: &Response) -> (String, bool) {
    let Body::Bytes(bytes) = &response.body else {
        panic!("a playlist");
    };
    let again = response
        .headers
        .iter()
        .any(|(name, value)| name == "Cache-Control" && value == "no-cache");
    (String::from_utf8(bytes.to_vec()).unwrap(), again)
}

/// While its keyframes are found, a cast serves the segments found, and
/// their subtitles, in playlists asked for again each time, and serves all
/// of them once all are found.
#[test]
fn serves_the_segments_found_as_they_are() {
    let server = Server::start_with((Ipv4Addr::LOCALHOST, 0).into(), 1.0).unwrap();
    let cast = streamed(&server);
    let found = |end: f64| segments::Timeline {
        starts: vec![0.0, 1.0],
        end,
        keyframes: None,
    };
    let cuts = segments::Cuts::scanned_as(found(1.0), 1.0);
    let state = found_as(&cast.state, Arc::clone(&cuts));
    let Output::Vod(vod) = &state.output else {
        unreachable!();
    };
    state.set_subtitles(Some(SubtitleSource::File {
        path: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.srt"),
        stream: 0,
        encoding: None,
        class: None,
    }));
    let status = |name: &str| match state.respond_subtitles(name) {
        Some(response) => response.status,
        None => state.respond_vod(vod, name).status,
    };

    let (playlist, again) = listed(&state.respond_vod(vod, "video.m3u8"));
    assert!(again && playlist.contains("#EXT-X-PLAYLIST-TYPE:EVENT"));
    assert!(playlist.ends_with("\n0.ts\n"), "{playlist}");
    let (subtitles, again) = listed(&state.respond_subtitles("subs.m3u8").unwrap());
    assert!(again && subtitles.ends_with("\ns0.vtt\n"), "{subtitles}");
    assert_eq!(status("s0.vtt"), 200);
    assert_eq!((status("1.ts"), status("s1.vtt")), (404, 404), "not yet");

    cuts.found_as(found(2.0), true);
    let (playlist, again) = listed(&state.respond_vod(vod, "video.m3u8"));
    assert!(!again && playlist.ends_with("\n1.ts\n#EXT-X-ENDLIST\n"));
    let (subtitles, again) = listed(&state.respond_subtitles("subs.m3u8").unwrap());
    assert!(!again && subtitles.ends_with("\ns1.vtt\n#EXT-X-ENDLIST\n"));
    assert_eq!(status("s1.vtt"), 200);
    assert_eq!(
        (status("2.ts"), status("s2.vtt")),
        (404, 404),
        "past the last"
    );
    state.close();
}

#[test]
fn reads_time_seeks() {
    assert_eq!(npt_start("npt=12.5-"), Some(12.5));
    assert_eq!(npt_start("npt=0:01:02.5-30"), Some(62.5));
    assert_eq!(npt_start("npt=-"), Some(0.0));
    assert_eq!(npt_start("bytes=0-"), None);
    assert_eq!(npt_start("npt=abc-"), None);
}

#[test]
fn names_segments() {
    assert_eq!(segment_number("12.ts", Segments::Ts), Some(12));
    assert_eq!(segment_number("3.m4s", Segments::Fmp4), Some(3));
    assert_eq!(segment_number("3.ts", Segments::Fmp4), None);
    assert_eq!(segment_number("x.ts", Segments::Ts), None);
}

/// A copied HEVC record whose samples alone carry its parameter sets is
/// given its first keyframe's for fragmented MP4, and not for MPEG-TS,
/// whose samples carry them.
#[test]
fn completes_a_copied_record_for_fragmented_mp4_alone() {
    let Some(path) = crate::tests::ignored("DV8_TEST.mp4") else {
        return;
    };
    let source = Source::File(path);
    let profile = |segments| Profile {
        files: Vec::new(),
        hls: Some(segments),
        video: vec![crate::VideoCodec::Hevc],
        max_size: Some(crate::UHD),
        max_bit_depth: 10,
        hdr: vec![crate::Hdr::Hdr10],
        ..Profile::default()
    };
    for (segments, completed) in [(Segments::Fmp4, true), (Segments::Ts, false)] {
        let mut input = media::open(&source, Arc::new(AtomicBool::new(false))).unwrap();
        let info = MediaInfo::read(&input, &source.location());
        let request = CastRequest::new(source.clone(), profile(segments));
        let plan = plan::plan(&info, &request).unwrap();
        assert!(
            matches!(plan.video, Some(VideoPlan::Copy { .. })),
            "{segments:?}"
        );
        let record = completed_hvcc(&mut input, &plan);
        assert_eq!(record.is_some(), completed, "{segments:?}");
        assert!(record.is_none_or(|record| !hvcc::lacks_parameter_sets(&record)));
    }
}
