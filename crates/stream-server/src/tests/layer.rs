//! What a layer blended on the GPU (`layer+macos.rs`, `vulkan.rs`) is
//! tested against: frames coded as a cast's are, any of their samples, and
//! what the CPU blends into them.

use std::sync::Arc;

use ffmpeg::ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL;
use ffmpeg::ffi::AVColorTransferCharacteristic::{AVCOL_TRC_ARIB_STD_B67, AVCOL_TRC_SMPTE2084};
use ffmpeg::format::Pixel;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
use gpui::{SharedString, WindowTextSystem};
use hegel::TestCase;
use hegel::generators::{self as gs, Generator};
use subtitles::render::{CueLayout, Places, raster};
use subtitles::text::parse_plain;
use subtitles::{CueContent, Matrix, Rgb, Showing, SubtitleEdge, SubtitleStyle, YCbCr};

use crate::blend::{self, Tiles};
use crate::encode::Colors;
use crate::overlay::{Coding, Image};
use crate::text::Picture;

/// The frames drawn into, odd sizes too, whose last chroma samples cover
/// fewer pixels.
pub const SIZES: [(u32, u32); 4] = [(16, 10), (48, 26), (30, 64), (17, 11)];

/// How frames are coded: SDR in BT.709 and BT.601, and HDR10 and HLG.
pub fn codings() -> Vec<Coding> {
    let bt2020 = |transfer| Colors {
        primaries: None,
        transfer: Some(transfer),
        space: Some(AVCOL_SPC_BT2020_NCL),
    };
    vec![
        Coding::of(None, 1080),
        Coding::of(Some(&Colors::default()), 480),
        Coding::of(Some(&bt2020(AVCOL_TRC_SMPTE2084)), 2160),
        Coding::of(Some(&bt2020(AVCOL_TRC_ARIB_STD_B67)), 2160),
    ]
}

/// A frame of `size`, P010 if `ten_bit`, else NV12, each of its samples
/// from `code`, as many as there are codes.
pub fn filled(size: (u32, u32), ten_bit: bool, mut code: impl FnMut() -> u16) -> frame::Video {
    let format = if ten_bit { Pixel::P010LE } else { Pixel::NV12 };
    let mut frame = frame::Video::new(format, size.0, size.1);
    for plane in 0..2 {
        let rows = if plane == 0 {
            size.1
        } else {
            size.1.div_ceil(2)
        } as usize;
        let (data, stride) = ffmpeg_safe::plane_mut(&mut frame, plane).unwrap();
        for row in data.chunks_mut(stride).take(rows) {
            if ten_bit {
                for sample in row.as_chunks_mut::<2>().0 {
                    *sample = (code() << 6).to_le_bytes();
                }
            } else {
                row.fill_with(|| code() as u8);
            }
        }
    }
    frame
}

/// Each sample of `frame`'s planes, as many as hold its pixels: luma's,
/// then chroma's.
pub fn samples(frame: &frame::Video) -> Vec<u16> {
    let ten_bit = frame.format() == Pixel::P010LE;
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    let mut samples = Vec::new();
    for (plane, (across, rows)) in [(width, height), (width.div_ceil(2) * 2, height.div_ceil(2))]
        .into_iter()
        .enumerate()
    {
        let (data, stride) = ffmpeg_safe::plane(frame, plane).unwrap();
        for row in data.chunks(stride).take(rows) {
            if ten_bit {
                let row = row.as_chunks::<2>().0;
                samples.extend(row[..across].iter().map(|&s| u16::from_le_bytes(s) >> 6));
            } else {
                samples.extend(row[..across].iter().map(|&s| u16::from(s)));
            }
        }
    }
    samples
}

/// Whether each of `made`'s samples is within `codes` of `expected`'s.
pub fn within(made: &frame::Video, expected: &frame::Video, codes: u16) -> Result<(), String> {
    let (made, expected) = (samples(made), samples(expected));
    match made
        .iter()
        .zip(&expected)
        .position(|(a, b)| a.abs_diff(*b) > codes)
    {
        None => Ok(()),
        Some(at) => Err(format!(
            "sample {at} is {}, not {}, of {}",
            made[at],
            expected[at],
            made.len()
        )),
    }
}

/// `images`, whose canvas goes as `placement` has it, blended into `frame`
/// as the CPU blends them.
pub fn blended_on_cpu(
    frame: &frame::Video,
    images: &[Image],
    placement: ((u32, u32), [f64; 2]),
    coding: &Coding,
) -> frame::Video {
    let size = (frame.width() as usize, frame.height() as usize);
    let mut cpu = frame.clone();
    let patches: Vec<_> = images
        .iter()
        .filter_map(|image| blend::patch(image, placement, size, coding))
        .collect();
    blend::blend(&mut cpu, &patches);
    cpu
}

