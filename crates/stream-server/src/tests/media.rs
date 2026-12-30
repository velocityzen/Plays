use std::fs;
use std::io::Read;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use ffmpeg::format::context::Input;
use subtitles::testing::{webvtt_mkv, webvtt_mp4};

use super::*;

/// `name`, in `tests/fixtures`.
fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// Surround sound has a center channel. Mono has none, as its one channel is
/// all of the sound.
#[test]
fn finds_the_center_among_several_channels() {
    crate::init();
    for (name, center) in [("clip-sound-ac3.mkv", true), ("clip.mp4", false)] {
        let source = Source::File(fixture(name));
        let input = Opener::default().open(&source, Arc::default()).unwrap();
        let info = MediaInfo::read(&input, &source.location());
        let sounds: Vec<bool> = (info.streams.iter())
            .filter_map(|stream| match &stream.kind {
                StreamKind::Audio(audio) => Some(audio.center),
                _ => None,
            })
            .collect();
        assert_eq!(sounds, [center], "{name}");
    }
}

/// A track named in Windows-1252, not UTF-8, as a Matroska file's may be,
/// named as it says.
#[test]
fn reads_a_track_named_in_another_encoding() {
    crate::init();
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/western-tags.mkv");
    let source = Source::File(path);
    let input = Opener::default().open(&source, Arc::default()).unwrap();
    let info = MediaInfo::read(&input, &source.location());
    let titles: Vec<_> = info
        .streams
        .iter()
        .map(|stream| stream.title.as_deref())
        .collect();
    assert_eq!(titles, [Some("Français")]);
}

/// Dolby Vision is HDR10 or HLG to a player without it, as its base
/// layer's compatibility says: HDR10 for profiles 7, 8.1 and 10.1, HLG for
/// 8.4, SDR for 8.2. With none (profiles 5, 10.0 and 20) it's IPT, which
/// is neither, whatever it's tagged. A configuration too short to say
/// leaves it to the colors: IPT tagged so (profile 20) or not as HDR
/// (profile 5). Its profile is the configuration's, where it says.
#[test]
fn reads_dolby_visions_base_layer_as_hdr10_or_hlg() {
    use ffi::AVColorSpace::*;
    use ffi::AVColorTransferCharacteristic::*;
    crate::init();
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip-odd-colors.mkv");
    let mut input = Opener::default()
        .open(&Source::File(path), Arc::default())
        .unwrap();
    let index = input.streams().best(Type::Video).unwrap().index();
    // With `Some((size, profile, compatibility))`, a Dolby Vision
    // configuration that long, saying those where it's long enough.
    let mut read = |transfer, space, configuration: Option<(usize, u8, u8)>| {
        let mut stream = input.stream_mut(index).unwrap();
        // SAFETY: the stream is ours and open; its parameters take these
        // values FFmpeg names, and side data FFmpeg allocates, written
        // within its size.
        unsafe {
            let parameters = (*stream.as_mut_ptr()).codecpar;
            (*parameters).color_trc = transfer;
            (*parameters).color_space = space;
            ffi::av_packet_side_data_remove(
                (*parameters).coded_side_data,
                &raw mut (*parameters).nb_coded_side_data,
                ffi::AVPacketSideDataType::AV_PKT_DATA_DOVI_CONF,
            );
            if let Some((size, profile, compatibility)) = configuration {
                let made = ffi::av_packet_side_data_new(
                    &raw mut (*parameters).coded_side_data,
                    &raw mut (*parameters).nb_coded_side_data,
                    ffi::AVPacketSideDataType::AV_PKT_DATA_DOVI_CONF,
                    size,
                    0,
                );
                assert!(!made.is_null());
                std::ptr::write_bytes((*made).data, 0, size);
                if size > 2 {
                    (*made).data.add(2).write(profile);
                }
                if size > 7 {
                    (*made).data.add(7).write(compatibility);
                }
            }
        }
        let info = video_info(&input.stream(index).unwrap());
        (info.hdr, info.base_hdr, info.ipt, info.dolby_vision)
    };

    let (hdr10, hlg) = (Some(Hdr::Hdr10), Some(Hdr::Hlg));
    assert_eq!(
        read(AVCOL_TRC_SMPTE2084, AVCOL_SPC_BT2020_NCL, None),
        (hdr10, hdr10, false, None)
    );
    assert_eq!(
        read(AVCOL_TRC_ARIB_STD_B67, AVCOL_SPC_BT2020_NCL, None),
        (hlg, hlg, false, None)
    );
    assert_eq!(
        read(AVCOL_TRC_BT709, AVCOL_SPC_BT709, None),
        (None, None, false, None)
    );

    let dolby_vision = Some(Hdr::DolbyVision);
    let whole = |profile, compatibility| Some((24, profile, compatibility));
    assert_eq!(
        read(AVCOL_TRC_SMPTE2084, AVCOL_SPC_BT2020_NCL, whole(8, 1)),
        (dolby_vision, hdr10, false, Some(8))
    );
    assert_eq!(
        read(AVCOL_TRC_ARIB_STD_B67, AVCOL_SPC_BT2020_NCL, whole(8, 4)),
        (dolby_vision, hlg, false, Some(8))
    );
    assert_eq!(
        read(AVCOL_TRC_BT709, AVCOL_SPC_BT709, whole(8, 2)),
        (dolby_vision, None, false, Some(8))
    );
    for (transfer, space, profile) in [
        (AVCOL_TRC_SMPTE2084, AVCOL_SPC_IPT_C2, 20),
        (AVCOL_TRC_UNSPECIFIED, AVCOL_SPC_UNSPECIFIED, 5),
        (AVCOL_TRC_SMPTE2084, AVCOL_SPC_BT2020_NCL, 10),
    ] {
        assert_eq!(
            read(transfer, space, whole(profile, 0)),
            (dolby_vision, None, true, Some(profile)),
            "{transfer:?} {space:?}"
        );
    }

    let short = Some((4, 5, 0));
    assert_eq!(
        read(AVCOL_TRC_SMPTE2084, AVCOL_SPC_BT2020_NCL, short),
        (dolby_vision, hdr10, false, None)
    );
    for (transfer, space) in [
        (AVCOL_TRC_SMPTE2084, AVCOL_SPC_IPT_C2),
        (AVCOL_TRC_UNSPECIFIED, AVCOL_SPC_UNSPECIFIED),
    ] {
        assert_eq!(
            read(transfer, space, short),
            (dolby_vision, None, true, None),
            "{transfer:?} {space:?}"
        );
    }
}

