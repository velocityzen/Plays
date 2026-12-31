use std::ffi::CString;
use std::path::{Path, PathBuf};

use ffmpeg_next::codec::Id;
use ffmpeg_next::format::context::Input;
use ffmpeg_next::{Dictionary, Rational, ffi, media};

use super::{
    CodecDescription, StreamSetup, attached_fonts, chroma_shift, codec_tag, coded_aspect,
    coded_size, container_aspect, field_order, frame_rate, is_subtitles, language, reordered,
    set_codec_tag,
};
use crate::input_file;

/// A fixture of the workspace's.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// Subtitles are text where FFmpeg's table says so: TTML, SAMI, MicroDVD
/// and broadcast captions too, never pictures.
#[test]
fn takes_subtitles_for_text_as_ffmpeg_does() {
    for id in [
        Id::SUBRIP,
        Id::ASS,
        Id::MOV_TEXT,
        Id::WEBVTT,
        Id::TTML,
        Id::SAMI,
        Id::MICRODVD,
        Id::EIA_608,
    ] {
        assert!(CodecDescription::of(id).text, "{id:?}");
    }
    for id in [
        Id::HDMV_PGS_SUBTITLE,
        Id::DVD_SUBTITLE,
        Id::DVB_SUBTITLE,
        Id::XSUB,
        Id::H264,
    ] {
        assert!(!CodecDescription::of(id).text, "{id:?}");
    }
}

#[test]
fn describes_a_codec_by_its_id_or_its_name() {
    let h264 = CodecDescription::of(Id::H264);
    assert_eq!(
        h264.long_name.as_deref(),
        Some("H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10")
    );
    assert_eq!(CodecDescription::named("h264"), h264);
    assert!(!h264.intra_only);
    assert!(CodecDescription::of(Id::PRORES).intra_only);
    assert!(CodecDescription::named("subrip").text);
    assert!(!CodecDescription::named("hdmv_pgs_subtitle").text);
    assert_eq!(
        CodecDescription::named("no such codec"),
        CodecDescription::default()
    );
    assert_eq!(
        CodecDescription::named("sub\0rip"),
        CodecDescription::default()
    );
    assert_eq!(CodecDescription::of(Id::None), CodecDescription::default());
}

/// The fixture's video, its stream's frame rates and pixels' shape set as
/// given.
fn video(set: impl FnOnce(*mut ffi::AVStream)) -> (Input, usize) {
    let mut input = input_file(&fixture("clip.mp4")).unwrap();
    let index = input.streams().best(media::Type::Video).unwrap().index();
    let mut stream = input.stream_mut(index).unwrap();
    // SAFETY: the stream is ours and open.
    set(unsafe { stream.as_mut_ptr() });
    (input, index)
}

#[test]
fn a_streams_coded_size_is_its_parameters_where_they_give_one() {
    let size = |width, height| {
        let (input, index) = video(|stream| {
            // SAFETY: plain numbers of an open stream's parameters.
            unsafe {
                (*(*stream).codecpar).width = width;
                (*(*stream).codecpar).height = height;
            }
        });
        coded_size(&input.stream(index).unwrap().parameters())
    };
    assert_eq!(size(720, 480), Some((720, 480)));
    for (width, height) in [(0, 480), (720, 0), (-720, 480), (720, -480)] {
        assert_eq!(size(width, height), None, "{width}×{height}");
    }
}

#[test]
fn a_frame_rate_is_its_average_else_its_guess_if_plausible() {
    let rate = |average: (i32, i32), guessed: (i32, i32)| {
        let ratio = |(num, den)| ffi::AVRational { num, den };
        let (input, index) = video(|stream| {
            // SAFETY: plain numbers of an open stream.
            unsafe {
                (*stream).avg_frame_rate = ratio(average);
                (*stream).r_frame_rate = ratio(guessed);
            }
        });
        frame_rate(&input.stream(index).unwrap())
    };
    assert_eq!(rate((25, 1), (50, 1)), Some(Rational::new(25, 1)));
    assert_eq!(rate((0, 0), (30, 1)), Some(Rational::new(30, 1)));
    assert_eq!(rate((-25, 1), (30, 1)), Some(Rational::new(30, 1)));
    assert_eq!(rate((25, 0), (30, 1)), Some(Rational::new(30, 1)));
    assert_eq!(rate((480, 1), (30, 1)), Some(Rational::new(480, 1)));
    assert_eq!(rate((1, 1), (30, 1)), Some(Rational::new(1, 1)));
    assert_eq!(
        rate((0, 0), (30_000, 1001)),
        Some(Rational::new(30_000, 1001))
    );
    assert_eq!(rate((0, 1), (24, 0)), None);
    // Not plausible, whatever the guess says.
    assert_eq!(rate((481, 1), (25, 1)), None);
    assert_eq!(rate((0, 0), (90_000, 1)), None, "too fast");
    assert_eq!(rate((1, 2), (30, 1)), None, "too slow, and not guessed");
    assert_eq!(rate((0, 0), (0, 0)), None);
}

