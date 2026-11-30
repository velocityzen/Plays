//! Subtitles drawn into a cast's frames as its re-encoding draws them,
//! for the benchmarks: a bitmap or text drawn into patches of a frame, as
//! when what shows changes, and those blended into each frame.

use ffmpeg::ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL;
use ffmpeg::ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084;
use ffmpeg::format::Pixel;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
use subtitles::render::raster::Target;

use crate::encode::Colors;
use crate::overlay::{self, Coding, Image, Patch};
use crate::text::Tiles;

/// What's drawn into frames: their patches.
pub struct Drawn(Vec<Patch>);

impl Drawn {
    /// How many patches, and how many of their pixels.
    pub fn size(&self) -> (usize, usize) {
        (
            self.0.len(),
            self.0.iter().map(|patch| patch.pixels.len()).sum(),
        )
    }
}

/// A frame of `size`, mid-grey: P010 if `ten_bit`, else NV12.
pub fn frame(size: (u32, u32), ten_bit: bool) -> frame::Video {
    let format = if ten_bit { Pixel::P010LE } else { Pixel::NV12 };
    let mut frame = frame::Video::new(format, size.0, size.1);
    for plane in 0..2 {
        let (data, _) = ffmpeg_safe::plane_mut(&mut frame, plane).expect("a frame made here");
        if ten_bit {
            for sample in data.as_chunks_mut::<2>().0 {
                *sample = (512u16 << 6).to_le_bytes();
            }
        } else {
            data.fill(128);
        }
    }
    frame
}

/// How a frame is coded: HDR10's if it's 10-bit, else SDR's BT.709.
fn coding(height: u32, ten_bit: bool) -> Coding {
    let hdr10 = Colors {
        primaries: None,
        transfer: Some(AVCOL_TRC_SMPTE2084),
        space: Some(AVCOL_SPC_BT2020_NCL),
    };
    Coding::of(ten_bit.then_some(&hdr10), height)
}

/// A bitmap subtitle's image, on its canvas.
pub struct Bitmap {
    image: Image,
    canvas: (u32, u32),
}

impl Bitmap {
    /// `size` pixels at `at` on `canvas`, each an index into `palette`
    /// (`0xAARRGGBB`).
    pub fn new(
        canvas: (u32, u32),
        at: (i32, i32),
        size: (usize, usize),
        indices: Vec<u8>,
        palette: Vec<u32>,
    ) -> Self {
        let image = Image {
            x: at.0,
            y: at.1,
            width: size.0,
            height: size.1,
            indices,
            palette,
        };
        Self { image, canvas }
    }

    /// Drawn into frames of `size`, its canvas stretched over them, as
    /// when its display set shows: P010's HDR10 colors if `ten_bit`.
    pub fn drawn(&self, size: (u32, u32), ten_bit: bool) -> Drawn {
        let coding = coding(size.1, ten_bit);
        let size = (size.0 as usize, size.1 as usize);
        Drawn(
            overlay::patch(&self.image, (self.canvas, [0.0, 1.0]), size, &coding)
                .into_iter()
                .collect(),
        )
    }
}

/// A frame's tiles, to draw text into.
pub struct TextTiles(Tiles);

impl TextTiles {
    /// For frames of `size`: P010's HDR10 colors if `ten_bit`.
    pub fn new(size: (u32, u32), ten_bit: bool) -> Self {
        Self(Tiles::new(
            (size.0 as usize, size.1 as usize),
            coding(size.1, ten_bit),
        ))
    }

    /// Those drawn into.
    pub fn drawn(self) -> Drawn {
        Drawn(self.0.patches())
    }
}

impl Target for TextTiles {
    fn size(&self) -> (usize, usize) {
        self.0.size()
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        self.0.signal(srgb)
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        self.0.blend(x, y, signal, alpha);
    }
}

/// Blend `drawn` into `frame`, as into each frame while it shows.
pub fn blend(frame: &mut frame::Video, drawn: &Drawn) {
    overlay::blend(frame, &drawn.0);
}