/// A display set's image to blend into a frame.
pub struct Case {
    pub frame: frame::Video,
    pub image: Image,
    /// Where the set's canvas goes.
    pub placement: ((u32, u32), [f64; 2]),
    pub coding: Coding,
}

/// Any frame of `SIZES`, and any image, its palette and where its canvas
/// goes.
pub fn any_case(tc: &TestCase) -> Case {
    let size = tc.draw(gs::sampled_from(SIZES.to_vec()));
    let ten_bit = tc.draw(gs::booleans());
    let coding = tc.draw(gs::sampled_from(codings()));
    let most = if ten_bit { 1023 } else { 255 };
    let frame = filled(size, ten_bit, || {
        tc.draw(gs::integers::<u16>().max_value(most))
    });
    // Often the widest, and the image too, so that narrowed, a pixel of
    // the frame takes many of the image's.
    let canvas = (
        tc.draw(hegel::one_of!(
            gs::just(80),
            gs::integers::<u32>().min_value(4).max_value(80)
        )),
        tc.draw(gs::integers::<u32>().min_value(4).max_value(80)),
    );
    // Stretched over the frame, or fitted to its height and centred, as
    // narrow as an eighth of it or four times as wide.
    let width = hegel::one_of!(
        gs::sampled_from(vec![0.125, 4.0]),
        gs::floats::<f64>().min_value(0.125).max_value(4.0),
    );
    let across = tc.draw(hegel::one_of!(
        gs::just([0.0, 1.0]),
        width.map(|width| [(1.0 - width) / 2.0, width]),
    ));
    let (width, height) = (
        tc.draw(hegel::one_of!(
            gs::just(24),
            gs::integers::<usize>().min_value(1).max_value(24)
        )),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(24)),
    );
    let colors = tc.draw(gs::integers::<usize>().min_value(1).max_value(6));
    // Some past the palette, which are clear.
    let index = || gs::integers::<u8>().max_value(colors as u8 + 1);
    let image = Image {
        x: tc.draw(
            gs::integers::<i32>()
                .min_value(-6)
                .max_value(canvas.0 as i32),
        ),
        y: tc.draw(
            gs::integers::<i32>()
                .min_value(-6)
                .max_value(canvas.1 as i32),
        ),
        width,
        height,
        indices: (0..width * height).map(|_| tc.draw(index())).collect(),
        palette: (0..colors)
            .map(|_| tc.draw(gs::integers::<u32>()))
            .collect(),
    };
    Case {
        frame,
        image,
        placement: (canvas, across),
        coding,
    }
}

/// A DVD subpicture's line at `x`, `y`, of white and half-clear black.
pub fn line(x: i32, y: i32) -> Image {
    Image {
        x,
        y,
        width: 40,
        height: 6,
        indices: (0..240).map(|at| (at % 5 % 3) as u8).collect(),
        palette: vec![0, 0xFFFF_FFFF, 0x8000_0000],
    }
}

/// An image all of a 17 by 11 frame, of three colors.
pub fn odd_whole() -> Image {
    Image {
        x: 0,
        y: 0,
        width: 17,
        height: 11,
        indices: (0..187).map(|at| (at % 3) as u8).collect(),
        palette: vec![0xFFFF_FFFF, 0xC0E0_4010, 0x6010_80F0],
    }
}

/// A 6 by 5 image at 4, 2, its first column and last row clear: drawn,
/// it's bounded by 5, 2 to 10, 6.
pub fn bordered() -> Image {
    Image {
        x: 4,
        y: 2,
        width: 6,
        height: 5,
        indices: (0..30)
            .map(|at| u8::from(at % 6 != 0 && at / 6 != 4))
            .collect(),
        palette: vec![0, 0x80FF_FFFF],
    }
}

/// An image all of whose pixels are clear.
pub fn clear() -> Image {
    Image {
        x: 2,
        y: 2,
        width: 4,
        height: 4,
        indices: vec![0; 16],
        palette: vec![0x00FF_FFFF],
    }
}

/// Text to draw, and how, on a picture coded in BT.709.
pub struct Words {
    pub showing: Showing,
    pub picture: Picture,
    pub font: SharedString,
}

impl Words {
    /// "Hello there" in `font`, on a picture of `size`.
    pub fn new(size: (u32, u32), font: &str) -> Self {
        Self {
            showing: Arc::from(vec![Arc::new(CueContent {
                texts: vec![parse_plain("Hello there").unwrap()],
                bitmaps: Vec::new(),
            })]),
            picture: Picture::new(
                size,
                YCbCr {
                    matrix: Matrix::Bt709,
                    full_range: false,
                },
            ),
            font: SharedString::from(font.to_owned()),
        }
    }