#[test]
fn a_streams_pictures_are_reordered_by_as_many_as_ffmpeg_found() {
    let found = |delay: i32| {
        let (input, index) = video(|stream| {
            // SAFETY: a plain number of an open stream's parameters.
            unsafe { (*(*stream).codecpar).video_delay = delay };
        });
        reordered(&input.stream(index).unwrap().parameters())
    };
    assert_eq!([0, 1, 16].map(found), [0, 1, 16]);
    assert_eq!(found(-1), 0);
    // B-frames, one of them shown by another, and none.
    for (name, by) in [("clip.mp4", 2), ("clip-no-duration.mkv", 0)] {
        let input = input_file(&fixture(name)).unwrap();
        let video = input.streams().best(media::Type::Video).unwrap();
        assert_eq!(reordered(&video.parameters()), by, "{name}");
    }
}

#[test]
fn a_language_is_none_where_tagged_none_or_unknown() {
    let language_of = |code: Option<&str>| {
        let mut tags = Dictionary::new();
        if let Some(code) = code {
            tags.set("language", code);
        }
        language(&tags)
    };
    assert_eq!(language_of(Some("eng")).as_deref(), Some("eng"));
    assert_eq!(language_of(Some(" fre ")).as_deref(), Some("fre"));
    assert_eq!(language_of(Some("und")), None);
    assert_eq!(language_of(Some("zxx")), None);
    assert_eq!(language_of(None), None);
}

#[test]
fn a_streams_pixels_are_shaped_as_its_container_or_its_pictures_say() {
    let shapes = |container: (i32, i32), coded: (i32, i32)| {
        let (input, index) = video(|stream| {
            // SAFETY: plain numbers of an open stream and its parameters.
            unsafe {
                (*stream).sample_aspect_ratio = ffi::AVRational {
                    num: container.0,
                    den: container.1,
                };
                (*(*stream).codecpar).sample_aspect_ratio = ffi::AVRational {
                    num: coded.0,
                    den: coded.1,
                };
            }
        });
        let stream = input.stream(index).unwrap();
        (
            container_aspect(&stream),
            coded_aspect(&stream.parameters()),
        )
    };
    assert_eq!(
        shapes((4, 3), (8, 9)),
        (Some(Rational::new(4, 3)), Some(Rational::new(8, 9)))
    );
    assert_eq!(shapes((0, 1), (1, 0)), (None, None));
    assert_eq!(shapes((-4, 3), (4, -3)), (None, None));
}

#[test]
fn a_streams_field_order_is_its_parameters() {
    let mut parameters = ffmpeg_next::codec::Parameters::new();
    let unknown = ffi::AVFieldOrder::AV_FIELD_UNKNOWN;
    assert_eq!(field_order(&parameters), unknown as u32);
    let top = ffi::AVFieldOrder::AV_FIELD_TT;
    // SAFETY: a plain number of parameters of our own.
    unsafe { (*parameters.as_mut_ptr()).field_order = top };
    assert_eq!(field_order(&parameters), top as u32);
}

#[test]
fn a_streams_codec_tag_is_its_parameters() {
    let mut parameters = ffmpeg_next::codec::Parameters::new();
    assert_eq!(codec_tag(&parameters), 0);
    // SAFETY: a plain number of parameters of our own.
    unsafe { (*parameters.as_mut_ptr()).codec_tag = u32::from_le_bytes(*b"wvtt") };
    assert_eq!(codec_tag(&parameters).to_le_bytes(), *b"wvtt");
}

#[test]
fn a_decoder_is_given_the_codec_tag_it_is_told() {
    let mut context = ffmpeg_next::codec::Context::new();
    set_codec_tag(&mut context, u32::from_le_bytes(*b"apch"));
    // SAFETY: a plain number of a context of our own.
    let tag = unsafe { (*context.as_ptr()).codec_tag };
    assert_eq!(tag.to_le_bytes(), *b"apch");
}