/// A video's file asks for it turned as its display matrix says, and
/// shown at its pixels' shape, its container's before its coded
/// pictures'.
#[test]
fn reads_how_its_file_asks_a_video_shown() {
    crate::init();
    let read = |name: &str| {
        let source = Source::File(fixture(name));
        let input = Opener::default().open(&source, Arc::default()).unwrap();
        let info = MediaInfo::read(&input, &source.location());
        let video = info.video(info.first(Track::Video).unwrap()).unwrap();
        (video.own, video.container_aspect)
    };
    let wide = |(own, container): (Adjustments, bool)| {
        let aspect = own.aspect.expect("a shape");
        assert!((aspect - 16.0 / 9.0).abs() < 1e-9, "{aspect}");
        (
            Adjustments {
                aspect: None,
                ..own
            },
            container,
        )
    };
    let plain = Adjustments::default();
    assert_eq!(read("clip.mp4"), (plain, false));
    let turned = Adjustments { turns: 3, ..plain };
    assert_eq!(read("shapes/turned.mp4"), (turned, false));
    assert_eq!(wide(read("shapes/wide.mp4")), (plain, false));
    assert_eq!(wide(read("shapes/wide.mkv")), (plain, true));
}

/// No shape from a picture of no height, nor from a shape unsaid or not
/// a shape; the container's square pixels where the coded pictures say
/// nothing are theirs too, kept by a copy.
#[test]
fn reads_no_shape_from_too_little() {
    crate::init();
    let mut input = Opener::default()
        .open(&Source::File(fixture("clip.mp4")), Arc::default())
        .unwrap();
    let index = input.streams().best(Type::Video).unwrap().index();
    let mut read = |height, container: (i32, i32), coded: (i32, i32)| {
        let ratio = |(num, den)| ffi::AVRational { num, den };
        let mut stream = input.stream_mut(index).unwrap();
        // SAFETY: the stream is ours and open, and these plain numbers.
        unsafe {
            let raw = stream.as_mut_ptr();
            (*(*raw).codecpar).height = height;
            (*raw).sample_aspect_ratio = ratio(container);
            (*(*raw).codecpar).sample_aspect_ratio = ratio(coded);
        }
        let info = video_info(&input.stream(index).unwrap());
        (info.own.aspect, info.container_aspect)
    };
    assert_eq!(read(120, (1, 1), (0, 1)), (None, false));
    assert_eq!(read(120, (0, 1), (0, 1)), (None, false));
    assert_eq!(read(120, (-4, 3), (4, -3)), (None, false));
    assert_eq!(read(0, (4, 3), (4, 3)), (None, false));
    assert!(!read(120, (0, 1), (4, 3)).1, "the coded pictures say it");
    let coded = read(120, (0, 1), (4, 3)).0.expect("the coded shape");
    assert!((coded - 16.0 / 9.0).abs() < 1e-9, "{coded}");
    // Pixels at most 16 times as wide, or as narrow, as square, as the
    // player takes them.
    let wide = read(120, (100, 1), (0, 1)).0.expect("a wide shape");
    assert!((wide - 160.0 * 16.0 / 120.0).abs() < 1e-9, "{wide}");
    let narrow = read(120, (0, 1), (1, 100)).0.expect("a narrow shape");
    assert!((narrow - 160.0 / 16.0 / 120.0).abs() < 1e-9, "{narrow}");
}

