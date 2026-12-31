use super::*;
use crate::Adjustments;

#[test]
fn re_encodes_video_whose_keyframes_are_too_far_apart_to_cut_it_at() {
    let mut server = server();
    // Its only keyframe is its first: copied, its six seconds would be one
    // segment, all of it held at once.
    let cast = cast(&mut server, "clip-one-key.mp4", hls(Segments::Ts));
    assert!(
        matches!(cast.plan().video, Some(VideoPlan::Encode { .. })),
        "{:?}",
        cast.plan().video
    );
    assert_eq!(cast.plan().describe(), "re-encoded to H.264");
    let playlist = get(&sibling(&cast.url(), "video.m3u8")).text();
    assert_eq!(segment_names(&playlist).len(), 6, "{playlist}");
    let (video, _) = fetch(&cast.url(), Segments::Ts, 3);
    assert!(video.keys[0], "it starts with a keyframe");
    assert_eq!(video.times.len(), 25);
    // Keyframes a second apart are cut at as they are.
    let near = self::cast(&mut server, "clip.mp4", hls(Segments::Ts));
    assert!(matches!(near.plan().video, Some(VideoPlan::Copy { .. })));
}

#[test]
fn re_encodes_video_on_the_hardware_encoder() {
    // Too big for the device, so it is made smaller.
    let profile = |kind| Profile {
        max_size: Some((80, 60)),
        ..hls(kind)
    };
    for kind in [Segments::Ts, Segments::Fmp4] {
        let mut server = server();
        let cast = cast(&mut server, "clip.mp4", profile(kind));
        assert!(matches!(
            cast.plan().video,
            Some(VideoPlan::Encode {
                encoder: "h264_videotoolbox",
                width: 80,
                height: 60,
                ..
            })
        ));
        let master = get(&cast.url()).text();
        assert!(
            master.contains("RESOLUTION=80x60") && master.contains("CODECS=\"avc1."),
            "{master}"
        );
        let mut frames = 0;
        let mut segments = Vec::new();
        for number in 0..2 {
            let (video, audio) = fetch(&cast.url(), kind, number);
            let audio = audio.expect("sound in every segment");
            let start = 10.0 + number as f64;
            assert_eq!((video.codec, video.width, video.height), (Id::H264, 80, 60));
            assert!(video.keys[0], "{kind:?} {number} starts with a keyframe");
            assert!(
                close(video.first(), start),
                "{kind:?} {number}: {}",
                video.first()
            );
            // The encoder hands frames back late; the sound in a segment is
            // still only what plays during it.
            assert_eq!(audio.codec, Id::AAC);
            assert!(
                audio
                    .times
                    .iter()
                    .all(|time| *time >= start - 0.03 && *time < start + 1.0),
                "{kind:?} {number}: sound at {:?}",
                audio.times
            );
            frames += video.times.len();
            segments.push((video, audio));
        }
        assert_eq!(frames, 50, "{kind:?}");
        // Made by a job starting there, the second segment is the same.
        let mut fresh = self::server();
        let middle = self::cast(&mut fresh, "clip.mp4", profile(kind));
        let (video, audio) = fetch(&middle.url(), kind, 1);
        assert_eq!(video.times, segments[1].0.times, "{kind:?}");
        let audio = audio.unwrap();
        assert_eq!(audio.times.first(), segments[1].1.times.first(), "{kind:?}");
    }
}

#[test]
fn re_encodes_video_whose_colors_ffmpeg_has_no_names_for() {
    let mut server = server();
    let profile = Profile {
        video: vec![VideoCodec::Hevc],
        max_bit_depth: 10,
        ..hls(Segments::Fmp4)
    };
    let cast = cast(&mut server, "clip-odd-colors.mkv", profile);
    assert!(
        matches!(
            cast.plan().video,
            Some(VideoPlan::Encode {
                to: VideoCodec::Hevc,
                ten_bit: true,
                hdr: None,
                ..
            })
        ),
        "{:?}",
        cast.plan()
    );
    let mut frames = 0;
    for number in 0..2 {
        let (video, _) = fetch(&cast.url(), Segments::Fmp4, number);
        assert_eq!(
            (video.codec, video.width, video.height),
            (Id::HEVC, 160, 120)
        );
        frames += video.times.len();
    }
    assert_eq!(frames, 50);
}