#[test]
fn a_streams_chroma_is_as_many_times_fewer_across_as_its_format_says() {
    let shift = |format: i32| {
        let mut parameters = ffmpeg_next::codec::Parameters::new();
        // SAFETY: a plain number of parameters of our own.
        unsafe { (*parameters.as_mut_ptr()).format = format };
        chroma_shift(&parameters)
    };
    let format = |pixel: ffi::AVPixelFormat| pixel as i32;
    assert_eq!(
        shift(format(ffi::AVPixelFormat::AV_PIX_FMT_YUV444P12LE)),
        Some(0)
    );
    assert_eq!(
        shift(format(ffi::AVPixelFormat::AV_PIX_FMT_YUV422P10LE)),
        Some(1)
    );
    assert_eq!(
        shift(format(ffi::AVPixelFormat::AV_PIX_FMT_YUV420P)),
        Some(1)
    );
    assert_eq!(
        shift(format(ffi::AVPixelFormat::AV_PIX_FMT_YUV411P)),
        Some(2)
    );
    assert_eq!(shift(-1), None, "no format yet");
    assert_eq!(shift(format(ffi::AVPixelFormat::AV_PIX_FMT_NB)), None);
}

#[test]
fn subtitles_are_ffmpegs_and_webvtt_in_mp4_it_reads_as_data() {
    let is = |medium: ffi::AVMediaType, tag: &[u8; 4]| {
        let mut parameters = ffmpeg_next::codec::Parameters::new();
        // SAFETY: plain numbers of parameters of our own.
        unsafe {
            (*parameters.as_mut_ptr()).codec_type = medium;
            (*parameters.as_mut_ptr()).codec_tag = u32::from_le_bytes(*tag);
        }
        is_subtitles(&parameters)
    };
    assert!(is(ffi::AVMediaType::AVMEDIA_TYPE_SUBTITLE, b"\0\0\0\0"));
    assert!(is(ffi::AVMediaType::AVMEDIA_TYPE_DATA, b"wvtt"));
    assert!(!is(ffi::AVMediaType::AVMEDIA_TYPE_DATA, b"tmcd"));
    assert!(!is(ffi::AVMediaType::AVMEDIA_TYPE_VIDEO, b"wvtt"));
}

/// The fixture with `files` attached, each a name, a media type and its
/// bytes, as a demuxer gives attachments.
fn attaching(files: &[(&str, &str, &[u8])]) -> Input {
    let mut input = input_file(&fixture("clip.mp4")).unwrap();
    for &(name, kind, bytes) in files {
        // SAFETY: the context is ours and open, and so is the stream it
        // adds; its tags are set as a demuxer sets an attachment's.
        unsafe {
            let stream = ffi::avformat_new_stream(input.as_mut_ptr(), std::ptr::null());
            assert!(!stream.is_null());
            (*(*stream).codecpar).codec_type = ffi::AVMediaType::AVMEDIA_TYPE_ATTACHMENT;
            for (key, value) in [(c"filename", name), (c"mimetype", kind)] {
                let value = CString::new(value).unwrap();
                ffi::av_dict_set(&raw mut (*stream).metadata, key.as_ptr(), value.as_ptr(), 0);
            }
            // The attachment, its extradata, in a buffer of FFmpeg's with
            // the padding FFmpeg reads past it.
            let padding = ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize;
            let data = ffi::av_mallocz(bytes.len() + padding).cast::<u8>();
            assert!(!data.is_null());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
            (*(*stream).codecpar).extradata = data;
            (*(*stream).codecpar).extradata_size = bytes.len().try_into().unwrap();
        }
    }
    input
}

#[test]
fn a_files_fonts_are_its_attachments_of_a_fonts_type_or_name() {
    let input = attaching(&[
        ("a.ttf", "application/x-truetype-font", b"font a"),
        ("b.TTC", "application/octet-stream", b"font b"),
        ("c", "font/otf", b"font c"),
        ("d.txt", "text/plain", b"not a font"),
        (".ttf", "text/plain", b"not one either"),
        ("e.otf", "font/otf", b""),
    ]);
    assert_eq!(
        attached_fonts(&input),
        [b"font a".to_vec(), b"font b".to_vec(), b"font c".to_vec()]
    );
}

/// What a stream says of itself is there after its file is closed.
#[test]
fn the_setup_of_a_stream_outlives_its_file() {
    let input = input_file(&fixture("clip.mp4")).unwrap();
    let stream = input.streams().best(media::Type::Video).unwrap();
    let setup = StreamSetup::of(&stream);
    let (index, time_base, id) = (stream.index(), stream.time_base(), stream.parameters().id());
    let (rate, size) = (frame_rate(&stream), coded_size(&stream.parameters()));
    let kept = setup.clone();
    drop((setup, input));
    assert_eq!((kept.index, kept.time_base), (index, time_base));
    assert_eq!((kept.parameters.id(), kept.frame_rate), (id, rate));
    let again = std::thread::spawn(move || coded_size(&kept.parameters)).join();
    assert!(size.is_some());
    assert_eq!(again.unwrap(), size);
}
