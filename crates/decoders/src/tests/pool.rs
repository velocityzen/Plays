use std::thread;
use std::time::{Duration, Instant};

use ffmpeg_next as ffmpeg;

use super::*;
use ffmpeg::Discard;

use crate::decoder::Decoder;
use crate::testing::{bigger_clip, clip, decoded, media, packets, parameters, refused, setup};

/// A decoder of `parameters`' stream held by `pool`, on the GPU where it
/// can be: none where it can't.
fn opened(pool: &Arc<Pool>, parameters: &ffmpeg::codec::Parameters) -> Option<Pooled> {
    let mut context = codec::context::Context::from_parameters(parameters.clone()).unwrap();
    let codec = ffmpeg::decoder::find(context.id()).unwrap();
    let api = pool.devices().attach(&mut context, &codec)?;
    let decoder = context.decoder().open_as(codec).and_then(|d| d.video());
    let hardware = Hardware { api, only: false };
    Some(pool.register(decoder.ok()?, Key::new(parameters, 1), Some(hardware)))
}

/// Room for a background packet in `pool` at `now`, without waiting.
fn admitted(pool: &Arc<Pool>, now: Instant) -> Option<Permit> {
    pool.admitted(&mut pool.state.lock(), now)
}

/// Wait till `pool` has a background packet waiting for room.
fn until_one_waits(pool: &Pool) {
    let mut state = pool.state.lock();
    while state.waiting == 0 {
        pool.waits.wait(&mut state);
    }
}

#[test]
fn a_decoder_let_go_of_is_taken_again_for_a_stream_of_the_same_parameters_alone() {
    let pool = &Pool::new(Policy::POOLED);
    let clip = parameters(&clip());
    let Some(decoder) = opened(pool, &clip) else {
        return;
    };
    assert!(!decoder.reused());
    drop(decoder);
    assert_eq!(pool.counts(), (0, 1));
    // Not for another stream's.
    let other = parameters(&bigger_clip());
    assert!(
        pool.take(&Key::new(&other, 1)).is_none(),
        "another stream's"
    );
    assert!(pool.take(&Key::new(&clip, 2)).is_none(), "on more threads");
    let taken = pool.take(&Key::new(&clip, 1)).expect("kept");
    assert!(taken.reused());
    assert_eq!(pool.counts(), (1, 0));
    let stats = pool.stats();
    assert_eq!((stats.opened, stats.reused, stats.closed), (1, 1, 0));
    drop(taken);
    pool.drain();
    assert_eq!(pool.counts(), (0, 0));
    assert_eq!(pool.stats().closed, 1);
}

#[test]
fn past_how_many_it_keeps_the_oldest_are_closed() {
    let pool = &Pool::new(Policy {
        idle_max: 2,
        ..Policy::POOLED
    });
    let clip = parameters(&clip());
    let decoders: Vec<_> = (0..4).filter_map(|_| opened(pool, &clip)).collect();
    if decoders.is_empty() {
        return;
    }
    assert_eq!(pool.counts(), (4, 0));
    drop(decoders);
    pool.drain();
    let stats = pool.stats();
    assert_eq!(stats.expired, 2);
    assert_eq!(stats.peak_open, 4);
    assert_eq!(stats.peak_idle, 2);
    assert_eq!(stats.closed, 4, "two past the most kept, two drained");
}