/// Opened `name`, in `tests/fixtures`, and its video's index.
pub(super) fn opened(name: &str) -> (Input, usize) {
    crate::init();
    let input = Opener::default()
        .open(&Source::File(fixture(name)), Arc::default())
        .unwrap();
    let index = input.streams().best(Type::Video).unwrap().index();
    (input, index)
}

/// A field order is read as the number it is, which a file can make one
/// FFmpeg has no name for: interlaced where FFmpeg names it so, and
/// progressive where it names it so, doesn't know, or has no name for it.
#[test]
fn reads_a_field_order_ffmpeg_has_no_name_for_as_progressive() {
    use ffi::AVFieldOrder::*;
    let (mut input, index) = opened("clip.mp4");
    let mut interlaced = |order: u32| {
        // SAFETY: the stream is ours and open; its field order is written
        // as the C int it is, as a demuxer passing a file's on would.
        unsafe {
            let parameters = (*input.stream_mut(index).unwrap().as_mut_ptr()).codecpar;
            (&raw mut (*parameters).field_order)
                .cast::<u32>()
                .write(order);
        }
        video_info(&input.stream(index).unwrap()).interlaced
    };
    for order in [AV_FIELD_TT, AV_FIELD_BB, AV_FIELD_TB, AV_FIELD_BT] {
        assert!(interlaced(order as u32), "{order:?}");
    }
    for order in [AV_FIELD_UNKNOWN as u32, AV_FIELD_PROGRESSIVE as u32, 100] {
        assert!(!interlaced(order), "{order}");
    }
}

/// Dolby Vision's enhancement layer in a track of its own, its base layer
/// in another, is read as one alone, as the player takes it, and never
/// picked to play, as a cover picture isn't.
#[test]
fn reads_an_enhancement_layer_alone() {
    let (mut input, index) = opened("clip-odd-colors.mkv");
    let mut alone = |enhancement: u8, base: u8| {
        let mut stream = input.stream_mut(index).unwrap();
        // SAFETY: the stream is ours and open; the side data FFmpeg
        // allocates is written within its size.
        unsafe {
            let parameters = (*stream.as_mut_ptr()).codecpar;
            ffi::av_packet_side_data_remove(
                (*parameters).coded_side_data,
                &raw mut (*parameters).nb_coded_side_data,
                ffi::AVPacketSideDataType::AV_PKT_DATA_DOVI_CONF,
            );
            let made = ffi::av_packet_side_data_new(
                &raw mut (*parameters).coded_side_data,
                &raw mut (*parameters).nb_coded_side_data,
                ffi::AVPacketSideDataType::AV_PKT_DATA_DOVI_CONF,
                24,
                0,
            );
            assert!(!made.is_null());
            std::ptr::write_bytes((*made).data, 0, 24);
            (*made).data.add(2).write(7);
            (*made).data.add(5).write(enhancement);
            (*made).data.add(6).write(base);
        }
        video_info(&input.stream(index).unwrap()).layer_only
    };
    assert!(alone(1, 0));
    assert!(!alone(1, 1), "both layers in one track");
    assert!(!alone(0, 1), "the base layer's track");
    assert!(!alone(0, 0));

    let video = |index, default, layer_only| StreamInfo {
        index,
        kind: StreamKind::Video(VideoInfo {
            layer_only,
            ..video_info(&input.stream(0).unwrap())
        }),
        language: None,
        title: None,
        default,
    };
    let media = MediaInfo {
        container: Container::Mp4,
        duration: None,
        start: 0.0,
        bit_rate: None,
        streams: vec![video(0, true, true), video(1, false, false)],
    };
    assert_eq!(media.first(Track::Video), Some(1));
    // Nor a cover picture, marked default.
    let picture = StreamInfo {
        kind: StreamKind::Video(VideoInfo {
            picture: true,
            ..video_info(&input.stream(0).unwrap())
        }),
        ..video(0, true, false)
    };
    let media = MediaInfo {
        streams: vec![picture, video(1, false, false)],
        ..media
    };
    assert_eq!(media.first(Track::Video), Some(1));
}

