use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use ffmpeg::format::Pixel;

use super::*;

#[cfg(target_os = "macos")]
#[path = "hwaccel+macos.rs"]
mod macos;

#[test]
fn keeps_ffmpegs_pick_where_it_decodes_on_the_gpu_itself() {
    ffmpeg::init().unwrap();
    for id in [codec::Id::H264, codec::Id::HEVC, codec::Id::VP9] {
        let default = ffmpeg::decoder::find(id).unwrap();
        assert!(instead_of(&default).is_none(), "{}", default.name());
    }
    // Nor is there another to take for one with no hardware anywhere.
    let flac = ffmpeg::decoder::find(codec::Id::FLAC).unwrap();
    assert!(instead_of(&flac).is_none());
}

#[test]
fn takes_ffmpegs_own_av1_decoder_where_the_gpu_decodes_av1() {
    ffmpeg::init().unwrap();
    let names = |id| -> Vec<_> { decoders(id).map(|codec| codec.name().to_owned()).collect() };
    assert_eq!(names(codec::Id::AV1), ["libdav1d", "av1"]);
    // Not its encoders.
    assert_eq!(names(codec::Id::HEVC), ["hevc"]);
    let default = ffmpeg::decoder::find(codec::Id::AV1).unwrap();
    assert_eq!(default.name(), "libdav1d");
    let gpu = KINDS
        .iter()
        .any(|&kind| decodes(codec::Id::AV1, kind) && device(kind).is_some());
    let instead = instead_of(&default);
    assert_eq!(
        instead.map(|codec| codec.name().to_owned()).as_deref(),
        gpu.then_some("av1")
    );
    if let Some(codec) = instead {
        assert!(codec.is_decoder() && codec.id() == codec::Id::AV1);
    }
}

/// Frames of H.264 decoded on the GPU, as many as it has; none where
/// nothing here decodes it, as in a container with no GPU.
fn gpu_frames() -> Option<Vec<frame::Video>> {
    let path = crate::ui::testing::fixture("clip.mp4");
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    let index = stream.index();
    let mut context = codec::context::Context::from_parameters(stream.parameters()).unwrap();
    let codec = ffmpeg::decoder::find(codec::Id::H264).unwrap();
    attach(&mut context, &codec)?;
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

/// Whether a buffer `own` made was let go.
static LET_GO: AtomicBool = AtomicBool::new(false);

/// `frame`'s pixels in a buffer of the test's, over the same memory, which
/// lets go of that memory as it's let go, saying so in `LET_GO`.
fn own(frame: &mut frame::Video) {
    unsafe extern "C" fn let_go(memory: *mut c_void, _: *mut u8) {
        LET_GO.store(true, Ordering::SeqCst);
        let mut memory = memory.cast::<ffi::AVBufferRef>();
        // SAFETY: the reference `own` took over.
        unsafe { ffi::av_buffer_unref(&mut memory) };
    }
    // SAFETY: a frame of FFmpeg's, its pixels all in its first buffer,
    // whose reference the new one takes over.
    unsafe {
        let frame = frame.as_mut_ptr();
        assert!((*frame).buf[1].is_null(), "its pixels in one buffer");
        let memory = (*frame).buf[0];
        let own = ffi::av_buffer_create(
            (*memory).data,
            (*memory).size,
            Some(let_go),
            memory.cast(),
            0,
        );
        assert!(!own.is_null());
        (*frame).buf[0] = own;
    }
}

#[test]
fn a_gpu_frame_is_copied_into_the_last_ones_memory_where_it_fits() {
    let Some(frames) = gpu_frames() else {
        skipped::skip(skipped::Need::Gpu, "nothing here decodes H.264 on a GPU");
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

/// A frame in memory's two planes, as NV12's are, row by row.
fn rows(frame: &frame::Video) -> Vec<Vec<u8>> {
    let width = frame.width() as usize;
    (0..2)
        .flat_map(|index| {
            let (pixels, stride) = ffmpeg_safe::plane(frame, index).unwrap();
            pixels.chunks(stride).map(move |row| row[..width].to_vec())
        })
        .collect()
}

#[test]
fn a_frame_holds_room_for_a_gpu_frame_of_its_size_and_format_alone() {
    let Some(frames) = gpu_frames() else {
        skipped::skip(skipped::Need::Gpu, "nothing here decodes H.264 on a GPU");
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
