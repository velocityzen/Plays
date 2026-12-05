use ::hdr::{nits_to_pq, pq_to_nits};
use ffmpeg::format::Pixel;

use super::*;

/// FFmpeg's black for ProRes RAW, and the sample's white, as 16-bit codes.
const BLACK: u16 = 256;
const WHITE: u16 = 61568;
/// Red's and blue's white balance, and the gain, of `mosaic`'s frames.
const RED: f64 = 2.0;
const BLUE: f64 = 4.0;
const GAIN: f64 = 4.0;

/// BT.2020's linear RGB to CIE 1931 XYZ: a camera's matrix that makes its
/// RGB BT.2020's.
const BT2020_TO_XYZ: [[f64; 3]; 3] = [
    [0.636_958_048, 0.144_616_904, 0.168_880_975],
    [0.262_700_212, 0.677_998_072, 0.059_301_716],
    [0.0, 0.028_072_693, 1.060_985_058],
];

/// A `size` mosaic of RGGB samples, cropped by `crop` (left, right, top,
/// bottom), each of its red, green and blue samples the camera's `light`
/// of that color once white balanced, with ProRes RAW's parameters: the
/// camera's RGB is BT.2020's, and 1 after the gain is scene white.
fn mosaic(size: (u32, u32), crop: [usize; 4], light: [f64; 3]) -> frame::Video {
    mosaic_of(size, crop, BT2020_TO_XYZ, |_, _| light)
}

/// As `mosaic`, the camera's RGB `camera`'s, and its light at each place
/// `light`'s.
fn mosaic_of(
    size: (u32, u32),
    crop: [usize; 4],
    camera: [[f64; 3]; 3],
    light: impl Fn(usize, usize) -> [f64; 3],
) -> frame::Video {
    let mut frame = frame::Video::new(Pixel::BAYER_RGGB16LE, size.0, size.1);
    let range = f64::from(WHITE - BLACK);
    let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, 0).unwrap();
    for (y, row) in data.chunks_mut(stride).enumerate() {
        for (x, sample) in row.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let [red, green, blue] = light(x, y);
            let part = match Site::of(x, y) {
                Site::Red => red / RED,
                Site::GreenByRed | Site::GreenByBlue => green,
                Site::Blue => blue / BLUE,
            };
            *sample = ((f64::from(BLACK) + part * range).round() as u16).to_le_bytes();
        }
    }
    set_crop(&mut frame, crop);
    set_params(
        &mut frame,
        sys::RAW_COLOR_PARAMS_PRORES_RAW,
        [BLACK, WHITE],
        camera,
    );
    frame.set_pts(Some(42));
    frame
}

fn set_crop(frame: &mut frame::Video, [left, right, top, bottom]: [usize; 4]) {
    // SAFETY: the frame is ours; its crop is four numbers.
    unsafe {
        let raw = frame.as_mut_ptr();
        (*raw).crop_left = left;
        (*raw).crop_right = right;
        (*raw).crop_top = top;
        (*raw).crop_bottom = bottom;
    }
}

/// Give `frame` RAW parameters of `kind`, its sensor's black and white
/// `levels`, `mosaic`'s white balance and gain, and `camera`'s matrix to
/// XYZ.
fn set_params(frame: &mut frame::Video, kind: u32, levels: [u16; 2], camera: [[f64; 3]; 3]) {
    // Up to 21, to eight places.
    let q = |value: f64| ffi::AVRational {
        num: (value * 1e8).round() as i32,
        den: 100_000_000,
    };
    // SAFETY: FFmpeg makes the side data as big as its struct, owned by
    // the frame, which `sys::RawColorParams` mirrors.
    unsafe {
        let params = ffi::av_raw_color_params_create_side_data(frame.as_mut_ptr())
            .cast::<sys::RawColorParams>();
        assert!(!params.is_null());
        (*params).type_ = kind;
        (*params).black_level = ffi::AVRational {
            num: levels[0].into(),
            den: 65535,
        };
        (*params).white_level = ffi::AVRational {
            num: levels[1].into(),
            den: 65535,
        };
        let prores = &mut (*params).codec;
        prores.wb_red = q(RED);
        prores.wb_blue = q(BLUE);
        prores.color_matrix = camera.map(|row| row.map(q));
        prores.gain = q(GAIN);
    }
}

