use ffmpeg::{Packet, frame};
use ffmpeg_next as ffmpeg;

use super::*;
use crate::open::open;
use crate::pool::Policy;
use crate::testing::{
    av1_clip, clip, decoded, garbled, media, open_gop_clip, packets, prores_clip, refused, setup,
    without_its_gpu,
};

/// A decoder of the stream of `parameters` from `pool`, on the GPU where
/// it can, its packets' times in `time_base`.
fn decoder(pool: &Arc<Pool>, parameters: &codec::Parameters, time_base: Rational) -> Decoder {
    Decoder::open(pool, parameters, true, setup(parameters, time_base)).unwrap()
}

#[test]
fn on_the_gpu_it_gives_each_frame_in_memory_as_software_does() {
    let (parameters, time_base, packets) = packets(&clip());
    let mut decoder = decoder(&Pool::new(Policy::NONE), &parameters, time_base);
    if decoder.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    let frames = decoded(&mut decoder, &packets, true);
    assert!(frames.iter().all(|frame| !is_hardware_frame(frame)));
    assert!(
        frames
            .iter()
            .all(|frame| (frame.width(), frame.height()) == (160, 120))
    );
    let opening = Opening {
        devices: None,
        threads: &|_| 2,
        set_up: &|_| {},
    };
    let (mut software, _) = open(&parameters, opening).unwrap();
    let mut times = Vec::new();
    let mut frame = frame::Video::empty();
    for packet in packets.iter() {
        software.send_packet(packet).unwrap();
        while software.receive_frame(&mut frame).is_ok() {
            times.push(frame.pts());
        }
    }
    software.send_eof().unwrap();
    while software.receive_frame(&mut frame).is_ok() {
        times.push(frame.pts());
    }
    assert_eq!(
        frames.iter().map(|frame| frame.pts()).collect::<Vec<_>>(),
        times
    );
    assert_eq!(times.len(), 50);
}

#[test]
fn its_decoder_goes_back_to_the_pool_and_on_from_a_keyframe_that_starts_afresh() {
    let pool = &Pool::new(Policy::POOLED);
    let (parameters, time_base, packets) = packets(&clip());
    let mut first = decoder(pool, &parameters, time_base);
    if first.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    let frames = decoded(&mut first, &packets, false).len();
    if refused(&first) {
        return;
    }
    assert_eq!(frames, 48);
    drop(first);
    assert_eq!(pool.counts(), (0, 1));
    let mut again = decoder(pool, &parameters, time_base);
    let frames = decoded(&mut again, &packets, true).len();
    if refused(&again) {
        return;
    }
    assert_eq!(frames, 50);
    let stats = pool.stats();
    assert_eq!((stats.opened, stats.reused), (1, 1), "not opened anew");
}

#[test]
fn one_the_pool_kept_is_opened_anew_where_decoding_starts_at_a_keyframe_that_doesnt() {
    let (parameters, time_base, packets) = packets(&open_gop_clip());
    let second = packets.iter().skip(1).position(Packet::is_key).unwrap() + 1;
    let keyframes = Keyframes::of(&parameters).unwrap();
    assert!(!keyframes.starts_afresh(packets[second].data().unwrap()));
    let from_second = &packets[second..];
    let pooled = &Pool::new(Policy::POOLED);
    let mut first = decoder(pooled, &parameters, time_base);
    if first.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    decoded(&mut first, &packets, true);
    if refused(&first) {
        return;
    }
    drop(first);
    let mut again = decoder(pooled, &parameters, time_base);
    let frames = decoded(&mut again, from_second, true).len();
    if refused(&again) {
        return;
    }
    let stats = pooled.stats();
    assert_eq!((stats.opened, stats.reused), (2, 1), "opened anew");
    assert!(again.hardware().is_some(), "on the GPU still");
    // As one fresh from the pool shows them.
    let mut fresh = decoder(&Pool::new(Policy::NONE), &parameters, time_base);
    let want = decoded(&mut fresh, from_second, true).len();
    if refused(&fresh) {
        return;
    }
    assert_eq!(frames, want);
}

