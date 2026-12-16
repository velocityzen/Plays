use std::fs;
use std::path::Path;

use ffmpeg_next::format::Pixel;
use ffmpeg_next::util::color;
use ffmpeg_next::{codec, ffi, frame};

use super::{Colors, Tags, is_rgb};

/// Numbers FFmpeg has no names for, in each.
const ODD: Tags = Tags {
    range: 3,
    space: 30,
    primaries: 15,
    transfer: 40,
};

/// HDR10's.
const HDR10: Tags = Tags {
    range: 1,
    space: 9,
    primaries: 9,
    transfer: 16,
};

#[test]
fn numbers_ffmpeg_has_no_names_for_are_unspecified() {
    assert_eq!(
        (ODD.range(), ODD.space(), ODD.primaries(), ODD.transfer()),
        (None, None, None, None)
    );
    assert_eq!(
        ODD.named(),
        Colors {
            range: color::Range::Unspecified,
            space: color::Space::Unspecified,
            primaries: color::Primaries::Unspecified,
            transfer: color::TransferCharacteristic::Unspecified,
        }
    );
    assert_eq!(
        (
            HDR10.range(),
            HDR10.space(),
            HDR10.primaries(),
            HDR10.transfer()
        ),
        (
            Some(ffi::AVColorRange::AVCOL_RANGE_MPEG),
            Some(ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL),
            Some(ffi::AVColorPrimaries::AVCOL_PRI_BT2020),
            Some(ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084),
        )
    );
    assert_eq!(
        HDR10.named(),
        Colors {
            range: color::Range::MPEG,
            space: color::Space::BT2020NCL,
            primaries: color::Primaries::BT2020,
            transfer: color::TransferCharacteristic::SMPTE2084,
        }
    );
}

#[test]
fn unspecified_is_no_name() {
    let unspecified = Tags {
        range: 0,
        space: 2,
        primaries: 2,
        transfer: 2,
    };
    assert_eq!(
        (
            unspecified.range(),
            unspecified.space(),
            unspecified.primaries(),
            unspecified.transfer()
        ),
        (None, None, None, None)
    );
}

#[test]
fn a_frames_tags_are_read_as_numbers() {
    let mut frame = frame::Video::empty();
    // SAFETY: the frame is the test's; its tags are written as the C ints
    // they are, as a demuxer passing a file's on would.
    unsafe {
        let raw = frame.as_mut_ptr();
        (&raw mut (*raw).color_range).cast::<u32>().write(ODD.range);
        (&raw mut (*raw).colorspace).cast::<u32>().write(ODD.space);
        (&raw mut (*raw).color_primaries)
            .cast::<u32>()
            .write(ODD.primaries);
        (&raw mut (*raw).color_trc)
            .cast::<u32>()
            .write(ODD.transfer);
    }
    assert_eq!(Tags::of_frame(&frame), ODD);
    assert_eq!(Colors::of_frame(&frame), ODD.named());
}

/// An H.264 stream's parameters, tagged `tags`.
fn parameters(tags: Tags) -> codec::Parameters {
    let mut parameters = codec::Parameters::new();
    // SAFETY: the parameters are the test's; the tags are written as the
    // C ints they are.
    unsafe {
        let raw = parameters.as_mut_ptr();
        (*raw).codec_type = ffi::AVMediaType::AVMEDIA_TYPE_VIDEO;
        (*raw).codec_id = ffi::AVCodecID::AV_CODEC_ID_H264;
        (&raw mut (*raw).color_range)
            .cast::<u32>()
            .write(tags.range);
        (&raw mut (*raw).color_space)
            .cast::<u32>()
            .write(tags.space);
        (&raw mut (*raw).color_primaries)
            .cast::<u32>()
            .write(tags.primaries);
        (&raw mut (*raw).color_trc)
            .cast::<u32>()
            .write(tags.transfer);
    }
    parameters
}

#[test]
fn a_streams_and_its_decoders_tags_are_read_as_numbers() {
    let odd = parameters(ODD);
    assert_eq!(Tags::of_parameters(&odd), ODD);
    assert_eq!(Colors::of_parameters(&odd), ODD.named());

    for tags in [ODD, HDR10] {
        let decoder = codec::Context::from_parameters(parameters(tags))
            .unwrap()
            .decoder()
            .video()
            .expect("an H.264 decoder");
        assert_eq!(Tags::of_decoder(&decoder), tags);
        assert_eq!(Colors::of_decoder(&decoder), tags.named());
    }
}

#[test]
fn rgb_formats_are_told_from_ycbcr_ones_by_their_flags() {
    for format in [Pixel::RGB24, Pixel::BGRA, Pixel::GBRP, Pixel::RGB48LE] {
        assert!(is_rgb(format), "{format:?}");
    }
    for format in [
        Pixel::YUV420P,
        Pixel::NV12,
        Pixel::YUVJ420P,
        Pixel::GRAY8,
        Pixel::None,
    ] {
        assert!(!is_rgb(format), "{format:?}");
    }
}

