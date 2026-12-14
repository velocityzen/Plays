use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use ffmpeg::ffi;
use hegel::TestCase;
use hegel::generators::{self as gs, PrintableGenerator};

use super::*;
use crate::pool::Policy;
use crate::testing::{
    av1_clip, bigger_clip, clip, decoded, open_gop_clip, packets, pool, prores_clip, setup,
    vp9_clip, without_its_gpu,
};

/// A pool that keeps decoders let go of, for others to take again.
static POOLED: LazyLock<&'static Pool> = LazyLock::new(|| pool(Policy::POOLED));

/// A pool that keeps none.
static FRESH: LazyLock<&'static Pool> = LazyLock::new(|| pool(Policy::NONE));

/// A clip's video stream: its parameters, time base and packets.
type Stream = (codec::Parameters, Rational, Vec<Packet>);

thread_local! {
    /// The clips' streams read, by their paths.
    static STREAMS: RefCell<HashMap<PathBuf, Stream>> = RefCell::new(HashMap::new());
}

/// The video stream of the clip at `path`, read once a thread.
fn stream(path: &Path) -> Stream {
    STREAMS.with_borrow_mut(|streams| {
        let read = streams.entry(path.to_owned());
        read.or_insert_with(|| packets(path)).clone()
    })
}

/// A frame in memory, as said: its time, format and size, and its planes'
/// pixels, row by row.
type Said = (Option<i64>, i32, u32, u32, Vec<Vec<u8>>);

fn said(frame: &frame::Video) -> Said {
    let format = ffi::AVPixelFormat::from(frame.format());
    let mut rows = Vec::new();
    for index in 0.. {
        let Some((pixels, stride)) = ffmpeg_safe::plane(frame, index) else {
            break;
        };
        // SAFETY: a plain sum over a format and a width.
        let width =
            unsafe { ffi::av_image_get_linesize(format, frame.width() as i32, index as i32) };
        let width = usize::try_from(width).unwrap();
        rows.extend(pixels.chunks(stride).map(|row| row[..width].to_vec()));
    }
    (
        frame.pts(),
        format as i32,
        frame.width(),
        frame.height(),
        rows,
    )
}

/// A decoder of the clip at `path`, on the GPU where `hardware` asks.
fn decoder(pool: &'static Pool, path: &Path, hardware: bool) -> Decoder {
    let (parameters, time_base, _) = stream(path);
    Decoder::open(pool, &parameters, hardware, setup(&parameters, time_base)).unwrap()
}

/// One decoder of a clip of any codec there's one of, on the GPU or not,
/// at times one the pool kept, decoding from any of its keyframes (of the
/// H.264 clip an IDR or an I-frame of an open GOP) after a seek, its end
/// given or not: what it gives is what a decoder fresh from the pool gives,
/// as its frames and their pixels, none of the pictures before the seek in
/// them; and its frames are those software gives.
#[hegel::test(test_cases = 60)]
fn after_a_seek_to_any_keyframe_it_decodes_as_a_fresh_decoder_does(tc: TestCase) {
    let clips = vec![open_gop_clip(), av1_clip(), vp9_clip(), prores_clip()];
    let path = tc.draw(gs::sampled_from(clips));
    let hardware = tc.draw(gs::booleans());
    let (_, _, packets) = stream(&path);
    let keyframes: Vec<_> = (0..packets.len())
        .filter(|&at| packets[at].is_key())
        .collect();
    let mut decoder = decoder(*POOLED, &path, hardware);
    let seeks = tc.draw(
        gs::vecs(hegel::tuples!(
            gs::sampled_from(keyframes.clone()),
            gs::integers::<usize>()
                .min_value(1)
                .max_value(packets.len()),
            gs::booleans(),
            gs::booleans()
        ))
        .min_size(1)
        .max_size(4),
    );
    for (from, count, end, again) in seeks {
        if again {
            // Let go of for the pool to keep, and taken again.
            drop(decoder);
            decoder = self::decoder(*POOLED, &path, hardware);
        }
        decoder.reset();
        let to = (from + count).min(packets.len());
        let frames: Vec<_> = decoded(&mut decoder, &packets[from..to], end)
            .iter()
            .map(said)
            .collect();
        let mut fresh = self::decoder(*FRESH, &path, hardware);
        let want: Vec<_> = decoded(&mut fresh, &packets[from..to], end)
            .iter()
            .map(said)
            .collect();
        assert_eq!(decoder.hardware().is_some(), fresh.hardware().is_some());
        if decoder.hardware().is_some() {
            let codec = format!("{:?}", decoder.id());
            tc.event(format!("on the GPU, {codec}"));
        }
        let times = |frames: &[Said]| frames.iter().map(|frame| frame.0).collect::<Vec<_>>();
        assert_eq!(times(&frames), times(&want), "from {from} to {to}");
        assert!(frames == want, "pixels from {from} to {to}");
        let mut software = self::decoder(*FRESH, &path, false);
        let in_software: Vec<_> = (decoded(&mut software, &packets[from..to], end).iter())
            .map(|frame| frame.pts())
            .collect();
        assert_eq!(
            times(&frames),
            in_software,
            "as software, from {from} to {to}"
        );
    }
}

