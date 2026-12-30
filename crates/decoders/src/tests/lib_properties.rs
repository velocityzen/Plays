use std::cell::OnceCell;
use std::sync::{LazyLock, Once};

use hegel::TestCase;
use hegel::generators as gs;

use super::hardware::{gpu_frames, rows};
use super::*;
use crate::testing::{bigger_clip, clip};

/// Every video decoder FFmpeg has, by name.
fn video_decoders() -> Vec<&'static str> {
    ffmpeg::init().unwrap();
    let mut opaque = ptr::null_mut();
    // SAFETY: FFmpeg's codecs are static, and it returns null past the
    // last one.
    std::iter::from_fn(|| unsafe { ffi::av_codec_iterate(&mut opaque).as_ref() })
        // SAFETY: as above.
        .map(|codec| unsafe { Codec::wrap(codec) })
        .filter(|codec| codec.is_decoder() && codec.is_video())
        .map(|codec| {
            // SAFETY: a codec's name is a static string.
            unsafe { std::ffi::CStr::from_ptr((*codec.as_ptr()).name) }
                .to_str()
                .unwrap()
        })
        .collect()
}

/// Any of FFmpeg's video decoders: as often one it picks for its codec,
/// and libdav1d, its pick for AV1, where it has it.
fn video_decoder(tc: &TestCase) -> Codec {
    let all = video_decoders();
    let picks: Vec<_> = (all.iter())
        .filter_map(|&name| {
            let id = ffmpeg::decoder::find_by_name(name)?.id();
            ffmpeg::decoder::find(id).filter(|pick| pick.name() == name)?;
            Some(name)
        })
        .collect();
    let dav1d: Vec<_> = all
        .iter()
        .copied()
        .filter(|&name| name == "libdav1d")
        .collect();
    let name = match tc.draw(gs::integers::<u8>().max_value(2)) {
        2 if !dav1d.is_empty() => dav1d[0],
        1 => tc.draw(gs::sampled_from(picks)),
        _ => tc.draw(gs::sampled_from(all)),
    };
    ffmpeg::decoder::find_by_name(name).unwrap()
}

/// The devices these ask for, each opened once.
static DEVICES: LazyLock<Devices> = LazyLock::new(Devices::default);

/// Whichever video decoder it's given, it gives the context a device just
/// where one of the kinds the decoder takes opens here, the first, by
/// whose name it says.
#[hegel::test]
fn a_decoder_is_given_the_first_device_it_takes_that_opens_here(tc: TestCase) {
    let codec = video_decoder(&tc);
    let mut context = codec::context::Context::new_with_codec(codec);
    let api = DEVICES.attach(&mut context, &codec);
    let first =
        (KINDS.iter()).find(|&&kind| supports(&codec, kind) && DEVICES.device(kind).is_some());
    assert_eq!(api, first.map(|&kind| api_name(kind)), "{}", codec.name());
    // SAFETY: reading a field of a valid context.
    let device = unsafe { (*context.as_ptr()).hw_device_ctx };
    assert_eq!(!device.is_null(), api.is_some(), "{}", codec.name());
}

/// Whichever video decoder is FFmpeg's pick, another is taken instead
/// just where the pick decodes on no GPU and another of its codec does
/// here: the first such, in FFmpeg's order.
#[hegel::test]
fn another_decoder_is_taken_just_where_the_pick_decodes_on_no_gpu_and_it_does(tc: TestCase) {
    let default = video_decoder(&tc);
    let on_gpu = |codec: &Codec| KINDS.iter().any(|&kind| supports(codec, kind));
    let here = |codec: &Codec| {
        (KINDS.iter()).any(|&kind| {
            supports(codec, kind) && decodes(codec.id(), kind) && DEVICES.device(kind).is_some()
        })
    };
    let want = (!on_gpu(&default))
        .then(|| {
            (video_decoders().into_iter())
                .map(|name| ffmpeg::decoder::find_by_name(name).unwrap())
                .filter(|codec| codec.id() == default.id() && codec.name() != default.name())
                .find(here)
        })
        .flatten();
    let instead = DEVICES.hardware_alternative(&default);
    if instead.is_some() {
        tc.event("another taken");
    }
    let name = |codec: Option<Codec>| codec.map(|codec| codec.name().to_owned());
    assert_eq!(name(instead), name(want), "for {}", default.name());
}