/// Of profile 7, a video whose enhancement layer adds to it, in its own
/// track or in a track of its own, is found so, and its file read from its
/// start again; not one whose enhancement layer is missing, nor the layer
/// itself, nor other video.
#[test]
fn finds_the_videos_an_enhancement_layer_adds_to() {
    use enhancement::testing::{Layout, pq_media, profile_7_media};

    crate::init();
    let enhanced = |path: PathBuf| {
        let mut input = ffmpeg_safe::input_file(&path).unwrap();
        let mut media = MediaInfo::read(&input, &path.to_string_lossy());
        let read = |media: &MediaInfo| -> Vec<(usize, bool)> {
            (media.streams.iter())
                .filter_map(|stream| match &stream.kind {
                    StreamKind::Video(video) => Some((stream.index, video.enhanced)),
                    _ => None,
                })
                .collect()
        };
        assert!(
            read(&media).iter().all(|(_, enhanced)| !enhanced),
            "not yet"
        );
        media.find_enhancements(&mut input);
        let (_, packet) = input.packets().next().unwrap();
        assert!(packet.pts().is_some_and(|pts| pts <= 0), "from the start");
        read(&media)
    };
    assert_eq!(enhanced(profile_7_media(Layout::OneTrack)), [(0, true)]);
    assert_eq!(
        enhanced(profile_7_media(Layout::TwoTracks)),
        [(0, false), (1, true)],
        "the layer's track first"
    );
    assert_eq!(enhanced(profile_7_media(Layout::Missing)), [(0, false)]);
    assert_eq!(enhanced(pq_media()), [(0, false)]);
}

/// A video's frame rate is as the player takes it
/// (`ffmpeg_safe::frame_rate`).
#[test]
fn reads_the_frame_rate_as_the_player_does() {
    let (mut input, index) = opened("clip.mp4");
    let mut rate = |average: (i32, i32), guessed: (i32, i32)| {
        let ratio = |(num, den)| ffi::AVRational { num, den };
        let mut stream = input.stream_mut(index).unwrap();
        // SAFETY: the stream is ours and open, and these plain numbers.
        unsafe {
            (*stream.as_mut_ptr()).avg_frame_rate = ratio(average);
            (*stream.as_mut_ptr()).r_frame_rate = ratio(guessed);
        }
        video_info(&input.stream(index).unwrap()).frame_rate
    };
    assert_eq!(rate((25, 1), (50, 1)), Some(25.0));
    assert_eq!(rate((0, 0), (30_000, 1001)), Some(30_000.0 / 1001.0));
    assert_eq!(rate((481, 1), (25, 1)), None);
}

/// Subtitles FFmpeg demuxes but can't decode are text, as the `subtitles`
/// crate reads them: WebVTT in MP4, which FFmpeg reads as data, and in
/// Matroska.
#[test]
fn reads_subtitles_ffmpeg_cant_decode_as_text() {
    crate::init();
    let folder = std::env::temp_dir()
        .join("plays-stream-server-tests")
        .join("demuxed-info");
    fs::create_dir_all(&folder).unwrap();
    let header = "WEBVTT\n";
    let files = [
        (
            "webvtt.mp4",
            webvtt_mp4(header, &[(500, &[(None, None, "Hi")])]),
        ),
        ("webvtt.mkv", webvtt_mkv(header, &[(0, 500, "Hi", None)])),
    ];
    for (name, bytes) in files {
        let path = folder.join(name);
        fs::write(&path, bytes).unwrap();
        let input = Opener::default()
            .open(&Source::File(path), Arc::default())
            .unwrap();
        let info = MediaInfo::read(&input, name);
        let kind = info.stream(0).map(|stream| &stream.kind);
        assert!(
            matches!(kind, Some(StreamKind::Subtitle { text: true, .. })),
            "{name}: {kind:?}"
        );
    }
}

