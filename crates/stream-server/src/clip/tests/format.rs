use ffmpeg::packet::Flags;

use super::*;
use crate::clip::tests::Bytes;

#[test]
fn a_formats_extensions_are_read_as_that_format() {
    for format in ClipFormat::ALL {
        for video in [true, false] {
            let extension = format.extension(video);
            assert_eq!(ClipFormat::of_extension(extension), Some(format));
            let upper = extension.to_uppercase();
            assert_eq!(ClipFormat::of_extension(&upper), Some(format));
        }
    }
    assert_eq!(ClipFormat::of_extension("m4v"), Some(ClipFormat::Mp4));
    for other in ["", "avi", "mp3", "mp4 ", "webm"] {
        assert_eq!(ClipFormat::of_extension(other), None, "{other}");
    }
}

/// A track of a codec, with parameters that a muxer takes.
fn track(id: codec::Id, medium: ffmpeg::media::Type) -> NewTrack {
    let mut parameters = codec::Parameters::new();
    // SAFETY: the parameters are this test's own, with plain numbers set.
    unsafe {
        let raw = &mut *parameters.as_mut_ptr();
        raw.codec_type = medium.into();
        raw.codec_id = id.into();
        raw.width = 640;
        raw.height = 360;
        raw.sample_rate = 48_000;
        raw.frame_size = 1024;
        raw.ch_layout.nb_channels = 2;
        raw.format = 0;
    }
    NewTrack {
        parameters,
        time_base: Rational(1, 1000),
        frame_rate: None,
        pixels: None,
        disposition: Disposition::empty(),
        tags: Vec::new(),
    }
}

#[test]
fn each_format_says_which_tracks_it_holds() {
    use ffmpeg::codec::Id;
    use ffmpeg::media::Type;
    crate::init();
    for (id, medium, holds) in [
        (Id::PRORES, Type::Video, [false, true, true]),
        (Id::VP9, Type::Video, [true, false, true]),
        (Id::HUFFYUV, Type::Video, [false, false, true]),
        (Id::TRUEHD, Type::Audio, [false, false, true]),
        (Id::WMAV2, Type::Audio, [false, false, true]),
        (Id::SUBRIP, Type::Subtitle, [false, false, true]),
        (Id::HDMV_PGS_SUBTITLE, Type::Subtitle, [false, false, true]),
        (Id::MOV_TEXT, Type::Subtitle, [true, true, false]),
        (Id::None, Type::Subtitle, [false, false, false]),
    ] {
        let track = track(id, medium);
        assert_eq!(
            ClipFormat::ALL.map(|format| format.holds(&track)),
            holds,
            "{id:?} in MP4, MOV and MKV"
        );
    }
}

/// A packet with `data`, decoded at `dts` and shown at `pts`.
fn packet(data: &[u8], (dts, pts): (i64, i64), flags: Flags) -> Packet {
    let mut packet = Packet::copy(data);
    packet.set_dts(Some(dts));
    packet.set_pts(Some(pts));
    packet.set_duration(1);
    packet.set_flags(flags);
    packet
}

/// The packets of an MP4 that `packets` are written to, their times in
/// milliseconds: when each is decoded and shown, whether players leave it
/// out, and what is in it.
fn written(packets: impl IntoIterator<Item = Packet>) -> Vec<(f64, f64, bool, Vec<u8>)> {
    crate::init();
    let bytes = Bytes::default();
    let track = track(codec::Id::MPEG4, ffmpeg::media::Type::Video);
    let about = About::default();
    let mut writer = Writer::new(ClipFormat::Mp4, bytes.clone(), [&track], &about).unwrap();
    for packet in packets {
        writer.write(packet, 0).unwrap();
    }
    writer.finish().unwrap();
    let bytes = Cursor::new(bytes.0.lock().unwrap().get_ref().clone());
    let io = StreamIo::from_read_seek(bytes).unwrap();
    let mut input = format::input_from_stream(io, None, None).unwrap();
    let ms = f64::from(input.stream(0).unwrap().time_base()) * 1000.0;
    let at = |time: Option<i64>| time.unwrap() as f64 * ms;
    (input.packets())
        .map(|(_, packet)| {
            // SAFETY: the packet is valid, and this is one of its plain numbers.
            let flags = unsafe { (*packet.as_ptr()).flags };
            let hidden = flags & ffi::AV_PKT_FLAG_DISCARD != 0;
            let data = packet.data().unwrap_or_default().to_vec();
            (at(packet.dts()), at(packet.pts()), hidden, data)
        })
        .collect()
}

/// The flag of a packet that its file hides.
const HIDDEN: Flags = Flags::from_bits_retain(ffi::AV_PKT_FLAG_DISCARD);

#[test]
fn packets_at_the_same_time_or_with_nothing_in_them_do_not_stop_a_clip() {
    let packets = [
        packet(b"one", (0, 0), Flags::KEY),
        packet(b"two", (40, 40), Flags::empty()),
        packet(b"", (60, 60), Flags::empty()),
        packet(b"three", (40, 40), Flags::empty()),
        packet(b"four", (80, 80), Flags::empty()),
    ];
    let read = written(packets);
    let data: Vec<&[u8]> = read.iter().map(|(.., data)| data.as_slice()).collect();
    assert_eq!(data, [&b"one"[..], b"two", b"three", b"four"]);
    assert!(read.is_sorted_by(|a, b| a.0 < b.0), "{read:?}");
    assert!(read.iter().all(|(dts, pts, ..)| pts >= dts), "{read:?}");
}

/// Such as the end that a phone cut off, which stays in the file.
#[test]
fn what_the_file_hides_at_its_end_stays_hidden_in_a_clip() {
    let read = written([
        packet(b"one", (0, 0), Flags::KEY),
        packet(b"two", (40, 40), Flags::empty()),
        packet(b"three", (80, 80), HIDDEN),
        packet(b"four", (120, 120), HIDDEN),
    ]);
    let hidden: Vec<bool> = read.iter().map(|&(_, _, hidden, _)| hidden).collect();
    assert_eq!(hidden, [false, false, true, true]);
}