/// HDR10 cast to a device that isn't given HDR comes fitted to SDR: tagged
/// BT.709, its reference white shown nearly white, not as the dim grey
/// PQ's code for it is taken for BT.709's (143 of 235).
#[test]
fn fits_hdr_to_sdr_for_a_device_not_given_it() {
    let mut server = server();
    let cast = cast(&mut server, "clip-hdr10.mkv", hls(Segments::Ts));
    assert!(
        matches!(
            cast.plan().video,
            Some(VideoPlan::Encode {
                to: VideoCodec::H264,
                ten_bit: false,
                hdr: None,
                ..
            })
        ),
        "{:?}",
        cast.plan()
    );
    let frame = first_frame(&cast, Segments::Ts);
    assert_eq!(
        ffmpeg_safe::Tags::of_frame(&frame),
        crate::hdr::tests::sdr_tags()
    );
    let (data, stride) = ffmpeg_safe::plane(&frame, 0).unwrap();
    let luma = data[stride * 60 + 80];
    assert!(luma > 210, "{luma}");
}

#[test]
fn turns_and_mirrors_the_video_it_re_encodes() {
    let mut server = server();
    let mut adjusted = |adjustments| {
        let mut request = CastRequest::new(Source::File(fixture("clip.mp4")), Profile::default());
        request.adjustments = Some(adjustments);
        server.add(request, LOCALHOST).unwrap()
    };
    let frame = |cast: &crate::Cast| {
        let segment = get(&sibling(&cast.url(), "0.ts"));
        assert_eq!(segment.status, 200);
        decode(&segment.body, "ts").remove(0).1.remove(0)
    };
    // As it is, but re-encoded, to set the others against.
    let plain = adjusted(Adjustments::default());
    assert!(matches!(
        plain.plan().video,
        Some(VideoPlan::Encode {
            width: 160,
            height: 120,
            ..
        })
    ));
    let plain = frame(&plain);
    let turned = Adjustments {
        turns: 1,
        mirrored: true,
        ..Adjustments::default()
    };
    let cast = adjusted(turned);
    assert_eq!(cast.plan().adjustments, Some(turned));
    let (video, _) = fetch(&cast.url(), Segments::Ts, 0);
    assert_eq!((video.width, video.height), (120, 160));
    let shown = frame(&cast);
    // Each pixel where mirroring and a quarter turn take it: at (x, y) of
    // the 120 x 160 picture, (159 - y, 119 - x) of the 160 x 120 one.
    let apart = |taken: &dyn Fn(usize, usize) -> u8| {
        let total: f64 = (0..160)
            .flat_map(|y| (0..120).map(move |x| (x, y)))
            .map(|(x, y)| (f64::from(shown[y * 120 + x]) - f64::from(taken(x, y))).abs())
            .sum();
        total / (120.0 * 160.0)
    };
    let mirrored_turn = apart(&|x, y| plain[(119 - x) * 160 + (159 - y)]);
    let turn_only = apart(&|x, y| plain[(119 - x) * 160 + y]);
    assert!(mirrored_turn < 4.0, "{mirrored_turn}");
    assert!(
        turn_only > mirrored_turn * 3.0,
        "{turn_only} vs {mirrored_turn}"
    );

    // Cropped square, it's the middle of the picture, not all of it
    // squeezed in.
    let cast = adjusted(Adjustments {
        crop: Some(1.0),
        ..Adjustments::default()
    });
    let (video, _) = fetch(&cast.url(), Segments::Ts, 0);
    assert_eq!((video.width, video.height), (120, 120));
    let shown = frame(&cast);
    let apart = |taken: &dyn Fn(usize, usize) -> u8| {
        let total: f64 = (0..120)
            .flat_map(|y| (0..120).map(move |x| (x, y)))
            .map(|(x, y)| (f64::from(shown[y * 120 + x]) - f64::from(taken(x, y))).abs())
            .sum();
        total / (120.0 * 120.0)
    };
    let middle = apart(&|x, y| plain[y * 160 + x + 20]);
    let squeezed = apart(&|x, y| plain[y * 160 + x * 4 / 3]);
    assert!(middle < 4.0, "{middle}");
    assert!(squeezed > middle * 3.0, "{squeezed} vs {middle}");
}

