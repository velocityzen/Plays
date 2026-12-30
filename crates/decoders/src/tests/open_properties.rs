use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::LazyLock;
use std::time::Duration;

use ffmpeg::ffi;
use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;
use crate::pool::Policy;
use crate::testing::{av1_clip, bigger_clip, clip, mjpeg_clip, parameters};

/// Parameters of `id`, `format` and `tag`, as a container gives them.
fn given(id: codec::Id, format: i32, tag: u32) -> codec::Parameters {
    let mut parameters = codec::Parameters::new();
    // SAFETY: plain numbers of parameters of our own.
    unsafe {
        let raw = parameters.as_mut_ptr();
        (*raw).codec_type = ffi::AVMediaType::AVMEDIA_TYPE_VIDEO;
        (*raw).codec_id = id.into();
        (*raw).format = format;
        (*raw).codec_tag = tag;
    }
    parameters
}

/// Whatever pixel format number, tag and codec a container gives, ProRes
/// with no tag is tagged 4444's where its chroma's as wide as its luma,
/// 422 HQ's where it's half as wide, and nothing else is.
#[hegel::test(test_cases = 1000)]
fn untagged_prores_alone_is_tagged_and_by_how_wide_its_chroma_is(tc: TestCase) {
    let id = tc.draw(gs::sampled_from(vec![
        codec::Id::PRORES,
        codec::Id::H264,
        codec::Id::MJPEG,
        codec::Id::None,
    ]));
    let formats = ffi::AVPixelFormat::AV_PIX_FMT_NB as i32;
    let format = tc.draw(hegel::one_of!(
        gs::integers::<i32>().min_value(-2).max_value(formats + 1),
        gs::integers::<i32>()
    ));
    let tag = tc.draw(hegel::one_of!(gs::just(0), gs::integers::<u32>()));
    // SAFETY: a number FFmpeg has a pixel format by, and its descriptor,
    // FFmpeg's own.
    let shift = (0..formats).contains(&format).then(|| unsafe {
        let format = std::mem::transmute::<i32, ffi::AVPixelFormat>(format);
        (*ffi::av_pix_fmt_desc_get(format)).log2_chroma_w
    });
    let fourcc = match shift {
        Some(0) => Some(*b"ap4h"),
        Some(1) => Some(*b"apch"),
        _ => None,
    };
    let want = fourcc.filter(|_| id == codec::Id::PRORES && tag == 0);
    let tagged = prores_tag(&given(id, format, tag)).map(u32::to_le_bytes);
    assert_eq!(tagged, want, "format {format}, shift {shift:?}");
}

/// The clips to open: H.264 of two sizes, Motion JPEG, which no GPU here
/// decodes, and AV1, which FFmpeg's pick decodes in software alone.
fn clips() -> Vec<codec::Parameters> {
    static CLIPS: LazyLock<Vec<std::path::PathBuf>> =
        LazyLock::new(|| vec![clip(), bigger_clip(), mjpeg_clip(), av1_clip()]);
    CLIPS.iter().map(|path| parameters(path)).collect()
}

/// Whichever clip, asked for the GPU or not, on however many threads (0
/// for as many as FFmpeg picks, each a thread it starts, so 16 at most):
/// it's set up first, then opened on the threads asked for where it
/// decodes, the last time it's asked, on the GPU or not.
#[hegel::test(test_cases = 60)]
fn it_opens_set_up_on_the_threads_asked_for_where_it_decodes(tc: TestCase) {
    let clips = clips();
    let parameters = &clips[tc.draw(gs::integers::<usize>().max_value(clips.len() - 1))];
    let hardware = tc.draw(gs::booleans());
    let counts = tc.draw(hegel::tuples!(
        gs::integers::<usize>().max_value(16),
        gs::integers::<usize>().max_value(16)
    ));
    let asked = RefCell::new(Vec::new());
    let set_up = Cell::new(false);
    let threads = |on_gpu: bool| {
        assert!(set_up.get(), "set up before its threads are asked for");
        asked.borrow_mut().push(on_gpu);
        if on_gpu { counts.0 } else { counts.1 }
    };
    let opening = Opening {
        devices: hardware.then_some(&*DEVICES),
        threads: &threads,
        set_up: &|_| set_up.set(true),
    };
    let (decoder, on) = open(parameters, opening).unwrap();
    assert!(set_up.get(), "set up");
    let asked = asked.into_inner();
    assert_eq!(asked.last(), Some(&on.is_some()), "{:?}", parameters.id());
    let count = if on.is_some() { counts.0 } else { counts.1 };
    // SAFETY: reading a field of the decoder held.
    let threads = usize::try_from(unsafe { (*decoder.as_ptr()).thread_count }).unwrap();
    let on_gpu = on.is_some();
    // Frame threads are asked for. FFmpeg sets a decoder that has none on
    // one, unless it starts threads of its own, and picks how many where
    // it's asked for 0 and has them. One with threads of its own picks
    // itself.
    let capabilities = decoder.codec().unwrap().capabilities();
    let framed = capabilities.contains(ffmpeg::codec::Capabilities::FRAME_THREADS);
    let own = capabilities.contains(ffmpeg::codec::Capabilities::OTHER_THREADS);
    let said = format!("{:?}, on the GPU: {on_gpu}", parameters.id());
    match count {
        _ if !framed && !own => {
            tc.event("on one thread, unthreaded");
            assert_eq!(threads, 1, "{said}");
        }
        0 if framed => assert!(threads > 0, "{said}"),
        _ => {
            if !framed {
                tc.event("on threads of its own");
            }
            assert_eq!(threads, count, "{said}");
        }
    }
    if asked.len() > 1 {
        tc.event("opened again in software");
    }
}

