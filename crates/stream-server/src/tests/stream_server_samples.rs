//! Casts of samples put in `ignore/`.

use std::fs;

use ffmpeg_next::media::Type;

use filters::{Deblock, Filters};

use super::tests::*;
use super::*;

/// Dolby Vision repackaged for an Apple TV 4K keeps its signalling, as the
/// master playlist names it, PQ: profile 5 as `dvh1`, its base layer
/// showing nothing alone, and 8.1 as the HDR10 it's on, `hvc1`, with Dolby
/// Vision beside it, each with its configuration in the init segment, its
/// parameter sets there too where the file has them in its samples alone,
/// and every sample's RPU. For one that doesn't show 8, 8.1 goes as HDR10
/// alone, with no configuration. Six-second segments, as these samples'
/// keyframes are up to ten seconds apart.
#[test]
fn repackages_dolby_vision_as_it_is_for_a_device_that_shows_its_profile() {
    use crate::Hdr;
    let server = Server::segmented(LOCALHOST, 6.0);
    let apple_tv = |profiles: &[u8]| Profile {
        video: vec![VideoCodec::H264, VideoCodec::Hevc],
        max_size: Some(crate::UHD),
        max_bit_depth: 10,
        hdr: vec![Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision],
        dolby_vision: Some(profiles.to_vec()),
        ..hls(Segments::Fmp4)
    };
    let p5 = "Mystery Box Dolby Vision Profile 5.mp4";
    let p8 = "DV8_TEST.mp4";
    for (name, shows, tag, named, profile) in [
        (p5, &[5, 8][..], *b"dvh1", "CODECS=\"dvh1.05.09,", Some(5)),
        (
            p8,
            &[5, 8],
            *b"hvc1",
            "SUPPLEMENTAL-CODECS=\"dvh1.08.06/db1p\"",
            Some(8),
        ),
        (p8, &[5], *b"hvc1", "CODECS=\"hvc1.", None),
    ] {
        let Some(path) = ignored(name) else {
            continue;
        };
        let cast = server
            .add(
                CastRequest::new(Source::File(path), apple_tv(shows)),
                LOCALHOST,
            )
            .expect("it casts");
        let kept = profile.is_some();
        assert!(
            matches!(cast.plan().video, Some(VideoPlan::Copy { dolby_vision, .. }) if dolby_vision == kept),
            "{name}: {:?}",
            cast.plan().video
        );
        let master = get(&cast.url()).text();
        assert!(master.contains(named), "{name}: {master}");
        assert_eq!(master.contains("SUPPLEMENTAL-CODECS"), kept && name == p8);
        assert!(master.contains(",VIDEO-RANGE=PQ,"), "{name}: {master}");

        // The init segment is written with the first.
        let first = get(&sibling(&cast.url(), "0.m4s")).body;
        let mut bytes = get(&sibling(&cast.url(), "init.mp4")).body;
        bytes.extend(first);
        let written = written(&bytes, "mp4");
        let mut input = ffmpeg_safe::input_file(&written).expect("the segment opens");
        let stream = input.streams().best(Type::Video).expect("video");
        let index = stream.index();
        let parameters = stream.parameters();
        // SAFETY: the parameters belong to an open stream.
        let read_tag = unsafe { (*parameters.as_ptr()).codec_tag };
        assert_eq!(read_tag.to_le_bytes(), tag, "{name}");
        // Its parameter sets in the record, as the tag says, not only in
        // the samples as the file has them.
        let record = ffmpeg_safe::extradata(&parameters);
        assert!(!crate::hvcc::lacks_parameter_sets(record), "{name}");
        assert_eq!(
            ffmpeg_safe::DolbyVision::of(&parameters).map(|dv| dv.profile),
            profile,
            "{name}"
        );
        let samples: Vec<bool> = input
            .packets()
            .filter(|(stream, _)| stream.index() == index)
            .map(|(_, packet)| packet.data().is_some_and(carries_rpu))
            .collect();
        drop(input);
        let _ = fs::remove_file(&written);
        assert!(
            !samples.is_empty() && samples.iter().all(|&rpu| rpu),
            "{name}"
        );
    }
}