/// Parameters of a stream of `id`.
fn of(id: codec::Id) -> codec::Parameters {
    let mut parameters = codec::Parameters::new();
    // SAFETY: setting a field of parameters this owns.
    unsafe { (*parameters.as_mut_ptr()).codec_id = id.into() };
    parameters
}

/// However many threads it decodes on in software, it decodes on as many
/// on the GPU, but for one where the GPU decodes a frame at a time, or
/// where the codec's frames stand alone, as Motion JPEG's and ProRes's.
#[hegel::test]
fn on_the_gpu_it_decodes_on_the_threads_in_software_but_one_where_frames_stand_alone(tc: TestCase) {
    let in_software = tc.draw(gs::integers::<usize>());
    let (id, alone) = tc.draw(gs::sampled_from(vec![
        (codec::Id::H264, false),
        (codec::Id::HEVC, false),
        (codec::Id::AV1, false),
        (codec::Id::VP9, false),
        (codec::Id::MPEG2VIDEO, false),
        (codec::Id::MJPEG, true),
        (codec::Id::PRORES, true),
    ]));
    let on_gpu = if ONE_AT_A_TIME || alone {
        1
    } else {
        in_software
    };
    let want = Threads {
        in_software,
        on_gpu,
    };
    assert_eq!(Threads::of(&of(id), in_software), want, "{id:?}");
}

/// How a decoder said to be on a GPU it lacks fared: where it went on in
/// software, by the packet it was given, and whether as it was given, and
/// the frames it gave.
struct Fared {
    given_up: Option<(usize, bool)>,
    frames: Vec<Option<i64>>,
}

/// A decoder of the AV1 clip said to be on a GPU it lacks, decoding `only`
/// there or not, given its packets from `start` to their end, one call at
/// a time, each checked by `check` with its errors and whether it was on
/// the GPU before.
fn fared(only: bool, start: usize, mut check: impl FnMut(&Decoder, u32, bool)) -> Fared {
    let (parameters, time_base, packets) = stream(&av1_clip());
    let mut decoder = without_its_gpu(&parameters, time_base, only);
    let mut fared = Fared {
        given_up: None,
        frames: Vec::new(),
    };
    let mut frame = frame::Video::empty();
    for (at, packet) in packets.iter().enumerate().skip(start) {
        let before = (decoder.errors, decoder.hardware().is_some());
        decoder.send(packet);
        check(&decoder, before.0, before.1);
        if before.1 && decoder.hardware().is_none() {
            fared.given_up = Some((at, true));
        }
        loop {
            let before = (decoder.errors, decoder.hardware().is_some());
            let got = decoder.receive(&mut frame);
            check(&decoder, before.0, before.1);
            if before.1 && decoder.hardware().is_none() {
                fared.given_up = Some((at, false));
            }
            if !got {
                break;
            }
            fared.frames.push(frame.pts());
        }
    }
    decoder.send_eof();
    while decoder.receive(&mut frame) {
        fared.frames.push(frame.pts());
    }
    fared
}

/// Any packet of the AV1 clip to start from, at times a keyframe.
fn from_any_packet() -> impl PrintableGenerator<usize> {
    let packets = stream(&av1_clip()).2;
    let keyframes: Vec<_> = (0..packets.len())
        .filter(|&at| packets[at].is_key())
        .collect();
    hegel::one_of!(
        gs::sampled_from(keyframes),
        gs::integers::<usize>().max_value(packets.len() - 1)
    )
}

