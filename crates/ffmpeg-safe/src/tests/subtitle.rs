use std::borrow::Cow;
use std::ffi::CStr;
use std::ptr;

use ffmpeg_next::codec::subtitle::{Ass, Rect, Text};
use ffmpeg_next::{Packet, Rational, Subtitle, codec, decoder, ffi};

use encoding_rs::{KOI8_R, UTF_8, UTF_16LE, WINDOWS_1251};

use super::{
    SubtitleText, ass_line, block_addition, cue_settings, encoding_of, fitted_to_height,
    has_durations, is_shown_until_next, subtitle_decoder, subtitle_position,
};

/// What `text` reads of a rect holding `ass` as its ASS line and `text`
/// as its plain text, as a decoder leaves it, null where none; and what
/// `ass_line` reads of it.
fn read(
    track: &mut SubtitleText,
    ass: Option<&CStr>,
    text: Option<&CStr>,
) -> (String, String, String) {
    let pointer =
        |text: Option<&CStr>| text.map_or(ptr::null_mut(), |text| text.as_ptr().cast_mut());
    // SAFETY: a rect is numbers and pointers, all of them zero or null as
    // FFmpeg allocates it.
    let mut rect: ffi::AVSubtitleRect = unsafe { std::mem::zeroed() };
    rect.ass = pointer(ass);
    rect.text = pointer(text);
    // SAFETY: the rect, and the text it points to, live till both are read.
    let (ass, plain) = unsafe { (Ass::wrap(&rect), Text::wrap(&rect)) };
    (
        track.ass(&ass).into_owned(),
        track.plain(&plain).into_owned(),
        ass_line(&ass).into_owned(),
    )
}

#[test]
fn reads_a_rects_text() {
    let line = "0,0,Default,,0,0,0,,Grüße";
    assert_eq!(
        read(
            &mut SubtitleText::default(),
            Some(c"0,0,Default,,0,0,0,,Grüße"),
            Some(c"Hello, world")
        ),
        (line.into(), "Hello, world".into(), line.into())
    );
}

#[test]
fn a_tracks_text_that_isnt_utf8_is_read_in_the_encoding_it_looks_to_be_in() {
    let mut track = SubtitleText::default();
    // Windows-1251, then Latin-1 as Windows-1251 reads it, as a track is
    // in one encoding.
    let (russian, _, lossy) = read(
        &mut track,
        Some(c"\xcf\xf0\xe8\xe2\xe5\xf2, \xea\xe0\xea \xe4\xe5\xeb\xe0?"),
        None,
    );
    assert_eq!(russian, "Привет, как дела?");
    assert!(lossy.contains('\u{fffd}'), "{lossy}");
    let (_, plain, _) = read(
        &mut track,
        None,
        Some(c"\xc4\xe0, \xf1\xef\xe0\xf1\xe8\xe1\xee"),
    );
    assert_eq!(plain, "Да, спасибо");
    let mut latin = SubtitleText::default();
    let (german, ..) = read(&mut latin, Some(c"Gr\xfc\xdfe aus K\xf6ln"), None);
    assert_eq!(german, "Grüße aus Köln");
}

#[test]
fn a_utf8_tracks_bytes_that_arent_are_replaced() {
    let mut track = SubtitleText::default();
    read(&mut track, Some(c"Grüße"), None);
    // Latin-1, and a sequence cut short.
    assert_eq!(
        read(&mut track, Some(c"Gr\xfc\xdfe"), Some(c"\xe2\x82 world")),
        (
            "Gr\u{fffd}\u{fffd}e".into(),
            "\u{fffd} world".into(),
            "Gr\u{fffd}\u{fffd}e".into()
        )
    );
}

#[test]
fn a_rect_without_text_reads_as_empty() {
    assert_eq!(
        read(&mut SubtitleText::default(), None, None),
        (String::new(), String::new(), String::new())
    );
}

/// Codec parameters of subtitles in `id`'s codec.
fn parameters(id: ffi::AVCodecID) -> codec::Parameters {
    let mut parameters = codec::Parameters::new();
    // SAFETY: the parameters are ours; these are FFmpeg's numbers.
    unsafe {
        let raw = parameters.as_mut_ptr();
        (*raw).codec_type = ffi::AVMediaType::AVMEDIA_TYPE_SUBTITLE;
        (*raw).codec_id = id;
    }
    parameters
}

