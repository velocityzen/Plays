//! Frames a GPU decoded.

use super::tests::{LET_GO, own};
use std::sync::atomic::Ordering;

use ffmpeg::format::Pixel;

use super::*;

#[test]
fn a_gpu_frame_is_copied_into_the_last_ones_memory_where_it_fits() {
    let Some(frames) = gpu_frames(&crate::testing::clip()) else {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "no GPU here decoded H.264: there's none, or it refused",
        );
        return;
    };
    // SAFETY: reading fields of valid frames.
    let pixels = |frame: &frame::Video| unsafe { (*frame.as_ptr()).data[0] };
    let side_data = |frame: &frame::Video| {
        // SAFETY: reading a field of a valid frame.
        unsafe { (*frame.as_ptr()).nb_side_data }
    };
    let mut target = frame::Video::empty();
    download(&frames[0], &mut target).unwrap();
    own(&mut target);
    download(&frames[1], &mut target).unwrap();
    assert!(!LET_GO.load(Ordering::SeqCst), "its own again");
    assert_eq!(
        side_data(&target),
        side_data(&frames[1]),
        "only the frame's"
    );
    // As a fresh one has it.
    let mut fresh = frame::Video::empty();
    download(&frames[1], &mut fresh).unwrap();
    assert_eq!(rows(&target), rows(&fresh));
    // Held elsewhere too: not written over.
    // SAFETY: the frame is valid; the clone holds its pixels too.
    let held = unsafe { frame::Video::wrap(ffi::av_frame_clone(target.as_ptr())) };
    download(&frames[2], &mut target).unwrap();
    assert_ne!(pixels(&target), pixels(&held));
    assert_eq!(rows(&held), rows(&fresh));
}

#[test]
fn a_frame_holds_room_for_a_gpu_frame_of_its_size_and_format_alone() {
    let Some(frames) = gpu_frames(&crate::testing::clip()) else {
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "no GPU here decoded H.264: there's none, or it refused",
        );
        return;
    };
    let source = &frames[0];
    let mut target = frame::Video::empty();
    assert!(!holds_room_for(&target, source), "an empty one");
    download(source, &mut target).unwrap();
    assert!(holds_room_for(&target, source));
    let (format, width, height) = (target.format(), target.width(), target.height());
    let made = |format, width, height| frame::Video::new(format, width, height);
    assert!(
        holds_room_for(&made(format, width, height), source),
        "a new one"
    );
    assert!(
        !holds_room_for(&made(format, width / 2, height), source),
        "narrower"
    );
    assert!(
        !holds_room_for(&made(format, width, height / 2), source),
        "shorter"
    );
    let other = if format == Pixel::NV12 {
        Pixel::P010LE
    } else {
        Pixel::NV12
    };
    assert!(
        !holds_room_for(&made(other, width, height), source),
        "another format"
    );
    // Copied from memory, there's no GPU frame to make room for.
    assert!(
        !holds_room_for(&made(format, width, height), &target),
        "from memory"
    );
}

/// Frames of the H.264 file at `path` decoded on the GPU, as many as it
/// has; none where nothing here decodes it, as in a container with no GPU.
#[test]
fn the_system_says_the_gpu_decodes_what_it_decodes_there() {
    let devices = Devices::default();
    // FFmpeg decodes MPEG-4 Part 2 with VideoToolbox, but the system is
    // asked only of the codecs another Plays is told of.
    assert!(
        !devices.hardware_decodes(codec::Id::MPEG4),
        "not asked, not said"
    );
    assert!(
        !devices.hardware_decodes(codec::Id::PRORES),
        "asked of by its kinds"
    );
    let says = devices.hardware_decodes(codec::Id::H264);
    if gpu_frames(&crate::testing::clip()).is_none() {
        // Said, and not decoded there: refused, or said wrongly.
        if test_skipped::gpu_refused(says) {
            return;
        }
        test_skipped::skip(
            test_skipped::Need::Gpu,
            "nothing here decodes H.264 on a GPU",
        );
        return;
    }
    let input = ffmpeg_safe::input_file(&crate::testing::clip()).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    let mut context = codec::context::Context::from_parameters(stream.parameters()).unwrap();
    let codec = ffmpeg::decoder::find(codec::Id::H264).unwrap();
    match devices.attach(&mut context, &codec) {
        Some("VideoToolbox" | "VA-API") => assert!(says),
        // CUDA and VDPAU say nothing before decoding.
        _ => test_skipped::skip(test_skipped::Need::Gpu, "no GPU here says what it decodes"),
    }
}