/// Video goes as its file says to show it: turned by its display matrix,
/// re-encoded where it's copied into MPEG-TS, which has none, and at its
/// pixels' shape, re-encoded where a copy keeps it in neither.
#[test]
fn shows_video_as_its_file_says() {
    let mut server = server();
    let luma = |cast: &crate::Cast| {
        let segment = get(&sibling(&cast.url(), "0.ts"));
        assert_eq!(segment.status, 200);
        decode(&segment.body, "ts").remove(0).1.remove(0)
    };
    let encoded = |cast: &crate::Cast| match cast.plan().video {
        Some(VideoPlan::Encode { width, height, .. }) => Some((width, height)),
        _ => None,
    };
    // A phone's, a quarter turn counterclockwise, as a viewer turning it
    // would have it.
    let turned = cast(&mut server, "shapes/turned.mp4", hls(Segments::Ts));
    assert_eq!(encoded(&turned), Some((120, 160)));
    let (video, _) = fetch(&turned.url(), Segments::Ts, 0);
    assert_eq!((video.width, video.height), (120, 160));
    let mut request = CastRequest::new(Source::File(fixture("clip.mp4")), hls(Segments::Ts));
    request.adjustments = Some(Adjustments {
        turns: 3,
        ..Adjustments::default()
    });
    let asked = server.add(request, LOCALHOST).unwrap();
    let (shown, wanted) = (luma(&turned), luma(&asked));
    let apart = shown
        .iter()
        .zip(&wanted)
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / shown.len() as f64;
    assert!(apart < 2.0, "{apart}");
    // Fragmented MP4 keeps its display matrix.
    let kept = cast(&mut server, "shapes/turned.mp4", hls(Segments::Fmp4));
    assert_eq!(encoded(&kept), None);

    // Its coded pictures' shape, which a copy keeps, re-encoded wider.
    let wide = cast(&mut server, "shapes/wide.mp4", hls(Segments::Ts));
    assert_eq!(encoded(&wide), None);
    let mut request = CastRequest::new(Source::File(fixture("shapes/wide.mp4")), hls(Segments::Ts));
    request.adjustments = Some(Adjustments::default());
    let wide = server.add(request, LOCALHOST).unwrap();
    assert_eq!(encoded(&wide), Some((214, 120)));
    let (video, _) = fetch(&wide.url(), Segments::Ts, 0);
    assert_eq!((video.width, video.height), (214, 120));
    // Its container's alone, which a copy loses.
    let container = cast(&mut server, "shapes/wide.mkv", hls(Segments::Fmp4));
    assert_eq!(encoded(&container), Some((214, 120)));
}

/// Video of another shape than the screen of a device that stretches it
/// to fill that goes fitted to it, black either side of the picture.
#[test]
fn fits_video_to_a_screen_that_stretches_it() {
    let mut server = server();
    let frame = |cast: &crate::Cast| {
        let segment = get(&sibling(&cast.url(), "0.ts"));
        assert_eq!(segment.status, 200);
        decode(&segment.body, "ts").remove(0).1
    };
    let mut request = CastRequest::new(Source::File(fixture("clip.mp4")), hls(Segments::Ts));
    request.adjustments = Some(Adjustments::default());
    let plain = frame(&server.add(request, LOCALHOST).unwrap());
    let stretches = Profile {
        fills: Some(16.0 / 9.0),
        ..hls(Segments::Ts)
    };
    // 4:3, 160 × 120, in 214 × 120: 26 columns of black to its left, 28
    // to its right.
    let fitted = cast(&mut server, "clip.mp4", stretches);
    assert!(
        matches!(
            fitted.plan().video,
            Some(VideoPlan::Encode {
                width: 214,
                height: 120,
                fitted: Some([26, 0, 160, 120]),
                ..
            })
        ),
        "{:?}",
        fitted.plan().video
    );
    let (video, _) = fetch(&fitted.url(), Segments::Ts, 0);
    assert_eq!((video.width, video.height), (214, 120));
    let planes = frame(&fitted);
    let black = |plane: &[u8], width: usize, columns: &[std::ops::Range<usize>], code: u8| {
        plane.chunks(width).all(|row| {
            columns
                .iter()
                .flat_map(|columns| &row[columns.clone()])
                .all(|&sample| sample.abs_diff(code) <= 2)
        })
    };
    // Away from the picture's edges, which encoding blurs.
    assert!(black(&planes[0], 214, &[0..18, 194..214], 16), "luma");
    for chroma in &planes[1..] {
        assert!(black(chroma, 107, &[0..9, 97..107], 128), "chroma");
    }
    // The picture between, as it is.
    let total: f64 = (0..120)
        .flat_map(|y| (0..160).map(move |x| (x, y)))
        .map(|(x, y)| f64::from(planes[0][y * 214 + 26 + x].abs_diff(plain[0][y * 160 + x])))
        .sum();
    let apart = total / (160.0 * 120.0);
    assert!(apart < 4.0, "{apart}");
}