/// `frame`'s 10-bit samples, plane by plane, row by row.
fn samples(frame: &frame::Video) -> [Vec<Vec<u16>>; 3] {
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    std::array::from_fn(|index| {
        let (columns, rows) = if index == 0 {
            (width, height)
        } else {
            (width.div_ceil(2), height.div_ceil(2))
        };
        let (data, stride) = ffmpeg_safe::plane(frame, index).unwrap();
        (0..rows)
            .map(|y| {
                data[y * stride..][..2 * columns]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| u16::from_le_bytes(pair))
                    .collect()
            })
            .collect()
    })
}

/// The 10-bit video-range Y'CbCr of BT.2020 `light`, in nits.
fn codes(light: [f32; 3]) -> [u16; 3] {
    let [r, g, b] = light.map(nits_to_pq);
    let [kr, kg, kb] = BT2020_LUMA;
    let y = kr * r + kg * g + kb * b;
    [
        64.0 + 876.0 * y,
        512.0 + 896.0 * (b - y) / (2.0 * (1.0 - kb)),
        512.0 + 896.0 * (r - y) / (2.0 * (1.0 - kr)),
    ]
    .map(|code| code.round() as u16)
}

/// Every sample of each of `frame`'s planes is `codes`', give or take one.
fn assert_all(frame: &frame::Video, codes: [u16; 3]) {
    for (index, (plane, code)) in samples(frame).iter().zip(codes).enumerate() {
        for (y, row) in plane.iter().enumerate() {
            for (x, &sample) in row.iter().enumerate() {
                assert!(
                    sample.abs_diff(code) <= 1,
                    "plane {index} at ({x}, {y}) is {sample}, not {code}"
                );
            }
        }
    }
}

fn developed(raw: &frame::Video) -> frame::Video {
    let development = Development::of(raw).expect("ProRes RAW's parameters");
    let mut into = frame::Video::empty();
    develop(raw, &development, &mut into).unwrap();
    into
}

/// Reference white, 203 nits.
fn white() -> f32 {
    REFERENCE_WHITE_NITS
}

#[test]
fn a_grey_develops_to_reference_white_all_over() {
    let mut raw = mosaic((12, 8), [2, 2, 2, 2], [0.25; 3]);
    // A peak said of the mosaic isn't the developed picture's.
    attach_peak(&mut raw, 1000.0).unwrap();
    let frame = developed(&raw);
    assert_eq!((frame.width(), frame.height()), (8, 4), "cropped");
    assert_eq!(frame.format(), Pixel::YUV420P10LE);
    assert_all(&frame, codes([white(); 3]));
    // Tagged as HDR10 is, its peak the camera's.
    let colors = ffmpeg_safe::Colors::of_frame(&frame);
    assert_eq!(colors.primaries, color::Primaries::BT2020);
    assert_eq!(colors.transfer, color::TransferCharacteristic::SMPTE2084);
    assert_eq!(colors.space, color::Space::BT2020NCL);
    assert_eq!(colors.range, color::Range::MPEG);
    assert_eq!(
        frame.chroma_location(),
        ffmpeg::util::chroma::Location::Center
    );
    let light = ffmpeg_safe::frame::<sys::ContentLightLevel>(&frame).unwrap();
    assert_eq!(light.max_cll, 4 * 203);
    assert_eq!(frame.pts(), Some(42));
    // Developed, and cropped, once.
    assert!(Development::of(&frame).is_none());
    assert_eq!(Window::of(&frame).map(|window| window.left), Some(0));
    assert_eq!(
        Window::of(&frame).map(|window| (window.width, window.height)),
        Some((8, 4))
    );
}

#[test]
fn highlights_the_sensor_clips_are_white() {
    // Every sample at the sensor's white, which balanced is past it in
    // red and blue.
    let raw = mosaic((8, 8), [0; 4], [RED, 1.0, BLUE]);
    assert_all(&developed(&raw), codes([4.0 * white(); 3]));
}

#[test]
fn colors_are_where_they_are_in_the_mosaic_not_its_crop() {
    let red = mosaic((10, 10), [0; 4], [0.25, 0.0, 0.0]);
    let expected = codes([white(), 0.0, 0.0]);
    assert!(expected[2] > 700, "red: {expected:?}");
    assert_all(&developed(&red), expected);
    // Its first pixel a green's, in a row of blue.
    let cropped = mosaic((10, 10), [1, 2, 1, 2], [0.25, 0.0, 0.0]);
    assert_all(&developed(&cropped), expected);
}

