use std::cell::Cell;

use ffmpeg::{ffi, frame};
use ffmpeg_next as ffmpeg;

use super::*;
use crate::pool::Policy;
use crate::testing::{clip, mjpeg_clip, packets, parameters};

/// A pool of its own doing as `policy` says, apart from others'.
fn pool(policy: Policy) -> &'static Pool {
    Box::leak(Box::new(Pool::new(policy)))
}

/// How many frames `decoder` decodes of `packets`.
fn decoded(decoder: &mut ffmpeg::decoder::Video, packets: &[ffmpeg::Packet]) -> usize {
    let mut frame = frame::Video::empty();
    let mut count = 0;
    for packet in packets {
        decoder.send_packet(packet).unwrap();
        while decoder.receive_frame(&mut frame).is_ok() {
            count += 1;
        }
    }
    decoder.send_eof().unwrap();
    while decoder.receive_frame(&mut frame).is_ok() {
        count += 1;
    }
    count
}

#[test]
fn opens_on_the_gpu_where_asked_and_it_can_its_threads_as_said_for_it() {
    let path = clip();
    let (parameters, _, packets) = packets(&path);
    let asked = Cell::new(None);
    let set_up = Cell::new(false);
    let threads = |on_gpu| {
        asked.set(Some(on_gpu));
        if on_gpu { 1 } else { 3 }
    };
    let opening = Opening {
        hardware: true,
        threads: &threads,
        set_up: &|_| set_up.set(true),
    };
    let (mut decoder, hardware) = open(&parameters, opening).unwrap();
    assert!(set_up.get(), "set up before it opens");
    assert_eq!(asked.get(), Some(hardware.is_some()));
    if let Some(hardware) = hardware {
        assert!(!hardware.only, "FFmpeg's own pick decodes H.264 on the GPU");
    } else {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
    }
    assert_eq!(decoded(&mut decoder, &packets), 50);

    let (mut decoder, hardware) = open(&parameters, opening.in_software()).unwrap();
    assert_eq!(hardware, None);
    assert_eq!(asked.get(), Some(false));
    assert_eq!(decoded(&mut decoder, &packets), 50);
}

#[test]
fn a_codec_the_gpu_cant_decode_opens_in_software_and_one_with_no_decoder_fails() {
    let path = mjpeg_clip();
    let (parameters, _, packets) = packets(&path);
    let opening = Opening {
        hardware: true,
        threads: &|_| 2,
        set_up: &|_| {},
    };
    let (mut decoder, hardware) = open(&parameters, opening).unwrap();
    assert_eq!(hardware, None);
    assert_eq!(decoded(&mut decoder, &packets), 50);

    let none = codec::Parameters::new();
    let failed = open(&none, opening).map(|_| ()).unwrap_err();
    assert_eq!(failed, Error::NoDecoder(codec::Id::None));
    assert_eq!(failed.to_string(), "there is no decoder for none");
}

#[test]
fn a_stream_whose_decoder_cant_open_fails_as_ffmpeg_says() {
    let parameters = parameters(&clip());
    // So H.264's decoder fails on extradata it can't read, not only warns.
    let strict = |context: &mut codec::context::Context| {
        // SAFETY: the context is valid and not yet opened.
        unsafe { (*context.as_mut_ptr()).err_recognition |= ffi::AV_EF_EXPLODE };
    };
    let opening = Opening {
        hardware: false,
        threads: &|_| 1,
        set_up: &strict,
    };
    assert!(open(&parameters, opening).is_ok());
    let broken =
        ffmpeg_safe::with_extradata(&parameters, &[1, 0xff, 0xff, 0xff, 0xff, 0xff]).unwrap();
    let failed = open(&broken, opening).map(|_| ()).unwrap_err();
    assert!(matches!(failed, Error::Open(_)), "{failed}");
    assert!(
        failed
            .to_string()
            .starts_with("opening the video decoder: "),
        "{failed}"
    );
}

#[test]
fn from_a_pool_one_it_keeps_is_taken_where_reused_alone() {
    let pool = pool(Policy::POOLED);
    let clip = parameters(&clip());
    let opening = Opening {
        hardware: true,
        threads: &|_| 1,
        set_up: &|_| {},
    };
    let (decoder, hardware, base) = open_pooled(pool, &clip, opening, true).unwrap();
    assert!(base.is_none(), "H.264 is of one layer");
    if hardware.is_none() {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    assert!(!decoder.reused());
    drop(decoder);
    assert_eq!(pool.counts(), (0, 1));
    let (fresh, ..) = open_pooled(pool, &clip, opening, false).unwrap();
    assert!(!fresh.reused(), "not where it isn't to be");
    let (kept, hardware, _) = open_pooled(pool, &clip, opening, true).unwrap();
    assert!(kept.reused());
    assert_eq!(hardware, fresh.hardware());
    // None's kept for software.
    let (software, hardware, _) = open_pooled(pool, &clip, opening.in_software(), true).unwrap();
    assert!(!software.reused() && hardware.is_none());
    drop((fresh, kept, software));
    pool.drain();
    assert_eq!(pool.stats().opened, 2, "on the GPU");
}

/// ProRes its container tags none for is tagged by its chroma, 4444's
/// for 4:4:4 and 422 HQ's for 4:2:2; ProRes tagged keeps its own, and
/// other codecs need none.
#[test]
fn untagged_prores_is_tagged_by_its_chroma() {
    use ffi::AVPixelFormat::*;
    let tag = |id: codec::Id, format: ffi::AVPixelFormat, tag: &[u8; 4]| {
        let mut parameters = codec::Parameters::new();
        // SAFETY: plain numbers of parameters of our own.
        unsafe {
            let raw = parameters.as_mut_ptr();
            (*raw).codec_type = ffi::AVMediaType::AVMEDIA_TYPE_VIDEO;
            (*raw).codec_id = id.into();
            (*raw).format = format as i32;
            (*raw).codec_tag = u32::from_le_bytes(*tag);
        }
        prores_tag(&parameters).map(u32::to_le_bytes)
    };
    let none = b"\0\0\0\0";
    for format in [AV_PIX_FMT_YUV444P12LE, AV_PIX_FMT_YUVA444P12LE] {
        assert_eq!(tag(codec::Id::PRORES, format, none), Some(*b"ap4h"));
    }
    assert_eq!(
        tag(codec::Id::PRORES, AV_PIX_FMT_YUV422P10LE, none),
        Some(*b"apch")
    );
    assert_eq!(tag(codec::Id::PRORES, AV_PIX_FMT_YUV411P, none), None);
    assert_eq!(tag(codec::Id::PRORES, AV_PIX_FMT_NONE, none), None);
    assert_eq!(
        tag(codec::Id::PRORES, AV_PIX_FMT_YUV422P10LE, b"apcn"),
        None,
        "tagged by its container"
    );
    assert_eq!(tag(codec::Id::H264, AV_PIX_FMT_YUV422P10LE, none), None);
}