thread_local! {
    /// Frames of two sizes decoded on the GPU; none where nothing here
    /// decodes H.264 there.
    static GPU_FRAMES: OnceCell<Option<Vec<frame::Video>>> = const { OnceCell::new() };
}

/// Frames of two sizes, copied from the GPU one after another into the
/// same frame, some of its copies held elsewhere meanwhile: each copy is as
/// one into a new frame, and a copy held is never written over.
#[hegel::test]
fn a_gpu_frame_copied_into_the_last_ones_memory_is_as_one_copied_into_new(tc: TestCase) {
    GPU_FRAMES.with(|frames| {
        let frames = frames.get_or_init(|| {
            // Moved, as a GPU frame cloned is copied into memory that isn't
            // the GPU's.
            let mut frames = gpu_frames(&clip())?;
            frames.extend(gpu_frames(&bigger_clip())?);
            Some(frames)
        });
        let Some(frames) = frames else {
            static SAID: Once = Once::new();
            SAID.call_once(|| {
                test_skipped::skip(
                    test_skipped::Need::Gpu,
                    "no GPU here decoded H.264: there's none, or it refused",
                );
            });
            return;
        };
        let steps = tc.draw(
            gs::vecs(hegel::tuples!(
                gs::integers::<usize>().max_value(frames.len() - 1),
                gs::booleans()
            ))
            .min_size(1)
            .max_size(12),
        );
        let mut target = frame::Video::empty();
        let mut held: Vec<(frame::Video, Vec<Vec<u8>>)> = Vec::new();
        for (at, hold) in steps {
            let source = &frames[at];
            download(source, &mut target).unwrap();
            let mut fresh = frame::Video::empty();
            download(source, &mut fresh).unwrap();
            let said = |frame: &frame::Video| {
                // SAFETY: reading fields of a valid frame.
                let side_data = unsafe { (*frame.as_ptr()).nb_side_data };
                (
                    frame.format(),
                    frame.width(),
                    frame.height(),
                    frame.pts(),
                    side_data,
                )
            };
            assert_eq!(said(&target), said(&fresh));
            assert_eq!(rows(&target), rows(&fresh));
            for (copy, was) in &held {
                assert_eq!(&rows(copy), was, "a copy held written over");
            }
            if hold {
                // SAFETY: the frame is valid; the clone holds its pixels too.
                let copy = unsafe { frame::Video::wrap(ffi::av_frame_clone(target.as_ptr())) };
                let was = rows(&copy);
                held.push((copy, was));
            }
        }
    });
}

/// Whichever video decoder is FFmpeg's pick, none is taken instead of one
/// taken instead of it: that one decodes on a GPU.
#[hegel::test]
fn none_is_taken_instead_of_a_decoder_taken_instead(tc: TestCase) {
    let default = video_decoder(&tc);
    let Some(instead) = DEVICES.hardware_alternative(&default) else {
        return;
    };
    tc.event("another taken");
    assert!(
        DEVICES.hardware_alternative(&instead).is_none(),
        "for {}",
        instead.name()
    );
}

/// Whatever frame in memory it's given, of any clip, decoded or blank,
/// copying it from the GPU fails, into a frame blank or one in memory.
#[hegel::test(test_cases = 60)]
fn a_frame_in_memory_isnt_copied_from_the_gpu(tc: TestCase) {
    let path = tc.draw(gs::sampled_from(vec![clip(), bigger_clip()]));
    let (parameters, time_base, packets) = crate::testing::packets(&path);
    let setup = crate::testing::setup(&parameters, time_base);
    let pool = crate::pool::Pool::new(crate::pool::Policy::NONE);
    let mut decoder = Decoder::open(&pool, &parameters, false, setup).unwrap();
    let mut frames = crate::testing::decoded(&mut decoder, &packets, true);
    frames.push(frame::Video::empty());
    let pick = gs::integers::<usize>().max_value(frames.len() - 1);
    let source = tc.draw(&pick);
    let target = tc.draw(&pick);
    let mut target = frames[target].clone();
    let failed = download(&frames[source], &mut target).unwrap_err();
    assert!(matches!(failed, Error::Download(_)), "{failed}");
}