/// Each kind of ProRes the system says the GPU decodes is one that a real
/// file of decodes there, and each it says it doesn't decodes elsewhere.
#[test]
fn the_system_says_the_gpu_decodes_each_kind_of_prores_that_decodes_there() {
    let devices = Devices::default();
    if !devices.hardware_decodes(codec::Id::H264) {
        test_skipped::skip(test_skipped::Need::Gpu, "no GPU here says what it decodes");
        return;
    }
    for (name, kind) in crate::testing::PRORES {
        let Some(path) = crate::testing::ignored(name) else {
            continue;
        };
        let (says, decodes) = (
            devices.prores_hardware_decodes(kind),
            decodes_on_the_gpu(&path),
        );
        // Said, and not decoded there: refused, or said wrongly.
        if test_skipped::gpu_refused(says && !decodes) {
            continue;
        }
        assert_eq!(says, decodes, "{kind:?}");
    }
}

/// Whether the first pictures of the file at `path` decode on the GPU.
fn decodes_on_the_gpu(path: &std::path::Path) -> bool {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    let index = stream.index();
    let mut context = codec::context::Context::from_parameters(stream.parameters()).unwrap();
    let Some(codec) = ffmpeg::decoder::find(stream.parameters().id()) else {
        return false;
    };
    if (Devices::default().attach(&mut context, &codec)).is_none() {
        return false;
    }
    let Ok(mut decoder) = context.decoder().video() else {
        return false;
    };
    let packets = input
        .packets()
        .filter(|(stream, _)| stream.index() == index)
        .take(3);
    let mut frame = frame::Video::empty();
    for (_, packet) in packets {
        if decoder.send_packet(&packet).is_err() {
            return false;
        }
        while decoder.receive_frame(&mut frame).is_ok() {
            if is_hardware_frame(&frame) {
                return true;
            }
        }
    }
    // Those its threads still hold.
    decoder.send_eof().ok();
    while decoder.receive_frame(&mut frame).is_ok() {
        if is_hardware_frame(&frame) {
            return true;
        }
    }
    false
}

pub(super) fn gpu_frames(path: &std::path::Path) -> Option<Vec<frame::Video>> {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    let index = stream.index();
    let mut context = codec::context::Context::from_parameters(stream.parameters()).unwrap();
    let codec = ffmpeg::decoder::find(codec::Id::H264).unwrap();
    Devices::default().attach(&mut context, &codec)?;
    let mut decoder = context.decoder().video().unwrap();
    let mut frames = Vec::new();
    let packets = input
        .packets()
        .filter(|(stream, _)| stream.index() == index);
    for (_, packet) in packets {
        decoder.send_packet(&packet).unwrap();
        let mut frame = frame::Video::empty();
        while decoder.receive_frame(&mut frame).is_ok() {
            frames.push(std::mem::replace(&mut frame, frame::Video::empty()));
        }
    }
    frames.retain(is_hardware_frame);
    (frames.len() >= 3).then_some(frames)
}

/// A frame in memory's two planes, as NV12's are, row by row.
pub(super) fn rows(frame: &frame::Video) -> Vec<Vec<u8>> {
    let width = frame.width() as usize;
    (0..2)
        .flat_map(|index| {
            let (pixels, stride) = ffmpeg_safe::plane(frame, index).unwrap();
            pixels.chunks(stride).map(move |row| row[..width].to_vec())
        })
        .collect()
}