#[test]
fn odd_sizes_average_the_pixels_they_have() {
    let raw = mosaic((8, 6), [1, 2, 1, 2], [0.25, 0.125, 0.0]);
    let frame = developed(&raw);
    assert_eq!((frame.width(), frame.height()), (5, 3));
    let [luma, blue, red] = samples(&frame);
    assert_eq!((luma[0].len(), luma.len()), (5, 3));
    assert_eq!((blue[0].len(), blue.len()), (3, 2));
    // The last column and row of chroma, one pixel wide or high, as the
    // rest.
    let expected = codes([white(), white() / 2.0, 0.0]);
    assert_all(&frame, expected);
    assert_eq!((blue[1][2], red[1][2]), (expected[1], expected[2]));
}

/// Another reference to `frame`'s pictures.
fn reference(frame: &frame::Video) -> frame::Video {
    let mut copy = frame::Video::empty();
    // SAFETY: both frames are valid, the new one blank.
    assert!(unsafe { ffi::av_frame_ref(copy.as_mut_ptr(), frame.as_ptr()) } >= 0);
    copy
}

#[test]
fn develops_into_the_same_pictures_once_theyre_let_go() {
    let mut developer = Developer::default();
    let mut frame = mosaic((8, 8), [0; 4], [0.25; 3]);
    assert!(developer.develop(&mut frame).unwrap().is_some());
    let first = ffmpeg_safe::plane(&frame, 0).unwrap().0.as_ptr();
    // A reference still held keeps its pictures, which aren't written.
    let held = reference(&frame);
    frame = mosaic((8, 8), [0; 4], [0.0; 3]);
    assert!(developer.develop(&mut frame).unwrap().is_some());
    assert_ne!(ffmpeg_safe::plane(&frame, 0).unwrap().0.as_ptr(), first);
    assert_all(&held, codes([white(); 3]));
    assert_all(&frame, codes([0.0; 3]));
    // Let go of, they are, and what was said of the frame before isn't
    // said twice.
    drop(held);
    let second = ffmpeg_safe::plane(&frame, 0).unwrap().0.as_ptr();
    frame = mosaic((8, 8), [0; 4], [0.25; 3]);
    said(&mut frame, true);
    assert!(developer.develop(&mut frame).unwrap().is_some());
    assert_eq!(ffmpeg_safe::plane(&frame, 0).unwrap().0.as_ptr(), second);
    assert_all(&frame, codes([white(); 3]));
    assert_eq!(saying(&frame), (2, true), "its peak and the mosaic's");
    frame = mosaic((8, 8), [0; 4], [0.25; 3]);
    said(&mut frame, false);
    assert!(developer.develop(&mut frame).unwrap().is_some());
    assert_eq!(ffmpeg_safe::plane(&frame, 0).unwrap().0.as_ptr(), second);
    assert_eq!(saying(&frame), (2, false), "the last mosaic's not kept");
}

/// Have `frame` say something else of itself, as side data, and if
/// `tagged`, a tag.
fn said(frame: &mut frame::Video, tagged: bool) {
    // SAFETY: the frame is ours; FFmpeg makes the side data as big as
    // asked, and copies the tag's strings.
    unsafe {
        let raw = frame.as_mut_ptr();
        let side = ffi::av_frame_new_side_data(raw, ffi::AVFrameSideDataType::AV_FRAME_DATA_AFD, 1);
        assert!(!side.is_null());
        if tagged {
            assert!(
                ffi::av_dict_set(&mut (*raw).metadata, c"lens".as_ptr(), c"50mm".as_ptr(), 0) >= 0
            );
        }
    }
}

/// How many pieces of side data `frame` has, and whether it has `said`'s
/// tag.
fn saying(frame: &frame::Video) -> (i32, bool) {
    // SAFETY: the frame is valid; its side data's count and its tags,
    // read.
    unsafe {
        let raw = frame.as_ptr();
        let tag = ffi::av_dict_get((*raw).metadata, c"lens".as_ptr(), std::ptr::null(), 0);
        ((*raw).nb_side_data, !tag.is_null())
    }
}