#[test]
fn one_kept_past_its_time_is_closed_and_none_is_kept_when_it_reuses_none() {
    // Long enough that the closing thread, which goes by the clock, lets
    // none go while the test runs: the test says when it is.
    let ttl = Duration::from_secs(3600);
    let pool = &Pool::new(Policy {
        idle_ttl: ttl,
        ..Policy::POOLED
    });
    let clip = parameters(&clip());
    let Some(decoder) = opened(pool, &clip) else {
        return;
    };
    let before = Instant::now();
    drop(decoder);
    let after = Instant::now();
    assert_eq!(pool.counts(), (0, 1));
    drop(
        pool.state
            .lock()
            .expired(before + ttl - Duration::from_nanos(1)),
    );
    assert_eq!(pool.counts(), (0, 1), "kept till its time");
    drop(pool.state.lock().expired(after + ttl));
    assert_eq!(pool.counts(), (0, 0));
    let stats = pool.stats();
    assert_eq!((stats.expired, stats.closed), (1, 1));

    // Reusing none, it closes it where it's let go of, waiting for it.
    pool.set_policy(Policy::NONE);
    let decoder = opened(pool, &clip).unwrap();
    drop(decoder);
    assert_eq!(pool.counts(), (0, 0));
    assert_eq!(pool.stats().close_waits, 1);
    assert!(pool.take(&Key::new(&clip, 1)).is_none());
}

/// Wait till the closing thread of `pool` has done what was sent to it
/// before.
fn closer_done(pool: &Arc<Pool>) {
    let (done, wait) = mpsc::channel();
    pool.closing
        .as_ref()
        .unwrap()
        .send(Job::Mark(done))
        .unwrap();
    wait.recv().unwrap();
}

#[test]
fn the_closing_thread_waits_for_a_job_while_none_is_kept_and_else_till_the_first_is_due() {
    let ttl = Duration::from_secs(10);
    let since = Instant::now();
    let now = since + Duration::from_secs(4);
    assert_eq!(due_in(ttl, [], now), None, "none kept: no time to wait for");
    let newer = since + Duration::from_secs(3);
    assert_eq!(
        due_in(ttl, [newer, since], now),
        Some(Duration::from_secs(6)),
        "the one kept longest"
    );
    assert_eq!(
        due_in(ttl, [since], since + Duration::from_secs(11)),
        Some(Duration::ZERO),
        "one past its time: none"
    );
    assert_eq!(
        due_in(Duration::MAX, [since], now),
        None,
        "kept for longer than the clock goes: never due"
    );
}

#[test]
fn the_closing_thread_closes_one_kept_once_due_with_nothing_else_sent_to_it() {
    let pool = &Pool::new(Policy {
        idle_ttl: Duration::ZERO,
        ..Policy::POOLED
    });
    let clip = parameters(&clip());
    let Some(decoder) = opened(pool, &clip) else {
        return;
    };
    drop(decoder);
    closer_done(pool);
    assert_eq!(pool.counts(), (0, 0), "closed as soon as it was kept");
    assert_eq!(pool.stats().expired, 1);

    // Kept for an hour, it's kept; told to keep none for so long, the
    // thread waiting the hour out closes it.
    pool.set_policy(Policy {
        idle_ttl: Duration::from_secs(3600),
        ..Policy::POOLED
    });
    let Some(decoder) = opened(pool, &clip) else {
        return;
    };
    drop(decoder);
    closer_done(pool);
    assert_eq!(pool.counts(), (0, 1), "kept till its time");
    pool.set_policy(Policy {
        idle_ttl: Duration::ZERO,
        ..Policy::POOLED
    });
    closer_done(pool);
    assert_eq!(pool.counts(), (0, 0), "closed once its time is shorter");
    assert_eq!(pool.stats().expired, 2);
}

/// A decoder of `parameters`' stream, in software, held by `pool` as
/// one on the GPU: the pool keeps it all the same.
fn opened_as_on_the_gpu(pool: &Arc<Pool>, parameters: &ffmpeg::codec::Parameters) -> Pooled {
    let context = codec::context::Context::from_parameters(parameters.clone()).unwrap();
    let decoder = context.decoder().video().unwrap();
    let hardware = Hardware {
        api: "software",
        only: false,
    };
    pool.register(decoder, Key::new(parameters, 1), Some(hardware))
}

/// Let go of `pooled`, readied to be kept by `rest`.
fn given_back_resting(mut pooled: Pooled, rest: impl FnOnce(&mut ffmpeg::decoder::Video)) {
    let decoder = pooled.decoder.take().unwrap();
    let kept = pooled.key.take().zip(pooled.hardware);
    let (pool, spoiled) = (Arc::clone(&pooled.pool), pooled.spoiled);
    drop(pooled);
    pool.give_back_resting(decoder, kept, spoiled, rest);
}

