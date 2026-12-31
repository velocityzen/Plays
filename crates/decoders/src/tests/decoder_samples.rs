//! Files put in `ignore/`.

use super::*;
use crate::pool::Policy;
use crate::testing::{decoded, ignored, packets, setup};
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

/// FFmpeg's broadcast sample, MPEG-2 at 29.97 frames a second, its GOPs
/// open: each keyframe's next pictures refer to the one before it.
fn broadcast() -> Option<std::path::PathBuf> {
    ignored("subtitles/scte20.ts")
}

#[test]
fn where_the_gpu_declines_a_stream_whose_keyframes_never_close_off_those_before_it_goes_on_as_it_is()
 {
    let Some(path) = broadcast() else {
        return;
    };
    let (parameters, time_base, packets) = packets(&path);
    let setup = Setup {
        threads: Threads {
            in_software: 3,
            on_gpu: 1,
        },
        ..setup(&parameters, time_base)
    };
    let mut software = Decoder::open(&Pool::new(Policy::NONE), &parameters, false, setup).unwrap();
    let pts = |frames: Vec<frame::Video>| frames.iter().map(|f| f.pts()).collect::<Vec<_>>();
    let wanted = pts(decoded(&mut software, &packets, true));
    let mut decoder = Decoder::open(&Pool::new(Policy::NONE), &parameters, true, setup).unwrap();
    if decoder.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes MPEG-2 on a GPU",
        );
        return;
    }
    let frames = decoded(&mut decoder, &packets, true);
    if frames.iter().all(is_hardware_frame) {
        test_skipped::skip(
            test_skipped::Need::Fallback,
            "this GPU decodes MPEG-2, declining none of it",
        );
        return;
    }
    assert_eq!(pts(frames), wanted, "every frame, as in software");
    // SAFETY: reading the count of the decoder held.
    let threads = unsafe { (*decoder.as_ptr()).thread_count };
    assert_eq!(threads, 1, "never opened again");
}

/// FFmpeg's sample of 360° video, H.264 in 4:4:4 with one keyframe:
/// VideoToolbox takes it and then fails on each frame.
#[test]
fn a_real_stream_that_the_gpu_takes_and_fails_on_shows_every_frame() {
    for name in ["360/ffmpeg/spherical.mov", "360/ffmpeg/spherical.mkv"] {
        let Some(path) = ignored(name) else {
            return;
        };
        let (parameters, time_base, packets) = packets(&path);
        assert_eq!(packets.iter().filter(|packet| packet.is_key()).count(), 1);
        let setup = setup(&parameters, time_base);
        let decode = |on_gpu: bool| {
            let pool = Pool::new(Policy::NONE);
            let mut decoder = Decoder::open(&pool, &parameters, on_gpu, setup).unwrap();
            let frames = decoded(&mut decoder, &packets, true);
            frames.iter().map(|f| f.pts()).collect::<Vec<_>>()
        };
        let wanted = decode(false);
        assert_eq!(wanted.len(), 120, "{name}");
        assert_eq!(decode(true), wanted, "{name}");
    }
}