#[test]
fn says_what_it_develops_into_cropped_with_the_cameras_peak() {
    let raw = mosaic((12, 8), [2, 2, 2, 2], [0.25; 3]);
    let expected = Developed {
        width: 8,
        height: 4,
        pixel_format: "yuv420p10le",
        bit_depth: 10,
        matrix: "bt2020nc",
        primaries: "bt2020",
        transfer: "smpte2084",
        range: "limited",
        hdr: "HDR10",
        max_cll: 812,
    };
    assert_eq!(Developed::of(&raw), Some(expected));
    // As it develops, as the frame developed says.
    let mut frame = reference(&raw);
    let developed = Developer::default().develop(&mut frame).unwrap();
    assert_eq!(developed, Some(expected));
    assert_eq!(
        frame.format().descriptor().unwrap().name(),
        expected.pixel_format
    );
    let colors = ffmpeg_safe::Colors::of_frame(&frame);
    let named = [
        colors.space.name(),
        colors.primaries.name(),
        colors.transfer.name(),
    ];
    let said = [expected.matrix, expected.primaries, expected.transfer].map(Some);
    assert_eq!(named, said);
    assert_eq!(colors.range, color::Range::MPEG, "{}", expected.range);
    let light = ffmpeg_safe::frame::<sys::ContentLightLevel>(&frame).unwrap();
    assert_eq!(light.max_cll, expected.max_cll);
    assert_eq!(frame.width(), expected.width);
    assert_eq!(frame.height(), expected.height);
    // Nothing for what isn't ProRes RAW, or is cropped away.
    assert_eq!(Developed::of(&frame), None);
    assert_eq!(
        Developed::of(&mosaic((4, 4), [2, 2, 0, 0], [0.25; 3])),
        None
    );
}

#[test]
fn a_frame_not_raw_is_left_as_it_is() {
    let mut developer = Developer::default();
    let mut frame = frame::Video::new(Pixel::YUV420P, 4, 4);
    assert_eq!(developer.develop(&mut frame).unwrap(), None);
    assert_eq!(frame.format(), Pixel::YUV420P);
    // Another RAW codec's parameters aren't ProRes RAW's.
    let mut other = frame::Video::new(Pixel::BAYER_RGGB16LE, 4, 4);
    set_params(&mut other, 2, [BLACK, WHITE], BT2020_TO_XYZ);
    assert_eq!(developer.develop(&mut other).unwrap(), None);
    assert_eq!(other.format(), Pixel::BAYER_RGGB16LE);
}

#[test]
fn reads_prores_raws_parameters_where_they_make_sense() {
    let raw = mosaic((4, 4), [0; 4], [0.0; 3]);
    let development = Development::of(&raw).unwrap();
    assert!((development.black - 256.0).abs() < 1e-3);
    let range = f32::from(WHITE - BLACK);
    for (scale, expected) in development.scales.iter().zip([2.0, 1.0, 4.0]) {
        assert!((scale * range - expected).abs() < 1e-5, "{scale}");
    }
    // Each color's sensor white, as balanced.
    assert_eq!(development.clips, [2.0, 1.0, 4.0]);
    // BT.2020 from BT.2020, at the gain and reference white.
    for (row, weights) in development.matrix.iter().enumerate() {
        for (column, &weight) in weights.iter().enumerate() {
            let expected = if row == column {
                4.0 * 203.0 / 10_000.0
            } else {
                0.0
            };
            assert!(
                (weight - expected).abs() < 1e-6,
                "{row}, {column}: {weight}"
            );
        }
    }
    assert!((development.peak_nits() - 812.0).abs() < 0.01);
    // No brighter than PQ goes.
    let mut bright = mosaic((4, 4), [0; 4], [0.0; 3]);
    // SAFETY: the frame is ours, its side data a `sys::RawColorParams`.
    unsafe {
        let side = ffi::av_frame_get_side_data(
            bright.as_mut_ptr(),
            ffi::AVFrameSideDataType::AV_FRAME_DATA_RAW_COLOR_PARAMS,
        );
        (*(*side).data.cast::<sys::RawColorParams>()).codec.gain =
            ffi::AVRational { num: 100, den: 1 };
    }
    assert_eq!(Development::of(&bright).unwrap().peak_nits(), 10_000.0);
    // No white above black.
    let mut flat = frame::Video::new(Pixel::BAYER_RGGB16LE, 4, 4);
    set_params(
        &mut flat,
        sys::RAW_COLOR_PARAMS_PRORES_RAW,
        [WHITE, WHITE],
        BT2020_TO_XYZ,
    );
    assert!(Development::of(&flat).is_none());
    // A number over nothing, or no balance.
    let mut over_nothing = mosaic((4, 4), [0; 4], [0.0; 3]);
    // SAFETY: the frame is ours, its side data a `sys::RawColorParams`.
    unsafe {
        let side = ffi::av_frame_get_side_data(
            over_nothing.as_mut_ptr(),
            ffi::AVFrameSideDataType::AV_FRAME_DATA_RAW_COLOR_PARAMS,
        );
        (*(*side).data.cast::<sys::RawColorParams>())
            .codec
            .color_matrix[1][2]
            .den = 0;
    }
    assert!(Development::of(&over_nothing).is_none());
    let mut unbalanced = mosaic((4, 4), [0; 4], [0.0; 3]);
    // SAFETY: as above.
    unsafe {
        let side = ffi::av_frame_get_side_data(
            unbalanced.as_mut_ptr(),
            ffi::AVFrameSideDataType::AV_FRAME_DATA_RAW_COLOR_PARAMS,
        );
        (*(*side).data.cast::<sys::RawColorParams>())
            .codec
            .wb_blue
            .num = 0;
    }
    assert!(Development::of(&unbalanced).is_none());
}