/// Codec parameters of SubRip text.
fn subrip() -> codec::Parameters {
    parameters(ffi::AVCodecID::AV_CODEC_ID_SUBRIP)
}

/// The encoding `decoder` converts its text from, how (FFmpeg's
/// `FF_SUB_CHARENC_MODE`), and the time base it takes packets in.
fn converting(decoder: &decoder::Subtitle) -> (Option<String>, i32, Rational) {
    // SAFETY: the decoder is open while borrowed; its encoding is null or a
    // terminated string it keeps.
    unsafe {
        let raw = decoder.as_ptr();
        let encoding = (*raw).sub_charenc;
        (
            (!encoding.is_null()).then(|| CStr::from_ptr(encoding).to_string_lossy().into_owned()),
            (*raw).sub_charenc_mode,
            (*raw).pkt_timebase.into(),
        )
    }
}

/// `FF_SUB_CHARENC_MODE_PRE_DECODER` and `FF_SUB_CHARENC_MODE_IGNORE`.
const CONVERTED: i32 = 1;
const AS_IT_IS: i32 = 2;

#[test]
fn a_subtitle_decoder_converts_from_its_encoding_where_ffmpeg_can() {
    let time_base = Rational::new(1, 1000);
    let open =
        |encoding| converting(&subtitle_decoder(&subrip(), time_base, encoding, None).unwrap());
    assert_eq!(
        open(Some("WINDOWS-1252")),
        (Some("WINDOWS-1252".to_owned()), CONVERTED, time_base)
    );
    assert_eq!(
        open(Some("no such encoding")),
        (None, AS_IT_IS, time_base),
        "as it is"
    );
    assert_eq!(open(None), (None, AS_IT_IS, time_base));
    let none = codec::Parameters::new();
    assert!(subtitle_decoder(&none, time_base, None, None).is_err());
}

/// A packet of CEA-608 byte pairs for the first field at `pts`, each byte
/// given its odd parity.
fn captions(pairs: &[[u8; 2]], pts: i64) -> Packet {
    let odd = |byte: u8| {
        if byte.count_ones().is_multiple_of(2) {
            byte | 0x80
        } else {
            byte
        }
    };
    let data: Vec<u8> = pairs
        .iter()
        .flat_map(|&[hi, lo]| [0xfc, odd(hi), odd(lo)])
        .collect();
    let mut packet = Packet::copy(&data);
    packet.set_pts(Some(pts));
    packet
}

#[test]
fn only_pgs_canvases_are_fitted_to_the_pictures_height() {
    assert!(fitted_to_height(codec::Id::HDMV_PGS_SUBTITLE));
    for stretched in [
        codec::Id::DVD_SUBTITLE,
        codec::Id::DVB_SUBTITLE,
        codec::Id::XSUB,
    ] {
        assert!(!fitted_to_height(stretched), "{stretched:?}");
    }
}

#[test]
fn a_text_files_lines_are_given_their_lengths_but_matroskas_and_pictures_arent() {
    for (format, id, given) in [
        ("srt", codec::Id::SUBRIP, true),
        ("webvtt", codec::Id::WEBVTT, true),
        ("ass", codec::Id::ASS, true),
        ("microdvd", codec::Id::MICRODVD, true),
        ("mov,mp4,m4a,3gp,3g2,mj2", codec::Id::MOV_TEXT, true),
        ("matroska,webm", codec::Id::SUBRIP, false),
        ("matroska,webm", codec::Id::ASS, false),
        ("sup", codec::Id::HDMV_PGS_SUBTITLE, false),
        ("vobsub", codec::Id::DVD_SUBTITLE, false),
        ("mpegts", codec::Id::DVB_SUBTITLE, false),
    ] {
        assert_eq!(has_durations(format, id), given, "{format}, {id:?}");
    }
}

