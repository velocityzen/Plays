//! Helpers for benchmarks and tests of the code that re-encodes video.
//!
//! These helpers are for benchmarks:
//!
//! - [`Bitmap`] and [`TextTiles`] draw subtitles into patches on the CPU, and
//!   [`blend()`] puts the patches into a frame.
//! - `Gpu` does the same on the GPU, on macOS.
//! - [`HdrRows`] converts the rows of an HDR frame.
//!
//! These helpers are for tests:
//!
//! - [`encodes_here`] tells if this computer has a hardware encoder.
//! - [`ffmpeg()`] runs the `ffmpeg` tool.
//! - [`nothing_listens_at`] tells if a port is closed.
//! - [`cues`] reads the cues of a subtitle file.

use std::io::{self, Read};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, mpsc};

use ffmpeg::ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL;
use ffmpeg::ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084;
use ffmpeg::format::Pixel;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
use network::lock;
#[cfg(target_os = "macos")]
use subtitles::Showing;
use subtitles::typeset::Target;
#[cfg(target_os = "macos")]
use subtitles::typeset::Typeset;

use crate::blend::{self, Patch, Tiles};
use crate::encode::{Colors, Encoders};
use crate::hdr::{Conversion, Converter};
#[cfg(target_os = "macos")]
use crate::layer::{self, Blend, Frames, Layer, Text};
use crate::media::{Opener, Source};
use crate::overlay::{Coding, Image};
use crate::{Served, Server, SubtitleSource, VideoCodec};

/// Creates a server whose table of casts no other server uses.
///
/// For the address, see [`Server::on`].
pub fn server(address: SocketAddr) -> Server {
    let served = Mutex::new(Served::default());
    Server::on(address, move |work| work(&mut lock(&served)))
}

/// Returns `true` if this computer has a hardware encoder for a codec.
///
/// The function tries a picture of 1280×720 pixels, with 10 bits for each
/// color sample if `ten_bit` is `true`. If there is no encoder, it reports a
/// skipped test, and the test must then return.
pub fn encodes_here(codec: VideoCodec, ten_bit: bool) -> bool {
    crate::init();
    let here = Encoders::default()
        .video(codec, 1280, 720, ten_bit)
        .is_some();
    if !here {
        let depth = if ten_bit { 10 } else { 8 };
        test_skipped::skip(
            test_skipped::Need::Encoder,
            &format!("no {depth}-bit {codec:?} hardware encoder here"),
        );
    }
    here
}

/// Returns all cues of the first stream of a subtitle file.
///
/// Each cue has its start and its end in seconds, and its texts. The texts are
/// in the form that a cast draws into the video. The fonts of the file are not
/// loaded.
///
/// # Panics
///
/// Panics if the file cannot be read.
pub fn cues(path: &Path) -> Vec<(f64, f64, Vec<subtitles::Text>)> {
    let file = SubtitleSource::File {
        path: path.to_owned(),
        stream: 0,
        encoding: None,
        class: None,
    };
    let media = Source::File("unused.mp4".into());
    let (stop, (loader, _)) = (Arc::default(), mpsc::channel());
    let opener = Opener::default();
    let cues = crate::subtitles::read(&file, (&media, &opener), stop, Some(&loader), None);
    let cues = cues.expect("reading the subtitles");
    cues.into_iter()
        .map(|cue| (cue.start, cue.end, cue.texts))
        .collect()
}

/// Returns a command that runs the `ffmpeg` tool without input from the
/// terminal.
///
/// Without this option, `ffmpeg` can leave the terminal in raw mode, in which
/// the terminal does not show what you type.
pub fn ffmpeg() -> Command {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.arg("-nostdin");
    ffmpeg
}

/// Returns `true` if no program listens at an address.
///
/// The function tries to connect. It returns `true` if the connection is
/// refused, or if it is reset before any data arrives. On macOS, a closed
/// listener can reset a connection while another thread starts a process.
pub fn nothing_listens_at(at: SocketAddr) -> bool {
    let Ok(mut open) = TcpStream::connect(at) else {
        return true;
    };
    matches!(
        open.read(&mut [0]),
        Err(err) if err.kind() == io::ErrorKind::ConnectionReset
    )
}

/// Subtitles that are ready to go into frames.
pub struct Drawn(Vec<Patch>);

impl Drawn {
    /// Returns the number of patches, and the number of pixels in all of them.
    pub fn size(&self) -> (usize, usize) {
        (
            self.0.len(),
            self.0.iter().map(|patch| patch.pixels.len()).sum(),
        )
    }
}

/// Returns a gray frame of a size in pixels.
///
/// The format is P010 if `ten_bit` is `true`, and NV12 otherwise.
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

/// A bitmap subtitle image on its canvas.
pub struct Bitmap {
    image: Image,
    canvas: (u32, u32),
}

impl Bitmap {
    /// Creates an image of `size` pixels at the position `at` on a canvas.
    ///
    /// `indices` has one entry for each pixel, row by row. Each entry selects
    /// a color from `palette`, which has colors in the form `0xAARRGGBB`.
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

    /// Draws the image for frames of a size, with its canvas stretched over
    /// the frame.
    ///
    /// The colors are HDR10 if `ten_bit` is `true`, and SDR otherwise.
    pub fn drawn(&self, size: (u32, u32), ten_bit: bool) -> Drawn {
        let coding = coding(size.1, ten_bit);
        let size = (size.0 as usize, size.1 as usize);
        Drawn(
            blend::patch(&self.image, (self.canvas, [0.0, 1.0]), size, &coding)
                .into_iter()
                .collect(),
        )
    }
}

/// A frame of small tiles to draw text into.
///
/// A tile takes memory only after something is drawn into it.
pub struct TextTiles(Tiles);