/// Bitmap subtitles drawn into video fitted to a screen go on its picture,
/// where they'd be on the picture alone.
#[test]
fn draws_subtitles_on_the_picture_fitted_to_a_screen() {
    let mut server = server();
    let stretches = Profile {
        fills: Some(16.0 / 9.0),
        ..hls(Segments::Ts)
    };
    let mut frames = |profile: &Profile, subtitles: bool| {
        let mut request =
            CastRequest::new(Source::File(fixture("clip-dvdsub.mkv")), profile.clone());
        request.subtitles = subtitles.then_some(SubtitleSource::Track(2));
        request.adjustments = Some(Adjustments::default());
        first_frames(&server.add(request, LOCALHOST).unwrap())
    };
    // The first cue's bar, low in the picture, halfway through it.
    let showing = |frames: &[(f64, Vec<Vec<u8>>)]| {
        frames
            .iter()
            .find(|(time, _)| time - 10.0 > 0.5)
            .map(|(_, planes)| planes[0].clone())
            .unwrap()
    };
    // The first and last columns it lights, on the rows it's on.
    let mut lit = |profile: &Profile, width: usize| {
        let with = showing(&frames(profile, true));
        let without = showing(&frames(profile, false));
        let columns: Vec<usize> = (0..width)
            .filter(|&x| {
                (96..112).any(|y| with[y * width + x].abs_diff(without[y * width + x]) > 40)
            })
            .collect();
        (columns[0], *columns.last().unwrap())
    };
    let (left, right) = lit(&hls(Segments::Ts), 160);
    let (fitted_left, fitted_right) = lit(&stretches, 214);
    assert!(
        fitted_left.abs_diff(left + 26) <= 2 && fitted_right.abs_diff(right + 26) <= 2,
        "{left}..{right} alone, {fitted_left}..{fitted_right} fitted"
    );
}

/// The video frames of `bytes`, read as a file, decoded: each one's time
/// and its planes, luma then chroma, row after row.
fn decode(bytes: &[u8], extension: &str) -> Vec<(f64, Vec<Vec<u8>>)> {
    let path = written(bytes, extension);
    let mut input = ffmpeg_safe::input_file(&path).expect("the output opens");
    let stream = input.streams().best(Type::Video).expect("video");
    let (index, time_base) = (stream.index(), f64::from(stream.time_base()));
    let mut decoder = ffmpeg::codec::context::Context::from_parameters(stream.parameters())
        .and_then(|context| context.decoder().video())
        .expect("a decoder");
    let mut frames = Vec::new();
    let mut take = |decoder: &mut ffmpeg::decoder::Video| {
        let mut frame = ffmpeg::frame::Video::empty();
        while decoder.receive_frame(&mut frame).is_ok() {
            assert_eq!(frame.format(), ffmpeg::format::Pixel::YUV420P);
            let planes = (0..3)
                .map(|plane| {
                    let width = frame.plane_width(plane) as usize;
                    let (data, stride) = ffmpeg_safe::plane(&frame, plane).unwrap();
                    data.chunks(stride)
                        .take(frame.plane_height(plane) as usize)
                        .flat_map(|row| row[..width].to_vec())
                        .collect()
                })
                .collect();
            let time = frame.timestamp().expect("a time") as f64 * time_base;
            frames.push((time, planes));
        }
    };
    for (stream, packet) in input.packets() {
        if stream.index() == index {
            decoder.send_packet(&packet).unwrap();
            take(&mut decoder);
        }
    }
    decoder.send_eof().unwrap();
    take(&mut decoder);
    drop(input);
    let _ = fs::remove_file(&path);
    frames
}

/// The frames of a cast's first two segments, with their times.
fn first_frames(cast: &crate::Cast) -> Vec<(f64, Vec<Vec<u8>>)> {
    (0..2)
        .flat_map(|number| {
            let segment = get(&sibling(&cast.url(), &format!("{number}.ts")));
            assert_eq!(segment.status, 200);
            decode(&segment.body, "ts")
        })
        .collect()
}