/// ASS and SSA are styled, as a stream and as a file; SRT isn't, nor is
/// a file that can't be read, or a stream it hasn't.
#[test]
fn reads_ass_and_ssa_as_styled() {
    crate::init();
    let folder = std::env::temp_dir()
        .join("plays-stream-server-tests")
        .join("styled");
    fs::create_dir_all(&folder).unwrap();
    let event = "Dialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,Hi\n";
    let files = [
        (
            "styled.ass",
            format!(
                "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontsize\n\
                 Style: Default,20\n\n[Events]\nFormat: Layer, Start, End, Style, Name, \
                 MarginL, MarginR, MarginV, Effect, Text\n{event}"
            ),
            true,
        ),
        (
            "styled.ssa",
            format!(
                "[Script Info]\nScriptType: v4.00\n\n[V4 Styles]\nFormat: Name, Fontsize\n\
                 Style: Default,20\n\n[Events]\nFormat: Marked, Start, End, Style, Name, \
                 MarginL, MarginR, MarginV, Effect, Text\n{}",
                event.replace("Dialogue: 0", "Dialogue: Marked=0")
            ),
            true,
        ),
        (
            "plain.srt",
            "1\n00:00:00,000 --> 00:00:01,000\nHi\n".to_owned(),
            false,
        ),
    ];
    for (name, text, styled) in files {
        let path = folder.join(name);
        fs::write(&path, text).unwrap();
        let input = Opener::default()
            .open(&Source::File(path.clone()), Arc::default())
            .unwrap();
        let kind = MediaInfo::read(&input, name)
            .stream(0)
            .map(|stream| stream.kind.clone());
        assert!(
            matches!(kind, Some(StreamKind::Subtitle { text: true, styled: s }) if s == styled),
            "{name}: {kind:?}"
        );
        assert_eq!(is_styled_file(&path, 0), styled, "{name}");
        assert!(!is_styled_file(&path, 1), "{name}: a stream it hasn't");
    }
    assert!(!is_styled_file(&folder.join("none.ass"), 0));
    // FFmpeg's demuxers give SSA as ASS, but its own codec is styled too.
    assert!(is_styled(Id::SSA));
    assert!(!is_styled(Id::SUBRIP));
}

/// A stream tagged as in no language, or one unknown, has none.
#[test]
fn reads_no_language_from_none_or_an_unknown_one() {
    let (mut input, index) = opened("clip.mp4");
    let mut language = |code: &std::ffi::CStr| {
        let mut stream = input.stream_mut(index).unwrap();
        // SAFETY: the stream is ours and open; FFmpeg copies the strings.
        unsafe {
            let raw = stream.as_mut_ptr();
            ffi::av_dict_set(
                &raw mut (*raw).metadata,
                c"language".as_ptr(),
                code.as_ptr(),
                0,
            );
        }
        let info = MediaInfo::read(&input, "clip.mp4");
        info.stream(index).unwrap().language.clone()
    };
    assert_eq!(language(c"fra").as_deref(), Some("fra"));
    assert_eq!(language(c"und"), None);
    assert_eq!(language(c"zxx"), None, "no linguistic content");
}