#[test]
fn a_decoder_let_go_of_is_flushed_with_the_pool_free_for_those_decoding() {
    let pool = &Pool::new(Policy::POOLED);
    let clip = parameters(&clip());
    let decoder = opened_as_on_the_gpu(pool, &clip);
    let mut rested = false;
    given_back_resting(decoder, |decoder| {
        assert!(pool.state.try_lock().is_some(), "the pool's lock let go of");
        // As one decoding does, for each packet.
        pool.report_playing(new_id(), 1.0e6);
        super::rest(decoder);
        rested = true;
    });
    assert!(rested);
    assert_eq!(pool.counts(), (0, 1), "kept");
    assert!(pool.take(&Key::new(&clip, 1)).is_some());
}

#[test]
fn a_decoder_let_go_of_as_the_pool_is_told_to_keep_none_is_closed_not_kept() {
    let pool = &Pool::new(Policy::POOLED);
    let clip = parameters(&clip());
    let decoder = opened_as_on_the_gpu(pool, &clip);
    given_back_resting(decoder, |decoder| {
        pool.set_policy(Policy::NONE);
        super::rest(decoder);
    });
    assert_eq!(pool.counts(), (0, 0), "closed");
    assert_eq!(pool.stats().closed, 1);

    // Spoiled, it isn't readied to be kept at all.
    pool.set_policy(Policy::POOLED);
    let mut decoder = opened_as_on_the_gpu(pool, &clip);
    decoder.spoiled = true;
    given_back_resting(decoder, |_| panic!("readied"));
    assert_eq!(pool.counts(), (0, 0));
    assert_eq!(pool.stats().closed, 2);
}

#[test]
fn closed_apart_the_thread_letting_go_waits_for_nothing() {
    let pool = &Pool::new(Policy::CLOSE_APART);
    let clip = parameters(&clip());
    let decoders: Vec<_> = (0..3).filter_map(|_| opened(pool, &clip)).collect();
    if decoders.is_empty() {
        return;
    }
    drop(decoders);
    pool.drain();
    let stats = pool.stats();
    assert_eq!(stats.closed, 3);
    assert_eq!(stats.close_waits, 0);
    assert_eq!(stats.close_waited, Duration::ZERO);
    assert_eq!(pool.counts(), (0, 0));
}

#[test]
fn capped_a_background_packet_waits_for_room() {
    let pool = &Pool::new(Policy {
        admission: Admission::Cap(1),
        ..Policy::NONE
    });
    let first = pool.admit();
    assert!(
        admitted(pool, Instant::now()).is_none(),
        "room beside the first"
    );
    let second = {
        let pool = Arc::clone(pool);
        thread::spawn(move || drop(pool.admit()))
    };
    until_one_waits(pool);
    assert_eq!(pool.stats().admission_waits, 0);
    // Room made, the one waiting is let in.
    drop(first);
    second.join().unwrap();
    assert_eq!(pool.stats().admission_waits, 1);
    assert_eq!(pool.waiting(), 0);
    // Free, none waits however many there are.
    pool.set_policy(Policy::NONE);
    let permits: Vec<_> = (0..16).map(|_| pool.admit()).collect();
    assert_eq!(permits.len(), 16);
}

#[test]
fn the_background_packets_decoding_are_those_let_in_and_not_yet_done() {
    let pool = &Pool::new(Policy {
        admission: Admission::Cap(2),
        ..Policy::NONE
    });
    assert_eq!(pool.background(), 0);
    let first = pool.admit();
    let second = pool.admit();
    assert_eq!(pool.background(), 2);
    // One waiting for room isn't decoding.
    let third = {
        let pool = Arc::clone(pool);
        thread::spawn(move || drop(pool.admit()))
    };
    until_one_waits(pool);
    assert_eq!((pool.background(), pool.waiting()), (2, 1));
    drop(first);
    third.join().unwrap();
    drop(second);
    assert_eq!((pool.background(), pool.waiting()), (0, 0));
}