#[test]
fn a_crop_leaving_nothing_leaves_no_window() {
    let mut frame = frame::Video::new(Pixel::BAYER_RGGB16LE, 8, 6);
    set_crop(&mut frame, [4, 4, 0, 0]);
    assert_eq!(Window::of(&frame), None);
    set_crop(&mut frame, [0, 0, 3, 3]);
    assert_eq!(Window::of(&frame), None);
    set_crop(&mut frame, [usize::MAX, 1, 0, 0]);
    assert_eq!(Window::of(&frame), None);
    set_crop(&mut frame, [3, 4, 2, 3]);
    assert_eq!(
        Window::of(&frame),
        Some(Window {
            left: 3,
            top: 2,
            width: 1,
            height: 1
        })
    );
}

#[test]
fn mirrors_about_the_first_and_last_keeping_each_color() {
    assert_eq!([-2, -1, 0, 5].map(|place| mirror(place, 10)), [2, 1, 0, 5]);
    assert_eq!([9, 10, 11].map(|place| mirror(place, 10)), [9, 8, 7]);
    assert_eq!([-2, 0, 2].map(|place| mirror(place, 1)), [0, 0, 0]);
}

#[test]
fn demosaics_colors_changing_evenly_as_they_are() {
    // Each color a plane leaning its own way.
    let light = |x: usize, y: usize| {
        let (x, y) = (x as f32, y as f32);
        [
            0.1 + 0.02 * x + 0.01 * y,
            0.3 - 0.01 * x + 0.03 * y,
            0.2 + 0.015 * x - 0.02 * y,
        ]
    };
    let width = 9;
    let samples: Vec<f32> = (0..9 * width)
        .map(|at| {
            let (x, y) = (at % width, at / width);
            let color = match Site::of(x, y) {
                Site::Red => 0,
                Site::GreenByRed | Site::GreenByBlue => 1,
                Site::Blue => 2,
            };
            light(x, y)[color]
        })
        .collect();
    for (x, y) in [(4, 4), (5, 4), (4, 5), (5, 5)] {
        let site = Site::of(x, y);
        let rows = std::array::from_fn(|k| &samples[(y + k - 2) * width..][..width]);
        let developed = demosaic(rows, x, site, |sample| sample);
        for (got, expected) in developed.iter().zip(light(x, y)) {
            assert!(
                (got - expected).abs() < 1e-5,
                "{site:?}: {developed:?}, not {:?}",
                light(x, y)
            );
        }
    }
}