#[test]
fn a_playlist_on_disk_reaches_no_network() {
    crate::init();
    // Each connection counted and cut off, so one fails rather than waits.
    let listening = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listening.local_addr().unwrap().port();
    let connected = Arc::new(AtomicUsize::new(0));
    let counting = Arc::clone(&connected);
    thread::spawn(move || {
        for stream in listening.incoming() {
            counting.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });
    let folder = std::env::temp_dir().join(format!("stream-server-network-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let list = folder.join("list.m3u8");
    let segment = format!("http://127.0.0.1:{port}/segment.ts");
    fs::write(
        &list,
        format!("#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\n{segment}\n#EXT-X-ENDLIST\n"),
    )
    .unwrap();
    let opened = Opener::default().open(&Source::File(list), Arc::default());
    fs::remove_dir_all(&folder).ok();
    assert!(opened.is_err());
    assert_eq!(connected.load(Ordering::SeqCst), 0);
}

/// An HLS stream has the bit rate that its master playlist lists it with.
/// One whose playlist says none has none.
#[test]
fn an_hls_stream_has_the_bit_rate_its_master_playlist_says() {
    crate::init();
    let folder = std::env::temp_dir().join(format!("stream-server-rate-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let sound = fixture("tune.flac");
    fs::copy(sound, folder.join("tune.flac")).unwrap();
    let list = "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:2,\ntune.flac\n#EXT-X-ENDLIST\n";
    fs::write(folder.join("list.m3u8"), list).unwrap();
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=3387361\nlist.m3u8\n";
    fs::write(folder.join("master.m3u8"), master).unwrap();
    let rate = |name: &str| {
        let list = folder.join(name);
        let input = (Opener::default().open(&Source::File(list), Arc::default())).unwrap();
        MediaInfo::read(&input, name).bit_rate
    };
    let rates = [rate("master.m3u8"), rate("list.m3u8")];
    let own = rate("tune.flac");
    fs::remove_dir_all(&folder).ok();
    assert_eq!(rates, [Some(3_387_361), None]);
    assert!(own.is_some_and(|rate| rate > 0), "a file's own: {own:?}");
}

/// A host that takes requests and sends nothing back, and a stream on it.
fn hung() -> (TcpListener, Source) {
    let host = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/recording.ts", host.local_addr().unwrap());
    (
        host,
        Source::Stream {
            url,
            certificate: None,
            live: false,
        },
    )
}

/// A stream waiting on a host that never answers, its flag set once it's
/// asked, is told to stop, counted for the flag, and gives up as told;
/// told again, it's counted again.
#[test]
fn a_read_told_to_stop_is_counted_for_its_flag() {
    crate::init();
    let (host, source) = hung();
    let stop = Arc::new(AtomicBool::new(false));
    thread::scope(|scope| {
        let opening = scope.spawn(|| Opener::default().open(&source, Arc::clone(&stop)));
        let (mut held, _) = host.accept().unwrap();
        let mut asked = Vec::new();
        while !asked.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            held.read_exact(&mut byte).unwrap();
            asked.push(byte[0]);
        }
        assert_eq!(told::times(&stop), 0, "asked, not told");
        stop.store(true, Ordering::Relaxed);
        told::until(&stop);
        let Err(err) = opening.join().unwrap() else {
            panic!("opened");
        };
        let exit = ffmpeg::Error::Exit.to_string();
        assert!(err.to_string().ends_with(&exit), "{err}");
    });
    let times = told::times(&stop);
    assert!(stopping(&stop));
    assert_eq!(told::times(&stop), times + 1);
}

/// Reads not told to stop aren't counted: a file read through with its
/// flag never set, nor one flag for another's.
#[test]
fn reads_not_told_to_stop_are_not_counted() {
    crate::init();
    let unset = Arc::new(AtomicBool::new(false));
    let set = Arc::new(AtomicBool::new(true));
    let mut input = Opener::default()
        .open(&Source::File(fixture("clip.mp4")), Arc::clone(&unset))
        .unwrap();
    assert!(input.packets().count() > 0);
    assert!(!stopping(&unset));
    assert!(stopping(&set));
    assert_eq!(told::times(&unset), 0);
    assert_eq!(told::times(&set), 1);
}

/// The tags whose sample entry need not hold the parameter sets say
/// they may come in the pictures; those whose entry holds them, and a
/// stream of no tag, as in Matroska, don't.
#[test]
fn only_tags_of_parameter_sets_in_the_pictures_say_so() {
    let tag = |name: &[u8; 4]| u32::from_le_bytes(*name);
    for name in [b"avc3", b"avc4", b"hev1", b"dvhe", b"dvav"] {
        assert!(in_band(tag(name)), "{}", String::from_utf8_lossy(name));
    }
    for name in [b"avc1", b"hvc1", b"dvh1", b"dva1", b"av01", b"HEV1"] {
        assert!(!in_band(tag(name)), "{}", String::from_utf8_lossy(name));
    }
    assert!(!in_band(0));
}