#[test]
fn on_the_gpu_from_an_open_gops_keyframe_it_decodes_the_frames_software_does_and_stays_there() {
    let (parameters, time_base, packets) = packets(&open_gop_clip());
    // The keyframe a picture shown before it follows.
    let from = (1..packets.len() - 1)
        .find(|&at| packets[at].is_key() && packets[at + 1].pts() < packets[at].pts())
        .unwrap();
    let mut on_gpu = decoder(&Pool::new(Policy::NONE), &parameters, time_base);
    if on_gpu.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    let times = |frames: Vec<frame::Video>| frames.iter().map(|f| f.pts()).collect::<Vec<_>>();
    let frames = times(decoded(&mut on_gpu, &packets[from..], true));
    if refused(&on_gpu) {
        return;
    }
    let setup = setup(&parameters, time_base);
    let mut software = Decoder::open(&Pool::new(Policy::NONE), &parameters, false, setup).unwrap();
    let want = times(decoded(&mut software, &packets[from..], true));
    assert_eq!(frames, want);
    assert!(
        want.iter().all(|&time| time >= packets[from].pts()),
        "none before it"
    );
    assert!(on_gpu.hardware().is_some(), "on the GPU still");
}

#[test]
fn one_that_only_decodes_on_a_gpu_it_lacks_goes_to_software_at_its_first_error_every_frame_decoded()
{
    let (parameters, time_base, packets) = packets(&av1_clip());
    let mut decoder = without_its_gpu(&parameters, time_base, true);
    let frames = decoded(&mut decoder, &packets, true);
    assert_eq!(frames.len(), packets.len(), "the first too, in software");
    assert_eq!(decoder.hardware(), None);
    assert_eq!(decoder.codec().unwrap().name(), "libdav1d");
}

#[test]
fn one_that_decodes_in_software_too_gets_a_few_tries_on_a_gpu_it_lacks() {
    let (parameters, time_base, packets) = packets(&av1_clip());
    let mut decoder = without_its_gpu(&parameters, time_base, false);
    assert!(!decoder.refused(), "before it decodes");
    let tries = decoded(&mut decoder, &packets[..2], false);
    assert!(tries.is_empty());
    assert!(decoder.hardware().is_some(), "not given up yet");
    assert!(decoder.refused(), "the GPU failed on it");
    assert!(
        (1..ERROR_LIMIT).contains(&decoder.errors),
        "{}",
        decoder.errors
    );
    // Given up past them, it starts in software with the first packet.
    let after = decoded(&mut decoder, &packets[2..], true);
    assert_eq!(decoder.hardware(), None);
    assert_eq!(times(&after), times_in_software(&packets));
}

/// The times of `frames`.
fn times(frames: &[frame::Video]) -> Vec<Option<i64>> {
    frames.iter().map(|frame| frame.pts()).collect()
}

/// The times of the frames that software makes of `packets`, of the AV1
/// clip.
fn times_in_software(packets: &[Packet]) -> Vec<Option<i64>> {
    let (parameters, time_base, _) = crate::testing::packets(&av1_clip());
    let setup = setup(&parameters, time_base);
    let mut software = Decoder::open(&Pool::new(Policy::NONE), &parameters, false, setup).unwrap();
    times(&decoded(&mut software, packets, true))
}

/// The packets of the AV1 clip up to its second keyframe, and those from it
/// on.
fn two_runs(packets: &[Packet]) -> (&[Packet], &[Packet]) {
    packets.split_at(packets.iter().skip(1).position(Packet::is_key).unwrap() + 1)
}

#[test]
fn a_stream_with_one_keyframe_that_the_gpu_fails_on_shows_every_frame() {
    let (parameters, time_base, packets) = packets(&av1_clip());
    let (run, _) = two_runs(&packets);
    assert!(run.len() > ERROR_LIMIT as usize);
    let mut decoder = without_its_gpu(&parameters, time_base, false);
    let frames = decoded(&mut decoder, run, true);
    assert_eq!(decoder.hardware(), None);
    assert_eq!(frames.len(), run.len());
    assert_eq!(times(&frames), times_in_software(run));
}