/// Whether an HEVC sample, each of its NAL units after a four-byte length,
/// has Dolby Vision's RPU: NAL unit type 62.
fn carries_rpu(sample: &[u8]) -> bool {
    let mut rest = sample;
    while rest.len() > 4 {
        let length = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
        if (rest[4] >> 1) & 0x3f == 62 {
            return true;
        }
        rest = rest.get(4 + length..).unwrap_or_default();
    }
    false
}

/// A cast of FFmpeg's broadcast sample, MPEG-2 at 29.97 frames a second,
/// top field first, its frames filtered as `filters` say, to a device
/// `profile` describes; None where the sample isn't there or nothing
/// here encodes H.264.
fn broadcast_cast(server: &Server, filters: Filters, profile: Profile) -> Option<crate::Cast> {
    let path = ignored("subtitles/scte20.ts")?;
    if !crate::testing::encodes_here(VideoCodec::H264, false) {
        return None;
    }
    let mut request = CastRequest::new(Source::File(path), profile);
    request.filters = filters;
    Some(server.add(request, LOCALHOST).unwrap())
}

/// A frame of the broadcast sample, in seconds.
const BROADCAST_FRAME: f64 = 1001.0 / 30_000.0;

/// How many segments `cast`'s video playlist lists.
fn segments_of(cast: &crate::Cast) -> usize {
    let playlist = get(&sibling(&cast.url(), "video.m3u8")).text();
    (playlist.lines())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .count()
}

/// When the frames of `cast`'s segment `number` show, in turn.
fn frames_in(cast: &crate::Cast, number: usize) -> Vec<f64> {
    let (video, _) = fetch(&cast.url(), Segments::Ts, number);
    let mut times = video.times;
    times.sort_by(f64::total_cmp);
    times
}

/// A device asking for the broadcast sample's last segments first, from
/// the last back, gets the frames it gets asking in turn. A job from one
/// seeks into the MPEG-TS, which FFmpeg does by its packets' times alone,
/// and decodes from the picture's keyframe before the segment.
#[test]
fn broadcast_video_asked_for_from_its_last_segment_back_holds_the_frames_it_does_in_turn() {
    let server = server();
    let Some(in_turn) = broadcast_cast(&server, Filters::default(), hls(Segments::Ts)) else {
        return;
    };
    let segments = segments_of(&in_turn);
    assert!(segments >= 6, "{segments} segments");
    let wanted: Vec<_> = (0..segments).map(|n| frames_in(&in_turn, n)).collect();
    let backward = broadcast_cast(&server, Filters::default(), hls(Segments::Ts)).unwrap();
    for number in (segments - 3..segments).rev() {
        let got = frames_in(&backward, number);
        let wanted = &wanted[number];
        assert!(
            got.len() == wanted.len()
                && (got.iter().zip(wanted)).all(|(got, wanted)| (got - wanted).abs() < 0.001),
            "segment {number}: {got:?}, not {wanted:?}"
        );
    }
}

/// How many frames apart the frames of `cast`'s first segment are.
fn frame_steps(cast: &crate::Cast) -> Vec<f64> {
    let (video, _) = fetch(&cast.url(), Segments::Ts, 0);
    let mut times = video.times;
    times.sort_by(f64::total_cmp);
    let steps: Vec<f64> = times
        .windows(2)
        .map(|two| (two[1] - two[0]) / BROADCAST_FRAME)
        .collect();
    assert!(steps.len() > 10, "{steps:?}");
    steps
}

fn all_near(steps: &[f64], of: f64) -> bool {
    steps.iter().all(|step| (step - of).abs() < 0.01)
}

const DEINTERLACED: Filters = Filters {
    deinterlace: true,
    deblock: Deblock::Off,
};

