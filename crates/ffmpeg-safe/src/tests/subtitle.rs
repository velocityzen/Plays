use std::ffi::CStr;
use std::ptr;

use ffmpeg_next::codec::subtitle::{Ass, Rect, Text};
use ffmpeg_next::{Packet, Rational, Subtitle, codec, decoder, ffi};

use super::{
    ass_line, cue_settings, fitted_to_height, plain_text, shown_till_next, subtitle_decoder,
};

/// What `ass_line` and `plain_text` read of a rect holding `ass` as its
/// ASS line and `text` as its plain text, as a decoder leaves it; null
/// where none.
fn read(ass: Option<&CStr>, text: Option<&CStr>) -> (String, String) {
    let pointer =
        |text: Option<&CStr>| text.map_or(ptr::null_mut(), |text| text.as_ptr().cast_mut());
    // SAFETY: a rect is numbers and pointers, all of them zero or null as
    // FFmpeg allocates it.
    let mut rect: ffi::AVSubtitleRect = unsafe { std::mem::zeroed() };
    rect.ass = pointer(ass);
    rect.text = pointer(text);
    // SAFETY: the rect, and the text it points to, live till both are read.
    let (ass, plain) = unsafe { (Ass::wrap(&rect), Text::wrap(&rect)) };
    (ass_line(&ass).into_owned(), plain_text(&plain).into_owned())
}

#[test]
fn reads_a_rects_text() {
    assert_eq!(
        read(Some(c"0,0,Default,,0,0,0,,Grüße"), Some(c"Hello, world")),
        ("0,0,Default,,0,0,0,,Grüße".into(), "Hello, world".into())
    );
}

#[test]
fn replaces_what_isnt_utf8() {
    // Latin-1, and a sequence cut short.
    assert_eq!(
        read(Some(c"Gr\xfc\xdfe"), Some(c"\xe2\x82 world")),
        ("Gr\u{fffd}\u{fffd}e".into(), "\u{fffd} world".into())
    );
}

#[test]
fn a_rect_without_text_reads_as_empty() {
    assert_eq!(read(None, None), (String::new(), String::new()));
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

/// The encoding `decoder` converts its text from, and the time base it
/// takes packets in.
fn converting(decoder: &decoder::Subtitle) -> (Option<String>, Rational) {
    // SAFETY: the decoder is open while borrowed; its encoding is null or a
    // terminated string it keeps.
    unsafe {
        let raw = decoder.as_ptr();
        let encoding = (*raw).sub_charenc;
        (
            (!encoding.is_null()).then(|| CStr::from_ptr(encoding).to_string_lossy().into_owned()),
            (*raw).pkt_timebase.into(),
        )
    }
}

#[test]
fn a_subtitle_decoder_converts_from_its_encoding_where_ffmpeg_can() {
    let time_base = Rational::new(1, 1000);
    let open = |encoding| converting(&subtitle_decoder(&subrip(), time_base, encoding).unwrap());
    assert_eq!(
        open(Some("WINDOWS-1252")),
        (Some("WINDOWS-1252".to_owned()), time_base)
    );
    assert_eq!(
        open(Some("no such encoding")),
        (None, time_base),
        "as it is"
    );
    assert_eq!(open(None), (None, time_base));
    let none = codec::Parameters::new();
    assert!(subtitle_decoder(&none, time_base, None).is_err());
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
fn a_caption_is_given_as_it_shows_till_the_next() {
    assert!(shown_till_next(codec::Id::EIA_608));
    assert!(!shown_till_next(codec::Id::SUBRIP));
    let eia_608 = parameters(ffi::AVCodecID::AV_CODEC_ID_EIA_608);
    let mut decoder = subtitle_decoder(&eia_608, Rational::new(1, 1000), None).unwrap();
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