/// Whichever clip, asked for the GPU or not: it decodes on the GPU only
/// where asked, on FFmpeg's pick but where that decodes on no GPU and
/// another does, which decodes only there; in software, on FFmpeg's pick.
#[hegel::test(test_cases = 60)]
fn it_decodes_on_the_gpu_just_where_asked_on_ffmpegs_pick_but_where_that_cant(tc: TestCase) {
    let clips = clips();
    let parameters = &clips[tc.draw(gs::integers::<usize>().max_value(clips.len() - 1))];
    let hardware = tc.draw(gs::booleans());
    let opening = Opening {
        devices: hardware.then_some(&*DEVICES),
        threads: &|_| 1,
        set_up: &|_| {},
    };
    let (decoder, on) = open(parameters, opening).unwrap();
    let id = parameters.id();
    if !hardware {
        assert_eq!(on, None);
    }
    let pick = ffmpeg::decoder::find(id).unwrap();
    let opened = decoder.codec().unwrap();
    match on {
        Some(on) => {
            tc.event("on the GPU");
            if on.only {
                tc.event("on the GPU, not on FFmpeg's pick");
            }
            assert_eq!(on.only, opened.name() != pick.name(), "{id:?}");
            assert_eq!(
                on.only,
                DEVICES.hardware_alternative(&pick).is_some(),
                "{id:?}"
            );
        }
        None => assert_eq!(
            opened.name(),
            pick.name(),
            "{id:?}: FFmpeg's pick in software"
        ),
    }
}

/// The devices these open decoders on, each opened once.
static DEVICES: LazyLock<Devices> = LazyLock::new(Devices::default);

/// A pool keeping decoders on the GPU for an hour, as long as these run.
static KEEPING: LazyLock<Arc<Pool>> = LazyLock::new(|| {
    Pool::new(Policy {
        idle_ttl: Duration::from_secs(3600),
        ..Policy::POOLED
    })
});

/// Decoders of H.264 of two sizes, or of Motion JPEG, opened from a pool,
/// on the GPU or not, reused or not, held a while and let go of: one the
/// pool kept, the last one let go of of the same stream, is taken just
/// where it's opened on the GPU to be reused; one that decodes on the GPU
/// alone is kept, four at most, the oldest closed past them.
#[hegel::test(test_cases = 60)]
fn from_a_pool_the_last_decoder_on_the_gpu_let_go_of_is_taken_where_reused(tc: TestCase) {
    let pool = &KEEPING;
    pool.drain();
    let clips = clips();
    let clips = [&clips[0], &clips[1], &clips[2]];
    let opening = |hardware: bool| Opening {
        devices: hardware.then(|| pool.devices()),
        threads: &|_| 1,
        set_up: &|_| {},
    };
    let (probe, on, _) = open_pooled(pool, clips[0], opening(true), false).unwrap();
    drop(probe);
    pool.drain();
    if on.is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    let mut held: Vec<(Pooled, usize, usize)> = Vec::new();
    // What the pool keeps, oldest first: the clip, and which decoder.
    let mut kept: VecDeque<(usize, usize)> = VecDeque::new();
    let identity = |decoder: &Pooled| {
        // SAFETY: only the address is read.
        unsafe { decoder.as_ptr() as usize }
    };
    let steps = tc.draw(gs::integers::<usize>().min_value(1).max_value(12));
    for _ in 0..steps {
        if !held.is_empty() && (held.len() == 4 || tc.draw(gs::booleans())) {
            let at = tc.draw(gs::integers::<usize>().max_value(held.len() - 1));
            let (decoder, clip, which) = held.remove(at);
            let on_gpu = decoder.hardware().is_some();
            drop(decoder);
            if on_gpu {
                kept.push_back((clip, which));
                if kept.len() > Policy::POOLED.idle_max {
                    kept.pop_front();
                }
            }
            continue;
        }
        let clip = tc.draw(gs::integers::<usize>().max_value(clips.len() - 1));
        // Mostly on the GPU and reused, for the pool to take some again.
        let mostly = || gs::integers::<u8>().max_value(3).map(|n| n > 0);
        let (hardware, reuse) = tc.draw(hegel::tuples!(mostly(), mostly()));
        let (decoder, on, base) = open_pooled(pool, clips[clip], opening(hardware), reuse).unwrap();
        assert!(base.is_none(), "of one layer");
        let last = kept.iter().rposition(|&(kept, _)| kept == clip);
        let taken = last.filter(|_| hardware && reuse);
        assert_eq!(
            decoder.reused(),
            taken.is_some(),
            "clip {clip}, kept {kept:?}"
        );
        if let Some(at) = taken {
            tc.event("taken again");
            let (_, which) = kept.remove(at).unwrap();
            assert_eq!(identity(&decoder), which, "the last let go of");
            assert!(on.is_some(), "on the GPU");
        }
        if !hardware {
            assert_eq!(on, None);
        }
        let which = identity(&decoder);
        held.push((decoder, clip, which));
    }
    drop(held);
    pool.drain();
}