/// Colors take what they leave unspecified from another's, each tag on
/// its own, and keep what they say.
#[test]
fn colors_fill_what_they_leave_unspecified() {
    let hdr10 = HDR10.named();
    let unspecified = Tags {
        range: 0,
        space: 2,
        primaries: 2,
        transfer: 2,
    }
    .named();
    assert_eq!(unspecified.or(hdr10), hdr10);
    assert_eq!(hdr10.or(unspecified), hdr10);
    // A ProRes header's: BT.601's matrix, the rest unspecified.
    let header = Colors {
        space: color::Space::SMPTE170M,
        ..unspecified
    };
    assert_eq!(
        header.or(hdr10),
        Colors {
            space: color::Space::SMPTE170M,
            ..hdr10
        }
    );
    let full = Colors {
        range: color::Range::JPEG,
        ..unspecified
    };
    assert_eq!(full.or(hdr10).range, color::Range::JPEG);
    assert_eq!(full.or(hdr10).transfer, hdr10.transfer);
}

/// The fields of FFmpeg's structs that a file can set to a number their
/// enums have no variant for.
const SET_BY_FILES: [&str; 7] = [
    "color_range",
    "color_primaries",
    "color_trc",
    "color_space",
    "colorspace",
    "field_order",
    "chroma_location",
];

/// `line` without its comment and the text of its strings.
fn code_of(line: &str) -> String {
    let mut code = String::with_capacity(line.len());
    let (mut in_string, mut escaped) = (false, false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
                code.push(c);
            }
            continue;
        }
        match c {
            '/' if chars.peek() == Some(&'/') => break,
            '"' => {
                in_string = true;
                code.push(c);
            }
            _ => code.push(c),
        }
    }
    code
}

/// Whether the parenthesized place that `code` ends with is a raw
/// pointer's: `&raw const (…)` or `&raw mut (…)`.
fn through_raw_pointer(code: &str) -> bool {
    let mut depth = 0;
    for (at, c) in code.char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' if depth == 1 => {
                let before = code[..at].trim_end();
                return before.ends_with("&raw const") || before.ends_with("&raw mut");
            }
            '(' => depth -= 1,
            _ => {}
        }
    }
    false
}

/// How many of those fields `line` reads as the enums bound to them: not
/// as the C ints they are, through a raw pointer, and not to set them.
fn enum_reads(line: &str) -> usize {
    let code = code_of(line);
    let mut reads = 0;
    for field in SET_BY_FILES {
        let pattern = format!(").{field}");
        for (at, _) in code.match_indices(pattern.as_str()) {
            let after = &code[at + pattern.len()..];
            // Another name, or a method.
            if after.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '(') {
                continue;
            }
            let after = after.trim_start();
            let set = after.starts_with('=') && !after.starts_with("==");
            if !set && !through_raw_pointer(&code[..=at]) {
                reads += 1;
            }
        }
    }
    reads
}

#[test]
fn a_field_a_file_sets_is_found_read_as_an_enum_and_not_read_as_a_number_or_set() {
    let as_enums = [
        "(*p).color_range as u32,",
        "let fields = (*raw).field_order;",
        "(turned, (*frame).colorspace)",
        "matches!((*p).color_trc, X)",
        "if (*p).color_space == X {",
        "((*a).color_primaries, (*b).chroma_location)",
    ];
    for line in as_enums {
        assert!(enum_reads(line) > 0, "{line}");
    }
    assert_eq!(enum_reads(as_enums[5]), 2);
    let not = [
        "(&raw const (*raw).field_order).cast::<u32>().read(),",
        "(&raw mut (*(*stream).codecpar).color_trc)",
        "(*to).chroma_location = X;",
        "(*other.as_mut_ptr()).color_primaries =",
        "(*p).color_spaces",
        "decoder.as_ref().color_range()",
        "// (*p).color_range as u32",
        "let line = \"(*p).color_range as u32\";",
    ];
    for line in not {
        assert_eq!(enum_reads(line), 0, "{line}");
    }
}

/// Each line under `folder` of the workspace at `root` that reads one of
/// those fields as an enum, as `path:line`.
fn enum_reads_under(root: &Path, folder: &str, found: &mut Vec<String>) {
    for entry in fs::read_dir(root.join(folder)).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        let path = format!("{folder}/{name}");
        if entry.file_type().unwrap().is_dir() {
            if name != "target" && !name.starts_with('.') {
                enum_reads_under(root, &path, found);
            }
        } else if name.ends_with(".rs") {
            let text = fs::read_to_string(entry.path()).unwrap();
            for (index, line) in text.lines().enumerate() {
                if enum_reads(line) > 0 {
                    found.push(format!("{path}:{}", index + 1));
                }
            }
        }
    }
}

/// A number a file sets that an enum has no variant for is undefined
/// behavior read as that enum, so no code in the workspace reads those
/// fields so: they're read here, or as the C ints they are elsewhere.
#[test]
fn no_code_reads_a_field_a_file_sets_as_an_enum() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    for folder in ["src", "crates"] {
        enum_reads_under(&root, folder, &mut found);
    }
    assert!(found.is_empty(), "read as enums:\n{}", found.join("\n"));
}