#[test]
fn a_caption_is_given_as_it_shows_till_the_next() {
    assert!(is_shown_until_next(codec::Id::EIA_608));
    assert!(!is_shown_until_next(codec::Id::SUBRIP));
    let eia_608 = parameters(ffi::AVCodecID::AV_CODEC_ID_EIA_608);
    let mut decoder = subtitle_decoder(&eia_608, Rational::new(1, 1000), None, None).unwrap();
    // Loading a caption, on row 15, HI, then its end, which shows it.
    let shown = captions(&[[0x14, 0x20], [0x14, 0x70], *b"HI", [0x14, 0x2f]], 1000);
    let mut subtitle = Subtitle::new();
    assert!(decoder.decode(&shown, &mut subtitle).unwrap());
    let lines: Vec<_> = subtitle
        .rects()
        .filter_map(|rect| match rect {
            Rect::Ass(line) => Some(ass_line(&line).into_owned()),
            _ => None,
        })
        .collect();
    let end = subtitle.end();
    // SAFETY: frees what the decoder allocated for the subtitle.
    unsafe { ffi::avsubtitle_free(subtitle.as_mut_ptr()) };
    assert_eq!(end, u32::MAX);
    assert_eq!(lines, [r"0,0,Default,,0,0,0,,{\an7}{\pos(38,243)}HI"]);
}

#[test]
fn a_webvtt_cues_settings_are_read_from_its_packet() {
    let path =
        std::env::temp_dir().join(format!("ffmpeg-safe-settings-{}.vtt", std::process::id()));
    let mut vtt = b"WEBVTT\n\n00:00.000 --> 00:01.000 line:0 position:10%\nUp\n\n\
                    00:01.000 --> 00:02.000\nPlain\n\n\
                    00:02.000 --> 00:03.000 align:"
        .to_vec();
    vtt.extend(b"\xffend\nOdd\n\n");
    std::fs::write(&path, vtt).unwrap();
    let mut input = crate::input_file(&path).expect("the file");
    let settings: Vec<Option<String>> = input
        .packets()
        .map(|(_, packet)| cue_settings(&packet).map(|settings| settings.into_owned()))
        .collect();
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        settings,
        [
            Some("line:0 position:10%".to_owned()),
            None,
            Some("align:\u{fffd}end".to_owned()),
        ]
    );
}

#[test]
fn a_subtitle_decoder_told_no_encoding_gives_text_that_isnt_utf8_as_it_is() {
    let time_base = Rational::new(1, 1000);
    let mut decoder = subtitle_decoder(&subrip(), time_base, None, None).unwrap();
    let mut packet = Packet::copy(b"\xcf\xf0\xe8\xe2\xe5\xf2");
    packet.set_pts(Some(0));
    packet.set_duration(1000);
    let mut subtitle = Subtitle::new();
    assert!(decoder.decode(&packet, &mut subtitle).unwrap(), "a cue");
    let mut track = SubtitleText::default();
    let lines: Vec<String> = subtitle
        .rects()
        .filter_map(|rect| match rect {
            Rect::Ass(line) => Some(track.ass(&line).into_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].ends_with(",Привет"), "{lines:?}");
}

#[test]
fn a_subrip_cues_text_and_coordinates_are_read_from_its_packets() {
    let path = std::env::temp_dir().join(format!("ffmpeg-safe-srt-{}.srt", std::process::id()));
    let mut srt = b"1\n00:00:00,000 --> 00:00:01,000 X1:100 X2:200 Y1:50 Y2:80\n{\\i1}Up\n\n\
                    2\n00:00:01,000 --> 00:00:02,000\n"
        .to_vec();
    srt.extend(b"\xcf\xf0\xe8\xe2\xe5\xf2\n\n");
    std::fs::write(&path, srt).unwrap();
    let mut input = crate::input_file(&path).expect("the file");
    let mut text = SubtitleText::with_encoding(Some("windows-1251"));
    let cues: Vec<(String, Option<[i32; 4]>)> = input
        .packets()
        .map(|(_, packet)| {
            let words = text.packet(&packet).trim_end().to_owned();
            (words, subtitle_position(&packet))
        })
        .collect();
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        cues,
        [
            (r"{\i1}Up".to_owned(), Some([100, 50, 200, 80])),
            ("Привет".to_owned(), None),
        ]
    );
    // Without the nuls after it, in the encoding its file was found in.
    let packet = Packet::copy(b"\x8f\xf0\xe8\0\0");
    assert_eq!(
        SubtitleText::with_encoding(Some("MACCYRILLIC")).packet(&packet),
        "При"
    );
    assert_eq!(
        SubtitleText::with_encoding(Some("windows-1251")).packet(&packet),
        "Џри"
    );
    assert_eq!(
        SubtitleText::with_encoding(Some("nope")).packet(&Packet::copy(b"ok\0")),
        "ok"
    );
    assert_eq!(SubtitleText::default().packet(&Packet::empty()), "");
    // Told, whatever it looks like.
    let cyrillic = Packet::copy(b"\xcf\xf0\xe8\xe2\xe5\xf2");
    assert_eq!(SubtitleText::default().packet(&cyrillic), "Привет");
    assert_eq!(
        SubtitleText::with_encoding(Some("windows-1252")).packet(&cyrillic),
        "Ïðèâåò"
    );
}

