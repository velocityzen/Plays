use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

#[cfg(target_os = "macos")]
#[path = "lib+macos.rs"]
mod macos;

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
    let devices = Devices::default();
    for id in [codec::Id::H264, codec::Id::HEVC, codec::Id::VP9] {
        let default = ffmpeg::decoder::find(id).unwrap();
        assert!(
            devices.hardware_alternative(&default).is_none(),
            "{}",
            default.name()
        );
    }
    // Nor is there another to take for one with no hardware anywhere.
    let flac = ffmpeg::decoder::find(codec::Id::FLAC).unwrap();
    assert!(devices.hardware_alternative(&flac).is_none());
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
    let devices = Devices::default();
    let gpu = KINDS
        .iter()
        .any(|&kind| decodes(codec::Id::AV1, kind) && devices.device(kind).is_some());
    let instead = devices.hardware_alternative(&default);
    assert_eq!(
        instead.map(|codec| codec.name().to_owned()).as_deref(),
        gpu.then_some("av1")
    );
    if let Some(codec) = instead {
        assert!(codec.is_decoder() && codec.id() == codec::Id::AV1);
    }
}

/// In a process of its own, told to do without the GPU, no device is there
/// to decode on, though one opens here otherwise.
#[test]
fn told_to_do_without_the_gpu_nothing_decodes_there() {
    if std::env::var_os(NO_GPU_DECODING).is_none() {
        let tests = module_path!().split_once("::").unwrap().1;
        let name = format!("{tests}::told_to_do_without_the_gpu_nothing_decodes_there");
        let ran = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name])
            .env(NO_GPU_DECODING, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success(), "{said}");
        assert!(said.contains("1 passed"), "{said}");
        return;
    }
    let devices = Devices::default();
    assert!(KINDS.iter().all(|&kind| devices.device(kind).is_none()));
    for id in [
        codec::Id::H264,
        codec::Id::HEVC,
        codec::Id::VP9,
        codec::Id::AV1,
    ] {
        assert!(!devices.hardware_decodes(id), "{id:?}");
    }
}

/// Two sets of devices share none, and a decoder goes on once the set its
/// device is of is gone.
#[test]
fn each_set_opens_devices_of_its_own_and_its_decoders_keep_them() {
    let (parameters, _, packets) = crate::testing::packets(&crate::testing::clip());
    let (one, other) = (Devices::default(), Devices::default());
    let opened = |devices: &Devices| KINDS.iter().find_map(|&kind| devices.device(kind));
    let Some(first) = opened(&one) else {
        test_skipped::skip(test_skipped::Need::Gpu, "no GPU here to decode on");
        return;
    };
    assert_eq!(opened(&one), Some(first), "opened once");
    assert_ne!(opened(&other), Some(first));
    let opening = Opening {
        devices: Some(&one),
        threads: &|_| 1,
        set_up: &|_| {},
    };
    let (mut decoder, _) = open(&parameters, opening).unwrap();
    drop(one);
    let mut frame = frame::Video::empty();
    decoder.send_packet(&packets[0]).unwrap();
    decoder.send_eof().unwrap();
    assert!(decoder.receive_frame(&mut frame).is_ok());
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