#[test]
fn a_stream_too_short_for_all_tries_on_the_gpu_shows_every_frame_at_its_end() {
    let (parameters, time_base, packets) = packets(&av1_clip());
    for count in [1, 3] {
        let mut decoder = without_its_gpu(&parameters, time_base, false);
        assert!(decoded(&mut decoder, &packets[..count], false).is_empty());
        assert!(decoder.hardware().is_some(), "not given up yet");
        assert_eq!(decoded(&mut decoder, &[], true).len(), count);
        assert_eq!(decoder.hardware(), None);
    }
}

#[test]
fn after_a_seek_software_starts_with_the_keyframe_that_the_seek_went_to() {
    let (parameters, time_base, packets) = packets(&av1_clip());
    let (before, after) = two_runs(&packets);
    let mut decoder = without_its_gpu(&parameters, time_base, false);
    assert!(decoded(&mut decoder, &before[..2], false).is_empty());
    decoder.reset();
    let frames = decoded(&mut decoder, after, true);
    assert_eq!(decoder.hardware(), None);
    assert_eq!(times(&frames), times_in_software(after), "none from before");
}

#[test]
fn a_keyframe_among_the_errors_is_where_software_starts() {
    let (parameters, time_base, packets) = packets(&av1_clip());
    let (before, after) = two_runs(&packets);
    let mut decoder = without_its_gpu(&parameters, time_base, false);
    // No keyframe to start with: nothing here can be shown.
    let lost = &before[before.len() - 3..];
    assert!(decoded(&mut decoder, lost, false).is_empty());
    let frames = decoded(&mut decoder, after, true);
    assert_eq!(decoder.hardware(), None);
    assert_eq!(times(&frames), times_in_software(after));
}

#[test]
fn packets_are_kept_only_until_the_gpu_gives_a_frame_and_never_many() {
    let (parameters, time_base, packets) = packets(&clip());
    let mut decoder = decoder(&Pool::new(Policy::NONE), &parameters, time_base);
    if decoder.hardware().is_some() {
        assert!(!decoded(&mut decoder, &packets[..20], false).is_empty());
        if !refused(&decoder) {
            assert!(decoder.unshown.is_none(), "a frame came out");
            assert!(decoder.hardware().is_some(), "on the GPU still");
        }
    }
    // One that gives neither a frame nor an error.
    let (parameters, time_base, packets) = crate::testing::packets(&av1_clip());
    let mut silent = without_its_gpu(&parameters, time_base, false);
    let mut most = 0;
    for packet in packets.iter().cycle().take(KEPT_LIMIT + 1) {
        silent.keep(packet, most == 0);
        most = most.max(silent.unshown.as_ref().map_or(0, Vec::len));
    }
    assert_eq!(most, KEPT_LIMIT);
    assert!(silent.unshown.is_none(), "let go past the limit");
    // In software there is no other decoder to keep them for.
    assert!(silent.give_up_gpu());
    silent.keep(&packets[0], true);
    assert!(silent.unshown.is_none());
}

#[test]
fn opened_again_or_in_software_it_decodes_on_the_threads_its_setup_gives() {
    let (parameters, time_base, _) = packets(&clip());
    let threads = Threads {
        in_software: 3,
        on_gpu: 1,
    };
    let setup = Setup {
        threads,
        ..setup(&parameters, time_base)
    };
    let count = |decoder: &Decoder| {
        // SAFETY: reading the count of the decoder held.
        unsafe { (*decoder.as_ptr()).thread_count }
    };
    let mut software = Decoder::open(&Pool::new(Policy::NONE), &parameters, false, setup).unwrap();
    assert_eq!(count(&software), 3);
    software.reopen();
    assert_eq!((software.hardware(), count(&software)), (None, 3));
    let mut decoder = Decoder::open(&Pool::new(Policy::NONE), &parameters, true, setup).unwrap();
    if decoder.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    assert_eq!(count(&decoder), 1);
    decoder.reopen();
    assert!(decoder.hardware().is_some(), "on the GPU still");
    assert_eq!(count(&decoder), 1);
    assert!(decoder.give_up_gpu());
    assert_eq!((decoder.hardware(), count(&decoder)), (None, 3));
    assert!(!decoder.give_up_gpu(), "in software already");
}