#[test]
fn adaptive_the_background_gets_less_room_the_more_playback_takes() {
    let pool = &Pool::new(Policy {
        admission: Admission::Adaptive,
        ..Policy::NONE
    });
    // How many background packets have room at once at `at`.
    let room = |at: Instant| {
        let permits: Vec<_> = std::iter::from_fn(|| admitted(pool, at)).take(8).collect();
        permits.len()
    };
    let now = Instant::now();
    // Nothing playing: four.
    assert_eq!(room(now), 4);
    // 4K at 60 frames a second, a twelfth of it: four still.
    pool.playing_at(1, 3840.0 * 2160.0 * 60.0, now);
    assert_eq!(room(now), 4);
    // 8K at 60, a third: one.
    pool.playing_at(2, 7680.0 * 4320.0 * 60.0, now);
    assert_eq!(room(now), 1);
    // Paused, they stop counting a while after their last packets.
    assert_eq!(room(now + PLAYING_FOR - Duration::from_nanos(1)), 1);
    assert_eq!(room(now + PLAYING_FOR), 4);
}

#[test]
fn a_decoder_that_failed_to_decode_is_closed_not_kept() {
    let pool = &Pool::new(Policy::POOLED);
    let clip = parameters(&clip());
    let Some(mut decoder) = opened(pool, &clip) else {
        return;
    };
    decoder.spoil();
    drop(decoder);
    assert_eq!(pool.counts(), (0, 0), "none kept");
    assert!(pool.take(&Key::new(&clip, 1)).is_none());
    pool.drain();
    assert_eq!(pool.stats().closed, 1);
}

#[test]
fn one_kept_passes_over_no_frame_whatever_its_last_holder_had_it_pass_over() {
    let pool = &Pool::new(Policy::POOLED);
    let (parameters, time_base, packets) = packets(&clip());
    let open = || Decoder::open(pool, &parameters, true, setup(&parameters, time_base)).unwrap();
    let mut first = open();
    if first.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    first.set_skip_frame(Discard::NonKey);
    decoded(&mut first, &packets, true);
    if refused(&first) {
        return;
    }
    drop(first);
    let mut again = open();
    assert_eq!(pool.stats().reused, 1);
    let frames = decoded(&mut again, &packets, true).len();
    if refused(&again) {
        return;
    }
    assert_eq!(frames, packets.len());
}

/// `clip` turned a quarter and tagged BT.2020 PQ by its container alone.
fn turned_clip() -> std::path::PathBuf {
    let clip = clip();
    media(
        "clip-turned-h264.mp4",
        &[
            "-display_rotation:v",
            "90",
            "-i",
            clip.to_str().unwrap(),
            "-c",
            "copy",
            "-color_primaries",
            "bt2020",
            "-color_trc",
            "smpte2084",
            "-colorspace",
            "bt2020nc",
        ],
    )
}

#[test]
fn a_decoder_kept_for_one_stream_gives_none_of_its_colors_or_side_data_to_another() {
    let pool = &Pool::new(Policy::POOLED);
    let (plain, time_base, packets) = packets(&clip());
    let turned = turned_clip();
    let (turned, _, _) = crate::testing::packets(&turned);
    assert_ne!(Key::new(&plain, 1), Key::new(&turned, 1));
    let mut first = Decoder::open(pool, &plain, true, setup(&plain, time_base)).unwrap();
    if first.hardware().is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    decoded(&mut first, &packets, true);
    drop(first);
    let mut second = Decoder::open(pool, &turned, true, setup(&turned, time_base)).unwrap();
    let frame = decoded(&mut second, &packets, true).remove(0);
    let matrix = ffmpeg::ffi::AVFrameSideDataType::AV_FRAME_DATA_DISPLAYMATRIX;
    // SAFETY: reading side data of a valid frame.
    let turned = unsafe { !ffmpeg::ffi::av_frame_get_side_data(frame.as_ptr(), matrix).is_null() };
    assert!(turned, "turned");
    assert_eq!(
        ffmpeg_safe::Tags::of_frame(&frame).primaries(),
        Some(ffmpeg::ffi::AVColorPrimaries::AVCOL_PRI_BT2020)
    );
}

