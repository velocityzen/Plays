use super::tests::{every_step, seeks_show_their_own_frames, session, video};
use super::*;
use crate::contents::Contents;
use crate::decoder::MediaInfo;
use crate::decoder::shared::Shared;
use crate::testing::ignored;

/// HEVC whose keyframes after its first, an IDR, are CRAs, each with
/// leading pictures that refer to the GOP before it: seeks back and forth
/// across them, from each to each, show only frames of where they land, as
/// software decodes them from there, and keep the decoder as it was, their
/// leading pictures passed over.
#[test]
fn seeks_back_and_forth_across_hevcs_idr_and_cras_keep_the_decoder_and_show_nothing_from_before() {
    let Some(path) = ignored("4K60p.mov") else {
        return;
    };
    let (stream, packets) = video(&path);
    let keys: Vec<usize> = (0..packets.len())
        .filter(|&at| packets[at].is_key())
        .take(3)
        .collect();
    assert_eq!(keys.len(), 3);
    let Some(kept) =
        seeks_show_their_own_frames(&stream, &packets, &keys, &every_step(keys.len()), 10)
    else {
        return;
    };
    if cfg!(target_os = "macos") {
        assert!(kept.iter().all(|&kept| kept), "{kept:?}");
    }
}

#[test]
fn prores_raw_says_what_it_develops_into_once_a_frame_has() {
    use crate::details::VideoDetails;
    use subtitles::{Matrix, YCbCr};
    let Some(path) = crate::testing::ignored("prores/Filmplusgear-ProRes-RAW-testfiles-6.mov")
    else {
        return;
    };
    let (stream, packets) = first_frame(&path);
    let mut decoder = VideoDecoder::new(&stream, None, false).unwrap();
    let (shared, mut contents) = Contents::of(Shared::new(None, 1.0));
    let shared = Arc::new(shared);
    let info = MediaInfo {
        video_details: Some(VideoDetails::of(&decoder.decoder)),
        ..MediaInfo::default()
    };
    shared.opened(info, None);
    let mut details = || contents.info_now().video_details.clone().unwrap();
    assert_eq!(details().developed, None);
    assert!(!details().hdr(), "a mosaic, as it's stored");
    let session = session(&shared);
    for packet in &packets {
        decoder.decode(packet, &session);
    }
    decoder.finish(&session);
    let shown = shared.frames().unwrap().len();
    assert_eq!(shown, 1);
    let developed = details().developed.expect("said once a frame develops");
    assert_eq!((developed.width, developed.height), (4096, 2160));
    assert_eq!((developed.transfer, developed.max_cll), ("smpte2084", 2384));
    assert!(details().hdr());
    let ycbcr = YCbCr {
        matrix: Matrix::Bt2020,
        full_range: false,
    };
    assert_eq!(details().ycbcr, Some(ycbcr));
}

/// `path`'s video stream, and the packet of its first frame.
fn first_frame(path: &std::path::Path) -> (StreamInfo, Vec<Packet>) {
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let stream = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Video).unwrap());
    let packets = input
        .packets()
        .filter(|(s, _)| s.index() == stream.index)
        .map(|(_, packet)| packet)
        .take(1)
        .collect();
    (stream, packets)
}

#[test]
fn prores_raw_develops_on_the_gpu_with_hardware_decoding_on() {
    use crate::details::VideoDetails;
    let Some(path) = crate::testing::ignored("prores/Filmplusgear-ProRes-RAW-testfiles-6.mov")
    else {
        return;
    };
    let (stream, packets) = first_frame(&path);
    for hardware in [true, false] {
        let mut decoder = VideoDecoder::new(&stream, None, hardware).unwrap();
        let (shared, mut contents) = Contents::of(Shared::new(None, 1.0));
        let shared = Arc::new(shared);
        let info = MediaInfo {
            video_details: Some(VideoDetails::of(&decoder.decoder)),
            ..MediaInfo::default()
        };
        shared.opened(info, None);
        let session = session(&shared);
        for packet in &packets {
            decoder.decode(packet, &session);
        }
        decoder.finish(&session);
        let frames = shared.frames().unwrap();
        assert_eq!(frames.len(), 1);
        // Its mosaic handed over to develop as it's drawn, or developed.
        let Picture::Frame(frame) = &frames[0].picture else {
            panic!("a frame for the GPU");
        };
        #[cfg(target_os = "macos")]
        let mosaic = frame.is_raw();
        #[cfg(not(target_os = "macos"))]
        let mosaic = frame.raw.is_some();
        assert_eq!(mosaic, hardware, "hardware decoding {hardware}");
        assert_eq!(frame.size(), (4096, 2160));
        drop(frames);
        let info = contents.info_now();
        assert_eq!(info.video_size, Some((4096, 2160)));
        let developed = info.video_details.clone().unwrap().developed.unwrap();
        assert_eq!((developed.width, developed.height), (4096, 2160));
    }
}