/// Malvar, He and Cutler's filters, in eighths, over the 5×5 samples
/// round the one developed: green at red or blue; red at green in a red
/// row, or blue at green in a blue one; and red at blue, or blue at red.
const GREEN: [[f32; 5]; 5] = [
    [0.0, 0.0, -1.0, 0.0, 0.0],
    [0.0, 0.0, 2.0, 0.0, 0.0],
    [-1.0, 2.0, 4.0, 2.0, -1.0],
    [0.0, 0.0, 2.0, 0.0, 0.0],
    [0.0, 0.0, -1.0, 0.0, 0.0],
];
const ALONG_ROW: [[f32; 5]; 5] = [
    [0.0, 0.0, 0.5, 0.0, 0.0],
    [0.0, -1.0, 0.0, -1.0, 0.0],
    [-1.0, 4.0, 5.0, 4.0, -1.0],
    [0.0, -1.0, 0.0, -1.0, 0.0],
    [0.0, 0.0, 0.5, 0.0, 0.0],
];
const ACROSS: [[f32; 5]; 5] = [
    [0.0, 0.0, -1.5, 0.0, 0.0],
    [0.0, 2.0, 0.0, 2.0, 0.0],
    [-1.5, 0.0, 6.0, 0.0, -1.5],
    [0.0, 2.0, 0.0, 2.0, 0.0],
    [0.0, 0.0, -1.5, 0.0, 0.0],
];

#[test]
fn demosaics_by_malvar_he_and_cutlers_filters() {
    let own =
        std::array::from_fn(|y| std::array::from_fn(|x| if (x, y) == (2, 2) { 8.0 } else { 0.0 }));
    let along_column = std::array::from_fn(|y| std::array::from_fn(|x| ALONG_ROW[x][y]));
    let filters = [
        (Site::Red, [own, GREEN, ACROSS]),
        (Site::GreenByRed, [ALONG_ROW, own, along_column]),
        (Site::GreenByBlue, [along_column, own, ALONG_ROW]),
        (Site::Blue, [ACROSS, GREEN, own]),
    ];
    // Each sample alone, as each filter weighs it.
    for (site, [red, green, blue]) in filters {
        for (y, x) in (0..5).flat_map(|y| (0..5).map(move |x| (y, x))) {
            let mut samples = [[0.0_f32; 5]; 5];
            samples[y][x] = 1.0;
            let rows = std::array::from_fn(|k| &samples[k][..]);
            let weights = [red[y][x], green[y][x], blue[y][x]].map(|weight| weight / 8.0);
            assert_eq!(
                demosaic(rows, 2, site, |sample| sample),
                weights,
                "{site:?} at {x}, {y}"
            );
        }
    }
}

#[test]
fn a_cameras_colors_become_bt2020s() {
    // BT.709's RGB to XYZ, as a camera's matrix.
    const BT709_TO_XYZ: [[f64; 3]; 3] = [
        [0.412_390_8, 0.357_584_3, 0.180_480_8],
        [0.212_639_0, 0.715_168_7, 0.072_192_3],
        [0.019_330_8, 0.119_194_8, 0.950_532_2],
    ];
    // BT.2087's BT.709 to BT.2020.
    const BT709_TO_BT2020: [[f32; 3]; 3] = [
        [0.6274, 0.3293, 0.0433],
        [0.0691, 0.9195, 0.0114],
        [0.0164, 0.0880, 0.8956],
    ];
    let raw = mosaic_of((4, 4), [0; 4], BT709_TO_XYZ, |_, _| [0.0; 3]);
    let development = Development::of(&raw).unwrap();
    let light = 4.0 * 203.0 / 10_000.0;
    for (row, weights) in development.matrix.iter().enumerate() {
        for (column, &weight) in weights.iter().enumerate() {
            let expected = BT709_TO_BT2020[row][column] * light;
            assert!(
                (weight - expected).abs() < 2e-4 * light,
                "{row}, {column}: {weight}, not {expected}"
            );
        }
    }
    // BT.709's red, developed.
    let red = mosaic_of((8, 8), [0; 4], BT709_TO_XYZ, |_, _| [0.25, 0.0, 0.0]);
    let nits = BT709_TO_BT2020.map(|row| row[0] * white());
    assert_all(&developed(&red), codes(nits));
}

#[test]
fn rows_develop_in_turn_as_they_change() {
    // Tall enough for each band of rows to have a few pairs; brighter by
    // the row, which the filters keep as it is.
    let ramp = |_, y: usize| [0.002 * y as f64; 3];
    let raw = mosaic_of((8, 264), [2, 2, 4, 4], BT2020_TO_XYZ, ramp);
    let frame = developed(&raw);
    let [luma, ..] = samples(&frame);
    for (y, row) in luma.iter().enumerate() {
        let nits = (4.0 * 0.002 * (y + 4) as f64) as f32 * white();
        let [code, ..] = codes([nits; 3]);
        for (x, &sample) in row.iter().enumerate() {
            assert!(
                sample.abs_diff(code) <= 1,
                "({x}, {y}) is {sample}, not {code}"
            );
        }
    }
}