/// A stream's parameters tagged `tags`, as a file can tag them: with
/// numbers FFmpeg has no names for too.
fn tagged(parameters: &codec::Parameters, tags: ffmpeg_safe::Tags) -> codec::Parameters {
    let mut parameters = parameters.clone();
    // SAFETY: the parameters are the test's; the tags are written as the C
    // ints they are, as a demuxer passing a file's on would.
    unsafe {
        let raw = parameters.as_mut_ptr();
        (&raw mut (*raw).color_range)
            .cast::<u32>()
            .write(tags.range);
        (&raw mut (*raw).color_space)
            .cast::<u32>()
            .write(tags.space);
        (&raw mut (*raw).color_primaries)
            .cast::<u32>()
            .write(tags.primaries);
        (&raw mut (*raw).color_trc)
            .cast::<u32>()
            .write(tags.transfer);
    }
    parameters
}

#[test]
fn a_stream_is_keyed_by_its_colors_as_numbers_also_where_ffmpeg_has_no_names_for_them() {
    let clip = parameters(&clip());
    let hdr10 = ffmpeg_safe::Tags {
        range: 1,
        space: 9,
        primaries: 9,
        transfer: 16,
    };
    let odd = ffmpeg_safe::Tags {
        range: 3,
        space: 100,
        primaries: 15,
        transfer: 40,
    };
    let key = |tags| Key::new(&tagged(&clip, tags), 1);
    assert_eq!(key(hdr10).colors, [1, 9, 16, 9]);
    assert_eq!(key(odd).colors, [3, 15, 40, 100]);
    assert_eq!(key(odd), key(odd));
    assert_ne!(key(odd), key(hdr10));
    assert_ne!(key(odd), Key::new(&clip, 1));
    let other = ffmpeg_safe::Tags { space: 101, ..odd };
    assert_ne!(key(odd), key(other));
}

#[test]
fn keeping_fewer_closes_the_oldest_and_counts_them_as_kept_too_long() {
    let pool = &Pool::new(Policy::POOLED);
    let clip = parameters(&clip());
    let (Some(first), Some(second)) = (opened(pool, &clip), opened(pool, &clip)) else {
        return;
    };
    drop(first);
    drop(second);
    assert_eq!(pool.counts(), (0, 2));
    pool.set_policy(Policy {
        idle_max: 1,
        ..Policy::POOLED
    });
    assert_eq!(pool.counts(), (0, 1));
    pool.set_policy(Policy::NONE);
    assert_eq!(pool.counts(), (0, 0));
    pool.drain();
    let stats = pool.stats();
    assert_eq!((stats.expired, stats.closed), (2, 2));
}

#[test]
fn capped_after_it_was_free_those_decoding_count_against_the_cap() {
    let pool = &Pool::new(Policy::NONE);
    let now = Instant::now();
    let free: Vec<_> = (0..2).map(|_| admitted(pool, now).unwrap()).collect();
    pool.set_policy(Policy {
        admission: Admission::Cap(2),
        ..Policy::NONE
    });
    assert!(admitted(pool, now).is_none(), "two decode");
    drop(free);
    assert!(admitted(pool, now).is_some());
}

#[test]
fn free_it_forgets_the_decoders_that_stopped_playing_all_the_same() {
    let pool = &Pool::new(Policy::NONE);
    let now = Instant::now();
    for id in 0..100 {
        pool.playing_at(id, 1.0, now);
    }
    pool.playing_at(100, 1.0, now + PLAYING_FOR);
    assert_eq!(pool.state.lock().playing.len(), 1, "the one playing now");
}
