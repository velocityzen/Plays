use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

#[cfg(target_os = "macos")]
#[path = "lib+macos.rs"]
mod macos;

#[test]
fn a_panic_says_its_message_or_that_it_gave_none() {
    // What `panic!` gives, with a message and with one formatted, and
    // what `panic_any` can.
    let payloads: [(Box<dyn Any + Send>, &str); 3] = [
        (Box::new("out of frames"), "out of frames"),
        (Box::new(format!("{} frames", 3)), "3 frames"),
        (Box::new(42_u32), "for no reason it gave"),
    ];
    for (payload, said) in payloads {
        assert_eq!(panic_message(&*payload), said);
    }
}

/// Whatever a file or a device is called, a thread can be named for it.
#[test]
fn a_thread_is_named_for_a_name_but_its_zeros() {
    for (name, called) in [
        ("clip.mp4", "decode clip.mp4"),
        ("a\0b.mp4\0", "decode ab.mp4"),
        ("\0", "decode "),
    ] {
        assert_eq!(thread_name("decode", name), called);
        let named = std::thread::Builder::new().name(thread_name("decode", name));
        named.spawn(|| ()).unwrap().join().unwrap();
    }
}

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

/// Whether a buffer `own` made was let go.
pub(super) static LET_GO: AtomicBool = AtomicBool::new(false);

/// `frame`'s pixels in a buffer of the test's, over the same memory, which
/// lets go of that memory as it's let go, saying so in `LET_GO`.
pub(super) fn own(frame: &mut frame::Video) {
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