/// The BT.2020 light, in nits, `frame` shows at (`x`, `y`), from its
/// 10-bit video-range Y'CbCr.
fn light_at(frame: &frame::Video, x: usize, y: usize) -> [f32; 3] {
    let [luma, blue, red] = samples(frame);
    let [kr, kg, kb] = BT2020_LUMA;
    let luma = (f32::from(luma[y][x]) - 64.0) / 876.0;
    let cb = (f32::from(blue[y / 2][x / 2]) - 512.0) / 896.0;
    let cr = (f32::from(red[y / 2][x / 2]) - 512.0) / 896.0;
    let r = luma + 2.0 * (1.0 - kr) * cr;
    let b = luma + 2.0 * (1.0 - kb) * cb;
    let g = (luma - kr * r - kb * b) / kg;
    [r, g, b].map(pq_to_nits)
}

/// How alike two colors' hues are: 1 for the same, as the cosine of the
/// angle between the ways their colors are from their mean.
fn alike(one: [f32; 3], other: [f32; 3]) -> f32 {
    let away = |color: [f32; 3]| {
        let mean = color.iter().sum::<f32>() / 3.0;
        let away = color.map(|c| c - mean);
        let length = away.iter().map(|c| c * c).sum::<f32>().sqrt();
        away.map(|c| c / length)
    };
    let (one, other) = (away(one), away(other));
    (0..3).map(|c| one[c] * other[c]).sum()
}

/// The light of a mosaic all of `light`, as it develops.
fn shown(light: [f64; 3]) -> [f32; 3] {
    light_at(&developed(&mosaic((8, 8), [0; 4], light)), 3, 3)
}

#[test]
fn highlights_past_white_in_one_color_or_two_keep_their_hue_and_detail() {
    // Pairs clipping at white makes alike: red past white, then red and
    // blue, each under its sensor's white.
    let pairs = [
        ([1.2, 0.6, 0.3], [1.9, 0.6, 0.3]),
        ([1.2, 0.3, 1.2], [1.9, 0.3, 1.2]),
    ];
    let peak = GAIN as f32 * white();
    for (one, other) in pairs {
        let (seen, other_seen) = (shown(one), shown(other));
        for (light, seen) in [(one, seen), (other, other_seen)] {
            let light = light.map(|c| c as f32);
            let kept = alike(seen, light);
            assert!(kept > 0.998, "{seen:?} hasn't {light:?}'s hue: {kept}");
            // No part past the camera's peak.
            assert!(seen.iter().all(|&part| part < 1.01 * peak), "{seen:?}");
        }
        // Not clipping's hue, which the brighter has furthest to turn.
        let clipped = other.map(|c| c.min(1.0) as f32);
        let as_clipped = alike(other_seen, clipped);
        assert!(as_clipped < 0.98, "{other_seen:?}: {as_clipped}");
        assert!(alike(seen, other_seen) < 0.995, "{seen:?} {other_seen:?}");
    }
}

#[test]
fn a_color_the_sensor_clipped_is_taken_as_the_brightest_so_never_turns_pink() {
    // Green at its sensor's white, which says only that it's at least
    // that bright, red past white and blue under it: yellow, as clipping
    // makes it, not the orange-pink of green as it's read.
    let [red, green, blue] = shown([1.9, 1.0, 0.6]);
    assert!(
        green >= 0.99 * red && blue < 0.9 * green,
        "{red}, {green}, {blue}"
    );
}

#[test]
fn nothing_developed_is_brighter_than_the_cameras_peak() {
    // A camera whose red is past BT.2020's: in it, brighter in red than
    // white is.
    let wider = [[1.2, -0.1, -0.1], [-0.1, 1.2, -0.1], [-0.1, -0.1, 1.2]];
    let camera = std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            (0..3)
                .map(|k| BT2020_TO_XYZ[row][k] * wider[k][column])
                .sum()
        })
    });
    let raw = mosaic_of((8, 8), [0; 4], camera, |_, _| [1.0, 0.0, 0.0]);
    let peak = Development::of(&raw).unwrap().peak_nits();
    let [red, _, _] = light_at(&developed(&raw), 3, 3);
    assert!((red - peak).abs() < 0.01 * peak, "{red} nits, not {peak}");
}