/// Drawn in later than their times, or slower, bitmap subtitles show that
/// much later: past the clip's end, not at all.
#[test]
fn draws_bitmap_subtitles_later_than_their_times() {
    let profile = Profile {
        max_size: Some((80, 60)),
        ..hls(Segments::Ts)
    };
    let mut server = server();
    let mut request = CastRequest::new(Source::File(fixture("clip-dvdsub.mkv")), profile.clone());
    request.subtitles = Some(SubtitleSource::Track(2));
    request.subtitle_delay = 5.0;
    let late = server.add(request.clone(), LOCALHOST).unwrap();
    assert_eq!(late.plan().subtitles, Some(SubtitleSource::Track(2)));
    // Their times multiplied by 20 instead.
    request.subtitle_delay = 0.0;
    request.subtitle_speed = 20.0;
    let slow = server.add(request, LOCALHOST).unwrap();
    let plain = dvd_cast(&mut server, profile, false);
    let (late, slow, plain) = (
        first_frames(&late),
        first_frames(&slow),
        first_frames(&plain),
    );
    assert_eq!(late.len(), plain.len());
    assert_eq!(slow.len(), plain.len());
    for ((time, with), (_, without)) in late.iter().chain(&slow).zip(plain.iter().cycle()) {
        let apart = with[0]
            .iter()
            .zip(&without[0])
            .map(|(with, without)| (f64::from(*with) - f64::from(*without)).abs())
            .sum::<f64>()
            / with[0].len() as f64;
        assert!(apart < 0.5, "at {time:.2}: {apart}");
    }
}

/// A file's bitmap subtitles are drawn in as the media's own are.
#[test]
fn draws_a_files_bitmap_subtitles_into_video_it_re_encodes() {
    use std::path::Path;

    let profile = Profile {
        max_size: Some((80, 60)),
        ..hls(Segments::Ts)
    };
    let ffmpeg = |args: &[&str], to: &Path| {
        let made = crate::testing::ffmpeg()
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(fixture("clip-dvdsub.mkv"))
            .args(args)
            .arg(to)
            .status()
            .expect("ffmpeg makes the test's Matroska");
        assert!(made.success());
    };
    // The fixture, starting two seconds in, and its DVD subtitles in a
    // file of their own, whose times count from its start.
    let media = written(b"", "mkv");
    ffmpeg(
        &["-map", "0", "-c", "copy", "-output_ts_offset", "2"],
        &media,
    );
    let path = written(b"", "mks");
    ffmpeg(&["-map", "0:2", "-c", "copy", "-f", "matroska"], &path);
    let bitmaps = SubtitleSource::Bitmaps {
        path: path.clone(),
        stream: 0,
        forced: false,
    };
    let mut server = server();
    let mut cast = |subtitles: Option<&SubtitleSource>| {
        let mut request = CastRequest::new(Source::File(media.clone()), profile.clone());
        request.subtitles = subtitles.cloned();
        server.add(request, LOCALHOST).unwrap()
    };
    let drawn = cast(Some(&bitmaps));
    assert_eq!(drawn.plan().subtitles, Some(bitmaps.clone()));
    assert_eq!(
        drawn.plan().describe(),
        "re-encoded to H.264, subtitles drawn in"
    );
    assert_eq!(drawn.drawn_subtitles(Some(&bitmaps)), Some(bitmaps.clone()));
    assert_eq!(drawn.webvtt_url(), None);
    // The media's own, to match.
    let own = cast(Some(&SubtitleSource::Track(2)));
    let plain = cast(None);
    assert_eq!(plain.drawn_subtitles(Some(&bitmaps)), Some(bitmaps));
    // Their forced events alone, of which they have none.
    let forced = SubtitleSource::Bitmaps {
        path: path.clone(),
        stream: 0,
        forced: true,
    };
    let forced = [cast(Some(&forced)), cast(Some(&SubtitleSource::Forced(2)))];

    let (drawn, own, plain) = (
        first_frames(&drawn),
        first_frames(&own),
        first_frames(&plain),
    );
    assert_eq!(drawn.len(), 50);
    assert!(drawn == own, "drawn as the media's own are");
    assert!(drawn != plain, "drawn in at all");
    for forced in &forced {
        assert_eq!(
            forced.plan().describe(),
            "re-encoded to H.264, subtitles drawn in"
        );
        assert_eq!(forced.webvtt_url(), None);
        assert!(first_frames(forced) == plain, "none forced");
    }
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&media);
}

