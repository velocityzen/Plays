//! Casts of samples put in `ignore/`.

use std::fs;

use ffmpeg_next::media::Type;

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
    let server = Server::start_with(LOCALHOST, 6.0).expect("the server starts");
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