    /// The words drawn in `style` by the CPU's raster, and blended into
    /// `frame`.
    pub fn blended_on_cpu(
        &self,
        frame: &frame::Video,
        style: &SubtitleStyle,
        text_system: &WindowTextSystem,
        coding: Coding,
    ) -> frame::Video {
        let size = (frame.width(), frame.height());
        let mut cpu = frame.clone();
        let paints = raster::text_overlay(
            CueLayout {
                cues: &self.showing,
                style,
                font: &self.font,
                framing: Some(&self.picture),
                places: &mut Places::default(),
                text_system,
            },
            (size.0 as f32, size.1 as f32),
        );
        let mut tiles = Tiles::new((size.0 as usize, size.1 as usize), coding);
        raster::draw_text(&mut tiles, &paints, text_system);
        blend::blend(&mut cpu, &tiles.patches());
        cpu
    }
}

/// How text is drawn, and in which frames' colors, and within how many
/// codes the GPU blends it of the CPU: in SDR, and in HDR where nothing's
/// drawn under a glyph's fill but its color, but for an outline's edge,
/// which they sample apart by two codes of HLG's white. Where a fill meets
/// an outline of another color, gpui blends them in sRGB before they're
/// taken to PQ or HLG, as the player and screenshots do, where the CPU
/// blended them after.
pub fn text_cases() -> Vec<(Coding, SubtitleStyle, u16)> {
    let outlined = SubtitleStyle::default();
    let plain = SubtitleStyle {
        edge: SubtitleEdge::None,
        ..outlined.clone()
    };
    let one_color = SubtitleStyle {
        edge_color: outlined.color,
        ..outlined.clone()
    };
    // Each of red, green and blue apart from luma.
    let colored = SubtitleStyle {
        color: Rgb(0x00FF_C020),
        edge_color: Rgb(0x0020_50C0),
        ..outlined.clone()
    };
    let colored_plain = SubtitleStyle {
        edge: SubtitleEdge::None,
        ..colored.clone()
    };
    let [sdr, _, pq, hlg] = codings()[..] else {
        unreachable!()
    };
    vec![
        (sdr, outlined, 1),
        (sdr, colored, 1),
        (pq, plain.clone(), 1),
        (pq, colored_plain.clone(), 1),
        (hlg, colored_plain, 1),
        (hlg, plain, 1),
        (pq, one_color.clone(), 1),
        (hlg, one_color, 2),
    ]
}

/// A layer over the picture fitted in frames, bars around it, blends into
/// the picture what it would into the picture alone: within a code, as the
/// GPU blends.
#[test]
fn a_layer_over_a_fitted_picture_blends_into_the_picture_alone() {
    use super::{Drawn, Layer};
    use crate::adjust::pad;

    let image = crate::overlay::tests::bar(1, 1, 5, 2);
    let placement = ((8, 4), [0.0, 1.0]);
    let coding = Coding::of(None, 10);
    for ten_bit in [false, true] {
        let mut code = 0;
        let picture = filled((8, 4), ten_bit, || {
            code = (code + 37) % 200 + 20;
            code
        });
        let frame = pad(&picture, (16, 10), (4, 2));
        let mut layer = Layer::over([4, 2, 8, 4]);
        layer.draw_images(
            Drawn::Set(1),
            std::slice::from_ref(&image),
            placement,
            &coding,
        );
        let mut blended = frame.clone();
        layer.blend_into(&mut blended).unwrap();
        let alone = blended_on_cpu(&picture, std::slice::from_ref(&image), placement, &coding);
        let expected = pad(&alone, (16, 10), (4, 2));
        assert_ne!(samples(&expected), samples(&frame), "drawn in");
        if let Err(err) = within(&blended, &expected, 1) {
            panic!("ten bits {ten_bit}: {err}");
        }
    }
}

/// The layer's shaders take HDR's light from hdr's prelude, which they're
/// compiled after, and write none of it again.
#[test]
fn the_layers_shaders_take_hdrs_light_from_the_prelude_alone() {
    use ::hdr::shaders::{METAL, WGSL, repeated};
    let metal = include_str!("../layer.metal");
    let wgsl = include_str!("../layer.wgsl");
    assert_eq!(repeated(metal, METAL), Vec::<&str>::new(), "Metal's");
    assert_eq!(repeated(wgsl, WGSL), Vec::<&str>::new(), "WGSL's");
    for shader in [metal, wgsl] {
        assert!(shader.contains("nits_to_pq(") && shader.contains("scene_to_hlg("));
    }
}

/// The layer's WGSL after hdr's prelude, as Vulkan's renderer compiles it,
/// is valid as Blade takes it: its bindings are set as its pipelines are
/// made.
#[test]
fn the_layers_wgsl_is_valid_after_the_prelude() {
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    let source = ::hdr::shaders::wgsl(include_str!("../layer.wgsl"));
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
    Validator::new(
        ValidationFlags::all() ^ ValidationFlags::BINDINGS,
        Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
}