/// `packet` given side data of `kind` holding `bytes`.
fn with_side_data(packet: &mut Packet, kind: ffi::AVPacketSideDataType, bytes: &[u8]) {
    use ffmpeg_next::packet::Mut;
    // SAFETY: the packet is ours; FFmpeg gives room for `bytes`, which
    // they're copied into.
    unsafe {
        let data = ffi::av_packet_new_side_data(packet.as_mut_ptr(), kind, bytes.len());
        assert!(!data.is_null());
        ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
    }
}

#[test]
fn a_matroska_blocks_additions_are_read_by_their_id() {
    use ffi::AVPacketSideDataType::{
        AV_PKT_DATA_MATROSKA_BLOCKADDITIONAL as ADDITIONAL, AV_PKT_DATA_WEBVTT_SETTINGS,
    };
    let mut packet = Packet::copy(b"Hi");
    assert_eq!(block_addition(&packet, 1), None);
    let addition = |id: u64, data: &[u8]| [&id.to_be_bytes()[..], data].concat();
    with_side_data(
        &mut packet,
        AV_PKT_DATA_WEBVTT_SETTINGS,
        &addition(1, b"not"),
    );
    assert_eq!(block_addition(&packet, 1), None);
    with_side_data(&mut packet, ADDITIONAL, &addition(1, b"line:0\nhello"));
    assert_eq!(block_addition(&packet, 1), Some(&b"line:0\nhello"[..]));
    assert_eq!(block_addition(&packet, 4), None);
    // A block's last.
    with_side_data(&mut packet, ADDITIONAL, &addition(4, b""));
    assert_eq!(block_addition(&packet, 4), Some(&b""[..]));
    with_side_data(&mut packet, ADDITIONAL, &[0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(block_addition(&packet, 1), None);
}

#[test]
fn a_texts_encoding_is_its_marks_else_utf8_else_the_one_told_else_the_one_it_looks_to_be_in() {
    let utf8 = "Привет, как дела?".as_bytes();
    let (cp1251, _, _) = WINDOWS_1251.encode("Привет, как дела?");
    assert_eq!(encoding_of(b"\xef\xbb\xbfW", true, None), (UTF_8, 3));
    assert_eq!(
        encoding_of(b"\xff\xfeW\0", true, Some(KOI8_R)),
        (UTF_16LE, 2)
    );
    assert_eq!(encoding_of(utf8, true, Some(KOI8_R)), (UTF_8, 0));
    // A start that ends partway through a character, but not a whole text.
    assert_eq!(encoding_of(&utf8[..3], false, None), (UTF_8, 0));
    assert_ne!(encoding_of(&utf8[..3], true, None).0, UTF_8);
    assert_eq!(encoding_of(&cp1251, true, Some(KOI8_R)), (KOI8_R, 0));
    assert_eq!(encoding_of(&cp1251, false, None), (WINDOWS_1251, 0));
}

#[test]
fn a_whole_files_text_is_read_in_the_encoding_its_mark_says_else_as_a_lines() {
    let file = |told: Option<&str>, bytes: &[u8]| {
        SubtitleText::with_encoding(told).file(bytes).into_owned()
    };
    assert_eq!(file(None, b"\xef\xbb\xbfWEBVTT"), "WEBVTT");
    assert_eq!(file(None, b"\xff\xfeW\0\x1f\x04"), "WП");
    assert_eq!(file(None, b"\xfe\xff\0W\x04\x1f"), "WП");
    // Its mark over the encoding it was found in.
    assert_eq!(file(Some("windows-1251"), b"\xff\xfeW\0"), "W");
    assert_eq!(file(Some("windows-1251"), b"\xcf\xf0\xe8"), "При");
    assert_eq!(file(None, b"\xcf\xf0\xe8\xe2\xe5\xf2"), "Привет");
    assert!(matches!(
        SubtitleText::default().file(b"plain"),
        Cow::Borrowed("plain")
    ));
}