/// Text subtitles drawn as the app draws them, in its default style; in
/// video copied otherwise too, if `always`.
fn text_drawing(cx: &gpui::TestAppContext, always: bool) -> crate::TextDrawing {
    crate::TextDrawing {
        typesetter: crate::layer::tests::typesetter(cx, "Helvetica"),
        style: subtitles::SubtitleStyle::default(),
        always,
    }
}

/// `file` cast to a device that takes it as `profile` says, with
/// `subtitles` drawn in as the app draws them, `delay` late.
fn text_cast(
    server: &mut Server,
    drawing: crate::TextDrawing,
    file: std::path::PathBuf,
    profile: &Profile,
    (subtitles, delay): (Option<&SubtitleSource>, f64),
) -> crate::Cast {
    let mut request = CastRequest::new(Source::File(file), profile.clone());
    request.subtitles = subtitles.cloned();
    request.text = Some(drawing);
    request.subtitle_delay = delay;
    server.add(request, LOCALHOST).unwrap()
}

/// Too big for it, so the clip is re-encoded, to 80x60.
fn too_small() -> Profile {
    Profile {
        max_size: Some((80, 60)),
        ..hls(Segments::Ts)
    }
}

/// The clip's subtitles beside it, as its own track 2 has them.
fn clip_srt() -> SubtitleSource {
    SubtitleSource::File {
        path: fixture("clip.srt"),
        stream: 0,
        encoding: None,
        class: None,
    }
}

/// How far apart two 80-wide pictures' luma are in `rows`, on average.
fn luma_apart(with: &[u8], without: &[u8], rows: std::ops::Range<usize>) -> f64 {
    let (with, without) = (
        &with[rows.start * 80..rows.end * 80],
        &without[rows.start * 80..rows.end * 80],
    );
    with.iter()
        .zip(without)
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / with.len() as f64
}

/// `frames`' pictures, whenever they're shown.
fn pictures(frames: &[(f64, Vec<Vec<u8>>)]) -> Vec<&Vec<Vec<u8>>> {
    frames.iter().map(|(_, planes)| planes).collect()
}

#[test]
fn draws_text_subtitles_into_video_it_re_encodes_as_the_app_draws_them() {
    let cx = gpui::TestAppContext::with_native_text();
    let mut server = server();
    let mut cast = |subtitles: Option<&SubtitleSource>| {
        let clip = fixture("clip-subs.mkv");
        text_cast(
            &mut server,
            text_drawing(&cx, false),
            clip,
            &too_small(),
            (subtitles, 0.0),
        )
    };
    let track = SubtitleSource::Track(2);
    let drawn = cast(Some(&track));
    assert_eq!(drawn.plan().subtitles, Some(track.clone()));
    assert_eq!(
        drawn.plan().describe(),
        "re-encoded to H.264, subtitles drawn in"
    );
    assert_eq!(drawn.webvtt_url(), None, "not beside it too");
    assert_eq!(drawn.drawn_subtitles(Some(&track)), Some(track.clone()));
    assert_eq!(drawn.drawn_subtitles(None), None);
    let (from_file, plain) = (cast(Some(&clip_srt())), cast(None));

    let (drawn, from_file, plain) = (
        first_frames(&drawn),
        first_frames(&from_file),
        first_frames(&plain),
    );
    assert_eq!(drawn.len(), 50);
    assert!(drawn == from_file, "a file's drawn as the media's own are");
    // The cues, "First" and "Second", small and low in the picture as the
    // app has them: luma there apart from the plain video's while one
    // shows, and above them as it is.
    let mut shown = 0;
    for ((time, with), (_, without)) in drawn.iter().zip(&plain) {
        let at = time - 10.0;
        if at < 0.19 {
            assert!(with == without, "at {at:.2}, before either cue");
        }
        if (0.21..0.99).contains(&at) || (1.21..1.89).contains(&at) {
            let low = luma_apart(&with[0], &without[0], 40..60);
            let high = luma_apart(&with[0], &without[0], 0..30);
            assert!(
                low > 0.25 && high < 0.05,
                "at {at:.2}: {low} low, {high} high"
            );
            shown += 1;
        }
    }
    assert!(shown >= 30, "{shown}");
    cx.quit();
}