impl TextTiles {
    /// Creates empty tiles for frames of a size in pixels.
    ///
    /// The colors are HDR10 if `ten_bit` is `true`, and SDR otherwise.
    pub fn new(size: (u32, u32), ten_bit: bool) -> Self {
        Self(Tiles::new(
            (size.0 as usize, size.1 as usize),
            coding(size.1, ten_bit),
        ))
    }

    /// Returns the tiles that something was drawn into.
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

/// Blends drawn subtitles into a frame on the CPU.
pub fn blend(frame: &mut frame::Video, drawn: &Drawn) {
    blend::blend(frame, &drawn.0);
}

/// The subtitle layer of a cast on the GPU, with the pixel buffers of its
/// frames.
#[cfg(target_os = "macos")]
pub struct Gpu {
    layer: Layer,
    frames: Frames,
    /// The last frame's blend, waited for as the next frame's sent.
    blending: Option<Blend>,
    coding: Coding,
    /// How many sets have been drawn.
    sets: u64,
}

#[cfg(target_os = "macos")]
impl Gpu {
    /// Creates an empty layer for frames of a size in pixels.
    ///
    /// The frames are P010 in HDR10 if `ten_bit` is `true`, and NV12 in SDR
    /// otherwise.
    ///
    /// # Panics
    ///
    /// Panics if the pixel buffers cannot be created.
    pub fn new(size: (u32, u32), ten_bit: bool) -> Self {
        let format = if ten_bit { Pixel::P010LE } else { Pixel::NV12 };
        Self {
            layer: Layer::new(size),
            frames: Frames::new(format, size).expect("pixel buffers"),
            blending: None,
            coding: coding(size.1, ten_bit),
            sets: 0,
        }
    }

    /// Draws a bitmap subtitle into the layer, in place of the previous
    /// content.
    ///
    /// # Panics
    ///
    /// Panics if the GPU cannot draw it.
    pub fn draw_bitmap(&mut self, bitmap: &Bitmap) {
        self.sets += 1;
        let images = std::slice::from_ref(&bitmap.image);
        let placement = (bitmap.canvas, [0.0, 1.0]);
        let drawn = layer::Drawn::Set(self.sets);
        self.layer
            .draw_images(drawn, images, placement, &self.coding);
        assert!(self.layer.shows(), "drawn");
    }

    /// Draws text cues into the layer, in place of the previous content.
    ///
    /// # Panics
    ///
    /// Panics if the GPU cannot draw them.
    pub fn draw_text(&mut self, cues: &Showing, typeset: &mut dyn Typeset) {
        let text = Text {
            showing: Arc::clone(cues),
            typeset,
        };
        self.layer.draw_text(text, &self.coding);
        assert!(self.layer.shows(), "drawn");
    }

    /// Copies a frame into a pixel buffer, and starts to blend the layer into
    /// it.
    ///
    /// The function then waits for the blend of the previous frame.
    ///
    /// # Panics
    ///
    /// Panics if the frame cannot be copied, or if a blend fails.
    pub fn send(&mut self, frame: &frame::Video) {
        let buffer = self.frames.copied(frame).expect("copied");
        let blend = if self.layer.shows() {
            let ten_bit = self.frames.ten_bit();
            self.layer.blend(&buffer, ten_bit).expect("blended")
        } else {
            None
        };
        if let Some(last) = std::mem::replace(&mut self.blending, blend) {
            last.done().expect("blended");
        }
    }

    /// Hides the layer in the frames that follow.
    pub fn clear(&mut self) {
        self.layer.clear();
    }
}

/// The rows of a test frame, for a benchmark of the HDR conversion.
///
/// The samples form a ramp along each row.
pub struct HdrRows {
    converter: Converter,
    converting: Converting,
    peak: Option<f32>,
}

enum Converting {
    Fitted(::hdr::Transfer),
    Reshaped {
        reshaping: Box<::hdr::Reshaping>,
        hdr10: bool,
    },
}

impl HdrRows {
    /// Creates a PQ or HLG frame that [`convert`](Self::convert) maps to SDR.
    ///
    /// `size` is in pixels. `peak` is the peak brightness of the video in
    /// nits, or `None` if it is not known.
    pub fn fitted(size: (u32, u32), transfer: ::hdr::Transfer, peak: Option<f32>) -> Self {
        Self {
            converter: Converter::with_ramps(size.0, size.1),
            converting: Converting::Fitted(transfer),
            peak,
        }
    }

    /// Creates a Dolby Vision frame in the IPT color space.
    ///
    /// [`convert`](Self::convert) applies `reshaping`. The result is HDR10 if
    /// `hdr10` is `true`, and SDR otherwise.
    pub fn reshaped(size: (u32, u32), reshaping: ::hdr::Reshaping, hdr10: bool) -> Self {
        Self {
            converter: Converter::with_ramps(size.0, size.1),
            peak: reshaping.peak_nits(),
            converting: Converting::Reshaped {
                reshaping: Box::new(reshaping),
                hdr10,
            },
        }
    }

    /// Returns the number of pixels of the frame.
    pub fn pixels(&self) -> usize {
        self.converter.pixels()
    }

    /// Converts all rows of the frame, on the threads of the current `rayon`
    /// pool.
    pub fn convert(&mut self) {
        let conversion = match &self.converting {
            Converting::Fitted(transfer) => Conversion::ToSdr(*transfer),
            Converting::Reshaped { reshaping, hdr10 } => Conversion::Reshaped {
                reshaping,
                hdr10: *hdr10,
            },
        };
        self.converter.convert(conversion, self.peak);
    }
}

#[cfg(test)]
#[path = "tests/testing.rs"]
mod tests;