#[test]
fn one_that_only_decodes_on_the_gpu_is_given_up_at_its_first_error_for_software() {
    let pool = &Pool::new(Policy::POOLED);
    let (parameters, time_base, packets) = packets(&av1_clip());
    let mut decoder = decoder(pool, &parameters, time_base);
    if !decoder.hardware().is_some_and(|hardware| hardware.only) {
        test_skipped::skip(test_skipped::Need::Gpu, "nothing here decodes AV1 on a GPU");
        return;
    }
    let second = packets.iter().skip(1).position(Packet::is_key).unwrap() + 1;
    let before = decoded(&mut decoder, &packets[..second - 1], false).len();
    assert!(before > 0);
    decoded(&mut decoder, &[garbled(&packets[second - 1])], false);
    assert_eq!(decoder.hardware(), None, "given up at once");
    let after = decoded(&mut decoder, &packets[second..], true);
    assert_eq!(
        after.len(),
        packets.len() - second,
        "from the next keyframe"
    );
    assert!(after.iter().all(|frame| !is_hardware_frame(frame)));
    drop(decoder);
    pool.drain();
    assert_eq!(pool.counts(), (0, 0), "the one that failed isn't kept");
}

#[test]
fn on_the_gpu_one_that_keeps_failing_goes_on_in_software_from_the_next_keyframe() {
    let (parameters, time_base, packets) = packets(&open_gop_clip());
    let mut decoder = decoder(&Pool::new(Policy::NONE), &parameters, time_base);
    if decoder.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    let second = packets.iter().skip(1).position(Packet::is_key).unwrap() + 1;
    let limit = ERROR_LIMIT as usize;
    let garbage: Vec<_> = packets[second - limit..second]
        .iter()
        .map(garbled)
        .collect();
    decoded(&mut decoder, &packets[..second - limit], false);
    // Before the packets it fails on.
    if refused(&decoder) {
        return;
    }
    decoded(&mut decoder, &garbage[..limit - 1], false);
    assert!(decoder.hardware().is_some(), "a few errors aside");
    decoded(&mut decoder, &garbage[limit - 1..], false);
    assert_eq!(decoder.hardware(), None, "given up past them");
    let after = decoded(&mut decoder, &packets[second..], true);
    assert!(after.len() >= packets.len() - second - 2, "{}", after.len());
    assert!(after.iter().all(|frame| !is_hardware_frame(frame)));
}

/// Six frames of H.264 8192 pixels wide, a keyframe every third, an IDR,
/// the frame before each held back to show after a B-frame: wider than
/// VideoToolbox decodes.
fn too_wide_clip() -> std::path::PathBuf {
    media(
        "clip-too-wide-h264.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=8192x128:rate=25:duration=0.24",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "3",
            "-bf",
            "2",
            "-pix_fmt",
            "yuv420p",
        ],
    )
}