/// Into video it copies, text subtitles are drawn in only if they're
/// always to be, re-encoding it for them; else they go beside it.
#[test]
fn draws_text_subtitles_into_video_it_would_copy_if_always() {
    let cx = gpui::TestAppContext::with_native_text();
    let mut server = server();
    let track = SubtitleSource::Track(2);
    let mut cast = |always| {
        let clip = fixture("clip-subs.mkv");
        let drawing = text_drawing(&cx, always);
        text_cast(
            &mut server,
            drawing,
            clip,
            &hls(Segments::Ts),
            (Some(&track), 0.0),
        )
    };
    let beside = cast(false);
    assert!(matches!(beside.plan().video, Some(VideoPlan::Copy { .. })));
    assert_eq!(beside.plan().subtitles, None);
    assert!(beside.webvtt_url().is_some());
    let always = cast(true);
    assert!(matches!(
        always.plan().video,
        Some(VideoPlan::Encode { .. })
    ));
    assert_eq!(always.plan().subtitles, Some(track.clone()));
    assert_eq!(always.webvtt_url(), None);
    cx.quit();
}

/// Drawn in, text subtitles show as late as they're delayed and slowed,
/// from the media's start however late it starts, and where a script
/// places them; bitmaps are drawn as bitmaps.
#[test]
fn draws_text_subtitles_in_when_and_where_theyre_to_show() {
    let cx = gpui::TestAppContext::with_native_text();
    let mut server = server();
    let cast = |server: &mut Server, file, subtitles: Option<&SubtitleSource>, delay| {
        text_cast(
            server,
            text_drawing(&cx, false),
            file,
            &too_small(),
            (subtitles, delay),
        )
    };
    let (clip, track) = (fixture("clip-subs.mkv"), SubtitleSource::Track(2));
    let drawn = first_frames(&cast(&mut server, clip.clone(), Some(&track), 0.0));
    let plain = first_frames(&cast(&mut server, clip.clone(), None, 0.0));
    // Later than their times: past the clip's end, not at all.
    let late = cast(&mut server, clip.clone(), Some(&track), 5.0);
    assert!(first_frames(&late) == plain, "past the end");
    // Their times multiplied by 20, past the clip's end too.
    let mut request = CastRequest::new(Source::File(clip.clone()), too_small());
    request.subtitles = Some(track.clone());
    request.text = Some(text_drawing(&cx, false));
    request.subtitle_speed = 20.0;
    let slow = server.add(request, LOCALHOST).unwrap();
    assert!(first_frames(&slow) == plain, "slowed past the end");
    let bitmaps = cast(&mut server, fixture("clip-dvdsub.mkv"), Some(&track), 0.0);
    assert!(
        first_frames(&bitmaps) == first_frames(&dvd_cast(&mut server, too_small(), true)),
        "as bitmaps"
    );

    let folder = std::env::temp_dir().join(format!("stream-server-drawn-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    // The clip starting two seconds in, a file's cues timed from there.
    let later = folder.join("later.mkv");
    let made = crate::testing::ffmpeg()
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(&clip)
        .args(["-map", "0", "-c", "copy", "-output_ts_offset", "2"])
        .arg(&later)
        .status()
        .expect("ffmpeg makes the test's Matroska");
    assert!(made.success());
    let later = first_frames(&cast(&mut server, later, Some(&clip_srt()), 0.0));
    assert!(pictures(&later) == pictures(&drawn), "from its start");

    // A script's line where it places it, at the top.
    let script = folder.join("top.ass");
    std::fs::write(
        &script,
        "[Script Info]\nScriptType: v4.00+\nPlayResX: 160\nPlayResY: 120\n\n\
         [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, Alignment\n\
         Style: Default,Helvetica,24,&H00FFFFFF,8\n\n\
         [Fonts]\nfontname: own.ttf\n<X>O\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Text\n\
         Dialogue: 0,0:00:00.00,0:00:02.00,Default,Top\n",
    )
    .unwrap();
    let script = SubtitleSource::File {
        path: script,
        stream: 0,
        encoding: None,
        class: None,
    };
    // The line's rows far apart from the plain video's; the rest of the
    // picture only by what the encoder makes of them.
    let top = first_frames(&cast(&mut server, clip, Some(&script), 0.0));
    for ((time, with), (_, without)) in top.iter().zip(&plain) {
        let at = time - 10.0;
        let low = luma_apart(&with[0], &without[0], 40..60);
        let high = luma_apart(&with[0], &without[0], 0..20);
        assert!(
            high > 2.0 && low < 0.2,
            "at {at:.2}: {low} low, {high} high"
        );
    }
    // The script's font went to what draws it.
    let fonts = cx.update(|cx| cx.text_system().clone());
    assert_eq!(fonts.add_fonts(vec![b"own".into()]).unwrap(), 0);
    cx.quit();
}

#[test]
fn draws_bitmap_subtitles_into_video_it_re_encodes() {
    // Too big for the device, so it is re-encoded.
    let profile = Profile {
        max_size: Some((80, 60)),
        ..hls(Segments::Ts)
    };
    let mut server = server();
    let drawn = dvd_cast(&mut server, profile.clone(), true);
    let plain = dvd_cast(&mut server, profile.clone(), false);
    assert_eq!(drawn.plan().subtitles, Some(SubtitleSource::Track(2)));
    assert_eq!(
        drawn.plan().describe(),
        "re-encoded to H.264, subtitles drawn in"
    );
    assert_eq!(plain.plan().subtitles, None);
    assert_eq!(drawn.webvtt_url(), None);
    assert_eq!(
        drawn.drawn_subtitles(Some(&SubtitleSource::Track(2))),
        Some(SubtitleSource::Track(2))
    );
    assert_eq!(
        plain.drawn_subtitles(Some(&SubtitleSource::Track(2))),
        Some(SubtitleSource::Track(2))
    );
    assert_eq!(drawn.drawn_subtitles(None), None);

    // Text subtitles go beside it, not drawn in.
    let mut text = CastRequest::new(Source::File(fixture("clip-subs.mkv")), profile);
    text.subtitles = Some(SubtitleSource::Track(2));
    let text = server.add(text, LOCALHOST).unwrap();
    assert!(matches!(text.plan().video, Some(VideoPlan::Encode { .. })));
    assert_eq!(text.plan().subtitles, None);
    assert_eq!(text.drawn_subtitles(Some(&SubtitleSource::Track(2))), None);
    assert!(text.webvtt_url().is_some());

    let (drawn, plain) = (first_frames(&drawn), first_frames(&plain));
    assert_eq!((drawn.len(), plain.len()), (50, 50));
    // Each cue's bar at 80x60: the first low in the picture, the second
    // high. White and black, it takes the color out of what is under it.
    let low = (20..60, 48..56);
    let high = (20..60, 4..12);
    let mut shown = 0;
    for ((time, with), (_, without)) in drawn.iter().zip(&plain) {
        let at = time - 10.0;
        let cue = if (0.19..0.99).contains(&at) {
            Some(&low)
        } else if (1.19..1.89).contains(&at) {
            Some(&high)
        } else {
            None
        };
        // How much each plane differs inside the bar, and away from it:
        // luma, then chroma at half the size.
        for (plane, shrink) in [(0, 1), (1, 2), (2, 2)] {
            let width = 80 / shrink;
            let (mut inside, mut outside) = (Vec::new(), Vec::new());
            for (index, (with, without)) in with[plane].iter().zip(&without[plane]).enumerate() {
                let (x, y) = (index % width, index / width);
                let difference = (f64::from(*with) - f64::from(*without)).abs();
                let near = |margin: usize| {
                    cue.is_some_and(|(across, down)| {
                        (across.start / shrink - margin..across.end / shrink + margin).contains(&x)
                            && (down.start / shrink - margin..down.end / shrink + margin)
                                .contains(&y)
                    })
                };
                if near(0) {
                    inside.push(difference);
                } else if !near(2) {
                    outside.push(difference);
                }
            }
            let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len().max(1) as f64;
            assert!(
                mean(&outside) < 1.5,
                "at {at:.2}, plane {plane} away from any bar: {}",
                mean(&outside)
            );
            if cue.is_some() {
                assert!(
                    mean(&inside) > if plane == 0 { 30.0 } else { 10.0 },
                    "at {at:.2}, plane {plane} in the bar: {}",
                    mean(&inside)
                );
            }
        }
        shown += usize::from(cue.is_some());
    }
    assert_eq!(shown, 20 + 18);
}