#[test]
fn pixels_within_reach_of_a_highlight_develop_as_it_does() {
    // Patches past white in red, in grey: two rows apart, each red sample
    // read by rows the other's is, at other columns.
    let light = |x: usize, y: usize| {
        let at = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| {
            xs.contains(&x) && ys.contains(&y)
        };
        if at(4..6, 30..32) || at(12..14, 32..34) {
            [1.9, 0.6, 0.3]
        } else {
            [0.2; 3]
        }
    };
    let raw = mosaic_of((18, 64), [0; 4], BT2020_TO_XYZ, light);
    let development = Development::of(&raw).unwrap();
    let [luma, ..] = samples(&developed(&raw));
    // Each sample white balanced, as the mosaic was made.
    let sample = |x: usize, y: usize| {
        let [red, green, blue] = light(x, y).map(|c| c as f32);
        match Site::of(x, y) {
            Site::Red => red,
            Site::Blue => blue,
            Site::GreenByRed | Site::GreenByBlue => green,
        }
    };
    // From two rows and columns before it to two after, each as a
    // highlight is, and around them as grey is.
    for (y, luma) in luma.iter().enumerate().take(38).skip(24) {
        let grid: [Vec<f32>; 5] =
            std::array::from_fn(|k| (0..18).map(|x| sample(x, y + k - 2)).collect());
        let rows = std::array::from_fn(|k| &grid[k][..]);
        for (x, &shown) in luma.iter().enumerate().take(16).skip(2) {
            let camera = highlight(rows, x, Site::of(x, y), development.clips);
            let nits = development.matrix.map(|weights| {
                let light = (0..3).map(|c| weights[c] * camera[c]).sum::<f32>();
                light.clamp(0.0, development.brightest) * PQ_PEAK_NITS
            });
            let [code, ..] = codes(nits);
            assert!(
                shown.abs_diff(code) <= 1,
                "({x}, {y}) is {shown}, not {code}"
            );
        }
    }
}

#[test]
fn a_pixel_reads_past_white_where_its_filters_read_a_sample_that_is() {
    // The samples Malvar, He and Cutler's filters read, of the 5×5.
    let read = |x: usize, y: usize| {
        let (dx, dy) = (x.abs_diff(2), y.abs_diff(2));
        (dx == 0 || dy == 0) || (dx == 1 && dy == 1)
    };
    for (y, x) in (0..5).flat_map(|y| (0..5).map(move |x| (y, x))) {
        let mut samples = [[1.0_f32; 5]; 5];
        samples[y][x] = 1.01;
        let rows = std::array::from_fn(|k| &samples[k][..]);
        assert_eq!(past_white(rows, 2), read(x, y), "at {x}, {y}");
    }
    let rows = std::array::from_fn(|_| &[1.0_f32; 5][..]);
    assert!(!past_white(rows, 2), "white isn't past it");
}

#[hegel::test]
fn a_hue_given_a_color_keeps_it_within_white_as_bright_as_it_was(tc: hegel::TestCase) {
    use hegel::generators as gs;

    let part = |most: f32| gs::floats::<f32>().min_value(0.0).max_value(most);
    let color: [f32; 3] = std::array::from_fn(|_| tc.draw(part(1.0)));
    let hue: [f32; 3] = std::array::from_fn(|_| tc.draw(part(4.0)));
    let given = with_hue(color, hue);
    let mean = |c: [f32; 3]| c.iter().sum::<f32>() / 3.0;
    let bright = mean(color);
    for part in given {
        assert!(
            (-1e-5..=1.0 + 1e-5).contains(&part),
            "{given:?} past white or black"
        );
    }
    assert!(
        (mean(given) - bright).abs() < 1e-5,
        "{given:?}, not {bright} bright"
    );
    // Away from grey, as the hue is, if at all.
    let away = given.map(|c| c - bright);
    let toward = hue.map(|c| c - mean(hue));
    let length = |v: [f32; 3]| v.iter().map(|c| c * c).sum::<f32>().sqrt();
    if length(away) > 1e-4 {
        let along = (0..3).map(|c| away[c] * toward[c]).sum::<f32>();
        let cosine = along / (length(away) * length(toward));
        assert!(cosine > 0.999, "{given:?} isn't {hue:?}'s hue");
    }
}