#[test]
fn where_the_gpu_declines_a_stream_it_says_its_in_software_and_goes_on_there_on_its_threads() {
    let (parameters, time_base, packets) = packets(&too_wide_clip());
    let setup = Setup {
        threads: Threads {
            in_software: 3,
            on_gpu: 1,
        },
        ..setup(&parameters, time_base)
    };
    let mut decoder = Decoder::open(&Pool::new(Policy::POOLED), &parameters, true, setup).unwrap();
    if decoder.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    let mut frame = frame::Video::empty();
    let (mut on_gpu, mut shown) = (Vec::new(), Vec::new());
    for packet in &packets {
        decoder.send(packet);
        while decoder.receive(&mut frame) {
            on_gpu.push(is_hardware_frame(&frame));
            shown.push(frame.pts());
            assert_eq!(decoder.hardware().is_some(), on_gpu[on_gpu.len() - 1]);
        }
    }
    decoder.send_eof();
    while decoder.receive(&mut frame) {
        on_gpu.push(is_hardware_frame(&frame));
        shown.push(frame.pts());
    }
    let mut times: Vec<_> = packets.iter().map(Packet::pts).collect();
    times.sort_unstable();
    assert_eq!(shown, times, "every frame, in turn: the one held too");
    if on_gpu.iter().all(|&gpu| gpu) {
        test_skipped::skip(
            test_skipped::Need::Fallback,
            "this GPU decodes H.264 8192 pixels wide, declining none of it",
        );
        return;
    }
    assert!(!on_gpu[0], "declined from the first");
    assert!(decoder.refused(), "the GPU declined it");
    // SAFETY: reading the count of the decoder held.
    let threads = unsafe { (*decoder.as_ptr()).thread_count };
    assert_eq!(threads, 3, "opened again in software at the next keyframe");
}

#[test]
fn opened_again_mid_gop_it_goes_on_from_the_next_keyframe_as_a_fresh_one_on_the_gpu_still() {
    let (parameters, time_base, packets) = packets(&open_gop_clip());
    let next = packets.iter().skip(10).position(Packet::is_key).unwrap() + 10;
    let pts = |frames: Vec<frame::Video>| frames.iter().map(|f| f.pts()).collect::<Vec<_>>();
    for hardware in [false, true] {
        let open = || {
            Decoder::open(
                &Pool::new(Policy::NONE),
                &parameters,
                hardware,
                setup(&parameters, time_base),
            )
        };
        let mut decoder = open().unwrap();
        if hardware && decoder.hardware().is_none() {
            test_skipped::skip(
                test_skipped::Need::Gpu,
                "nothing here decodes H.264 on a GPU",
            );
            return;
        }
        decoded(&mut decoder, &packets[..10], false);
        decoder.reopen();
        let after = pts(decoded(&mut decoder, &packets[10..], true));
        if refused(&decoder) {
            return;
        }
        assert_eq!(decoder.hardware().is_some(), hardware, "where it was");
        let mut fresh = open().unwrap();
        let want = pts(decoded(&mut fresh, &packets[next..], true));
        if refused(&fresh) {
            return;
        }
        assert_eq!(after, want);
    }
}

#[test]
fn given_packets_while_its_frames_wait_it_passes_them_over_and_stays_on_the_gpu() {
    let (parameters, time_base, packets) = packets(&clip());
    let mut decoder = decoder(&Pool::new(Policy::NONE), &parameters, time_base);
    if decoder.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    for packet in &packets {
        decoder.send(packet);
    }
    assert!(decoder.hardware().is_some(), "on the GPU still");
    assert_eq!(decoder.errors, 0);
    // What it took comes out.
    assert!(!decoded(&mut decoder, &[], true).is_empty());
}

#[test]
fn one_the_pool_kept_of_a_codec_whose_frames_stand_alone_is_not_opened_anew() {
    let (parameters, time_base, packets) = packets(&prores_clip());
    let pooled = &Pool::new(Policy::POOLED);
    let mut first = decoder(pooled, &parameters, time_base);
    if first.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes ProRes on a GPU",
        );
        return;
    }
    decoded(&mut first, &packets, true);
    if refused(&first) {
        return;
    }
    drop(first);
    let mut again = decoder(pooled, &parameters, time_base);
    let frames = decoded(&mut again, &packets[packets.len() / 2..], true).len();
    if refused(&again) {
        return;
    }
    let stats = pooled.stats();
    assert_eq!((stats.opened, stats.reused), (1, 1), "taken as it was");
    assert_eq!(frames, packets.len() - packets.len() / 2);
}
