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