/// Said to be on a GPU it lacks, from any packet, it's on the GPU while
/// it's made fewer errors in a row than the limit, one where it decodes
/// only there, and in software from the error that reaches it.
#[hegel::test(test_cases = 60)]
fn on_a_gpu_it_lacks_it_goes_on_in_software_at_the_limit_of_errors_in_a_row(tc: TestCase) {
    let only = tc.draw(gs::booleans());
    let start = tc.draw(from_any_packet());
    let limit = if only { 1 } else { ERROR_LIMIT };
    let fared = fared(only, start, |decoder, before, was_on| {
        if decoder.hardware().is_some() {
            assert!(
                decoder.errors < limit,
                "{} errors on the GPU",
                decoder.errors
            );
        } else if was_on {
            assert_eq!(before + 1, limit, "given up at the limit");
        }
    });
    if fared.given_up.is_some() {
        tc.event("given up");
    }
}

/// Said to be on a GPU it lacks, from any packet, once it goes on in
/// software it gives the frames a decoder in software gives from the
/// keyframe it failed on, where it was given it, else from the next.
#[hegel::test(test_cases = 60)]
fn on_a_gpu_it_lacks_once_given_up_it_gives_what_software_does_from_a_keyframe(tc: TestCase) {
    let only = tc.draw(gs::booleans());
    let (parameters, time_base, packets) = stream(&av1_clip());
    let start = tc.draw(from_any_packet());
    let fared = fared(only, start, |_, _, _| {});
    let Some((at, as_given)) = fared.given_up else {
        assert!(fared.frames.is_empty());
        return;
    };
    let from = if as_given && packets[at].is_key() {
        tc.event("from the keyframe it failed on");
        Some(at)
    } else {
        (at + 1..packets.len()).find(|&next| packets[next].is_key())
    };
    let want = from.map_or_else(Vec::new, |from| {
        let setup = setup(&parameters, time_base);
        let mut software = Decoder::open(*FRESH, &parameters, false, setup).unwrap();
        let frames = decoded(&mut software, &packets[from..], true);
        frames.iter().map(|frame| frame.pts()).collect()
    });
    assert_eq!(fared.frames, want);
}

/// Whatever it decodes, on the GPU or not, a frame it gives in memory is
/// one it gives as decoded, copied from the GPU where it's there; into a
/// frame of its own or the last one's.
#[hegel::test(test_cases = 60)]
fn in_memory_it_gives_each_frame_it_decodes_copied_from_the_gpu(tc: TestCase) {
    let path = tc.draw(gs::sampled_from(vec![
        clip(),
        bigger_clip(),
        open_gop_clip(),
    ]));
    let (parameters, time_base, packets) = packets(&path);
    let count = tc.draw(
        gs::integers::<usize>()
            .min_value(1)
            .max_value(packets.len()),
    );
    let (hardware, into_the_last) = tc.draw(hegel::tuples!(gs::booleans(), gs::booleans()));
    let open = || {
        let setup = setup(&parameters, time_base);
        Decoder::open(*FRESH, &parameters, hardware, setup).unwrap()
    };
    let mut in_memory = open();
    let mut as_decoded = open();
    if as_decoded.hardware().is_some() {
        tc.event("on the GPU");
    }
    let mut frame = frame::Video::empty();
    let mut given = Vec::new();
    let mut want = Vec::new();
    for (at, packet) in packets[..count].iter().enumerate() {
        let end = at + 1 == count;
        in_memory.send(packet);
        as_decoded.send(packet);
        if end {
            in_memory.send_eof();
            as_decoded.send_eof();
        }
        loop {
            if !into_the_last {
                frame = frame::Video::empty();
            }
            if !in_memory.receive_in_memory(&mut frame) {
                break;
            }
            given.push(said(&frame));
        }
        let mut decoded = frame::Video::empty();
        while as_decoded.receive(&mut decoded) {
            if is_hardware_frame(&decoded) {
                let mut copied = frame::Video::empty();
                crate::download(&decoded, &mut copied).unwrap();
                want.push(said(&copied));
            } else {
                want.push(said(&decoded));
            }
        }
    }
    assert_eq!(given, want);
}