/// Interlaced broadcast video a cast re-encodes, deinterlaced, goes a
/// frame each field: twice the frames, half a frame apart, the last
/// frame's second field too, as the master playlist says; deblocked
/// alone, a frame each frame, as it goes asked for nothing.
#[test]
fn sends_interlaced_video_it_re_encodes_deinterlaced_a_frame_each_field() {
    let server = server();
    let Some(plain) = broadcast_cast(&server, Filters::default(), hls(Segments::Ts)) else {
        return;
    };
    // The time of the last frame, each segment fetched in turn.
    let last_time = |cast: &crate::Cast| {
        let playlist = get(&sibling(&cast.url(), "video.m3u8")).text();
        let segments = playlist
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .count();
        let mut last = f64::MIN;
        for number in 0..segments {
            let (video, _) = fetch(&cast.url(), Segments::Ts, number);
            last = video.times.into_iter().fold(last, f64::max);
        }
        last
    };
    let frame_rate = |cast: &crate::Cast| {
        let master = get(&cast.url()).text();
        let at = master.find("FRAME-RATE=").expect("a frame rate") + "FRAME-RATE=".len();
        master[at..at + 6].to_owned()
    };
    let bit_rate = |cast: &crate::Cast| match cast.plan().video {
        Some(VideoPlan::Encode { bit_rate, .. }) => bit_rate,
        _ => panic!("re-encoded"),
    };
    assert!(matches!(plain.plan().video, Some(VideoPlan::Encode { .. })));
    let frames = frame_steps(&plain);
    assert!(all_near(&frames, 1.0), "a frame each frame: {frames:?}");
    assert_eq!(frame_rate(&plain), "29.970");

    let fields = broadcast_cast(&server, DEINTERLACED, hls(Segments::Ts)).unwrap();
    assert_eq!(fields.plan().filters, DEINTERLACED);
    assert!(fields.plan().describe().contains(", deinterlaced"));
    let halves = frame_steps(&fields);
    assert!(all_near(&halves, 0.5), "a frame each field: {halves:?}");
    assert!(
        halves.len().abs_diff(frames.len() * 2) <= 2,
        "{} fields for {} frames",
        halves.len(),
        frames.len()
    );
    assert_eq!(frame_rate(&fields), "59.940");
    assert!(bit_rate(&fields) > bit_rate(&plain), "for twice the frames");
    let to_end = last_time(&fields) - last_time(&plain);
    assert!((to_end - BROADCAST_FRAME / 2.0).abs() < 1e-3, "{to_end}");

    let deblocked = Filters {
        deinterlace: false,
        deblock: Deblock::Strong,
    };
    let cast = broadcast_cast(&server, deblocked, hls(Segments::Ts)).unwrap();
    assert_eq!(cast.plan().filters, deblocked);
    assert!(cast.plan().describe().ends_with(", deblocked"));
    let frames = frame_steps(&cast);
    assert!(all_near(&frames, 1.0), "a frame each frame: {frames:?}");
}

/// Video deinterlaced is named in the master playlist as the encoder's
/// parameter sets name it, at the rate it's encoded at. Copied, it goes as
/// it is, whatever's asked, asking never having it re-encoded.
#[test]
fn names_deinterlaced_video_as_encoded_and_sends_video_copied_as_it_is() {
    let server = server();
    let Some(fmp4) = broadcast_cast(&server, DEINTERLACED, hls(Segments::Fmp4)) else {
        return;
    };
    let master = get(&fmp4.url()).text();
    let init = get(&sibling(&fmp4.url(), "init.mp4"));
    assert_eq!(init.status, 200);
    let written = written(&init.body, "mp4");
    let input = ffmpeg_safe::input_file(&written).expect("the init segment opens");
    let stream = input.streams().best(Type::Video).expect("video");
    let named = crate::playlist::video_codec(&stream.parameters()).expect("a codec");
    drop(input);
    let _ = fs::remove_file(&written);
    assert!(
        master.contains(&format!("CODECS=\"{named}")),
        "{named}: {master}"
    );

    // A device that plays MPEG-2 gets it as it is.
    let mpeg2 = Profile {
        video: vec![VideoCodec::H264, VideoCodec::Mpeg2],
        ..hls(Segments::Ts)
    };
    let both = Filters {
        deinterlace: true,
        deblock: Deblock::Light,
    };
    let copied = broadcast_cast(&server, both, mpeg2).unwrap();
    assert!(matches!(copied.plan().video, Some(VideoPlan::Copy { .. })));
    assert_eq!(copied.plan().filters, Filters::default());
    let frames = frame_steps(&copied);
    assert!(all_near(&frames, 1.0), "as it is: {frames:?}");
}
