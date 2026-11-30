use super::*;
use crate::Adjustments;

#[test]
fn re_encodes_video_whose_keyframes_are_too_far_apart_to_cut_it_at() {
    let server = server();
    // Its only keyframe is its first: copied, its six seconds would be one
    // segment, all of it held at once.
    let cast = cast(&server, "clip-one-key.mp4", hls(Segments::Ts));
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
    let near = self::cast(&server, "clip.mp4", hls(Segments::Ts));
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
        let server = server();
        let cast = cast(&server, "clip.mp4", profile(kind));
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
        let fresh = self::server();
        let middle = self::cast(&fresh, "clip.mp4", profile(kind));
        let (video, audio) = fetch(&middle.url(), kind, 1);
        assert_eq!(video.times, segments[1].0.times, "{kind:?}");
        let audio = audio.unwrap();
        assert_eq!(audio.times.first(), segments[1].1.times.first(), "{kind:?}");
    }
}

#[test]
fn re_encodes_video_whose_colors_ffmpeg_has_no_names_for() {
    let server = server();
    let profile = Profile {
        video: vec![VideoCodec::Hevc],
        max_bit_depth: 10,
        ..hls(Segments::Fmp4)
    };
    let cast = cast(&server, "clip-odd-colors.mkv", profile);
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
    let server = server();
    let cast = cast(&server, "clip-hdr10.mkv", hls(Segments::Ts));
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
    let server = server();
    let adjusted = |adjustments| {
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
    let server = server();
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
    let turned = cast(&server, "shapes/turned.mp4", hls(Segments::Ts));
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
    let kept = cast(&server, "shapes/turned.mp4", hls(Segments::Fmp4));
    assert_eq!(encoded(&kept), None);

    // Its coded pictures' shape, which a copy keeps, re-encoded wider.
    let wide = cast(&server, "shapes/wide.mp4", hls(Segments::Ts));
    assert_eq!(encoded(&wide), None);
    let mut request = CastRequest::new(Source::File(fixture("shapes/wide.mp4")), hls(Segments::Ts));
    request.adjustments = Some(Adjustments::default());
    let wide = server.add(request, LOCALHOST).unwrap();
    assert_eq!(encoded(&wide), Some((214, 120)));
    let (video, _) = fetch(&wide.url(), Segments::Ts, 0);
    assert_eq!((video.width, video.height), (214, 120));
    // Its container's alone, which a copy loses.
    let container = cast(&server, "shapes/wide.mkv", hls(Segments::Fmp4));
    assert_eq!(encoded(&container), Some((214, 120)));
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

/// Drawn in later than their times, bitmap subtitles show that much
/// later: past the clip's end, not at all.
#[test]
fn draws_bitmap_subtitles_later_than_their_times() {
    let profile = Profile {
        max_size: Some((80, 60)),
        ..hls(Segments::Ts)
    };
    let server = server();
    let mut request = CastRequest::new(Source::File(fixture("clip-dvdsub.mkv")), profile.clone());
    request.subtitles = Some(SubtitleSource::Track(2));
    request.subtitle_delay = 5.0;
    let late = server.add(request, LOCALHOST).unwrap();
    assert_eq!(late.plan().subtitles, Some(SubtitleSource::Track(2)));
    let plain = dvd_cast(&server, profile, false);
    let (late, plain) = (first_frames(&late), first_frames(&plain));
    assert_eq!(late.len(), plain.len());
    for ((time, with), (_, without)) in late.iter().zip(&plain) {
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
        let made = std::process::Command::new("ffmpeg")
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
    let server = server();
    let cast = |subtitles: Option<&SubtitleSource>| {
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
    assert_eq!(drawn.draws(Some(&bitmaps)), Some(bitmaps.clone()));
    assert_eq!(drawn.webvtt_url(), None);
    // The media's own, to match.
    let own = cast(Some(&SubtitleSource::Track(2)));
    let plain = cast(None);
    assert_eq!(plain.draws(Some(&bitmaps)), Some(bitmaps));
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

#[test]
fn draws_bitmap_subtitles_into_video_it_re_encodes() {
    // Too big for the device, so it is re-encoded.
    let profile = Profile {
        max_size: Some((80, 60)),
        ..hls(Segments::Ts)
    };
    let server = server();
    let drawn = dvd_cast(&server, profile.clone(), true);
    let plain = dvd_cast(&server, profile.clone(), false);
    assert_eq!(drawn.plan().subtitles, Some(SubtitleSource::Track(2)));
    assert_eq!(
        drawn.plan().describe(),
        "re-encoded to H.264, subtitles drawn in"
    );
    assert_eq!(plain.plan().subtitles, None);
    assert_eq!(drawn.webvtt_url(), None);
    assert_eq!(
        drawn.draws(Some(&SubtitleSource::Track(2))),
        Some(SubtitleSource::Track(2))
    );
    assert_eq!(
        plain.draws(Some(&SubtitleSource::Track(2))),
        Some(SubtitleSource::Track(2))
    );
    assert_eq!(drawn.draws(None), None);

    // Text subtitles go beside it, not drawn in.
    let mut text = CastRequest::new(Source::File(fixture("clip-subs.mkv")), profile);
    text.subtitles = Some(SubtitleSource::Track(2));
    let text = server.add(text, LOCALHOST).unwrap();
    assert!(matches!(text.plan().video, Some(VideoPlan::Encode { .. })));
    assert_eq!(text.plan().subtitles, None);
    assert_eq!(text.draws(Some(&SubtitleSource::Track(2))), None);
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
