//! What a cast's re-encoding does to its frames, for the benchmarks:
//!
//! - subtitles drawn: a bitmap or text drawn into patches of a frame on the
//!   CPU, as when what shows changes, and those blended into each frame;
//!   and on macOS, drawn into the frames' layer on the GPU, and each frame
//!   copied into a pixel buffer and the layer blended into it
//! - HDR converted for a device: a frame's rows (`HdrRows`)
//!
//! And for tests that re-encode, whether they can here (`encodes_here`);
//! for tests that make media, the `ffmpeg` tool (`ffmpeg`); for those
//! that stop listening, whether nothing listens (`nothing_listens_at`);
//! and for the player's, a subtitle file's cues as a cast has them
//! (`cues`).

use std::io::{self, Read};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use ffmpeg::ffi::AVColorSpace::AVCOL_SPC_BT2020_NCL;
use ffmpeg::ffi::AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084;
use ffmpeg::format::Pixel;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
#[cfg(target_os = "macos")]
use subtitles::Showing;
use subtitles::typeset::Target;
#[cfg(target_os = "macos")]
use subtitles::typeset::Typeset;

use crate::blend::{self, Patch, Tiles};
use crate::encode::{self, Colors};
use crate::hdr::{Conversion, Converter};
#[cfg(target_os = "macos")]
use crate::layer::{self, Blend, Frames, Layer, Text};
use crate::media::{Opener, Source};
use crate::overlay::{Coding, Image};
use crate::{SubtitleSource, VideoCodec};

/// Whether this computer has a hardware encoder for `codec`, 10-bit if
/// `ten_bit`, as a plan for 720p would find it; said where it hasn't, for
/// the tests that re-encode to go unchecked on one with none, as Linux
/// without VA-API or NVENC.
pub fn encodes_here(codec: VideoCodec, ten_bit: bool) -> bool {
    crate::init();
    let here = encode::video_encoder(codec, 1280, 720, ten_bit).is_some();
    if !here {
        let depth = if ten_bit { 10 } else { 8 };
        test_skipped::skip(
            test_skipped::Need::Encoder,
            &format!("no {depth}-bit {codec:?} hardware encoder here"),
        );
    }
    here
}

/// Every cue of the first stream of the subtitle file at `path`, as a cast
/// that draws them has them: when it starts and ends, and its texts.
pub fn cues(path: &Path) -> Vec<(f64, f64, Vec<subtitles::Text>)> {
    let file = SubtitleSource::File {
        path: path.to_owned(),
        stream: 0,
        encoding: None,
        class: None,
    };
    let media = Source::File("unused.mp4".into());
    let stop = Arc::default();
    let cues = crate::subtitles::read(&file, (&media, &Opener::default()), stop, true, None);
    let cues = cues.expect("reading the subtitles");
    cues.into_iter()
        .map(|cue| (cue.start, cue.end, cue.texts))
        .collect()
}

/// The `ffmpeg` tool, reading no keys: given the terminal, as `status()`
/// and `spawn()` give it, it puts it in raw mode to read them, and several
/// at once, as tests run, leave it so, echoing nothing and taking Return
/// for no end of a line, which a prompt after them, as script/release's,
/// waits on for good.
pub fn ffmpeg() -> Command {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.arg("-nostdin");
    ffmpeg
}

/// Whether nothing listens at `at`: a connection there is refused, or
/// reset with nothing said. A listener closed as another thread starts a
/// process is held by that process till it starts, which on macOS takes
/// a connection meanwhile and resets it. One that listens keeps what it
/// takes, or closes it.
pub fn nothing_listens_at(at: SocketAddr) -> bool {
    let Ok(mut open) = TcpStream::connect(at) else {
        return true;
    };
    matches!(
        open.read(&mut [0]),
        Err(err) if err.kind() == io::ErrorKind::ConnectionReset
    )
}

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
            blend::patch(&self.image, (self.canvas, [0.0, 1.0]), size, &coding)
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
    blend::blend(frame, &drawn.0);
}

/// A cast's frames' layer on the GPU, and the pixel buffers its frames go
/// to the encoder in, as macOS re-encodes them.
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
    /// For frames of `size`: P010 in HDR10 if `ten_bit`, else NV12 in SDR.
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

    /// `bitmap` drawn into the layer, as when its display set starts
    /// showing.
    pub fn draw_bitmap(&mut self, bitmap: &Bitmap) {
        self.sets += 1;
        let images = std::slice::from_ref(&bitmap.image);
        let placement = (bitmap.canvas, [0.0, 1.0]);
        let drawn = layer::Drawn::Set(self.sets);
        self.layer
            .draw_images(drawn, images, placement, &self.coding);
        assert!(self.layer.shows(), "drawn");
    }

    /// `cues` drawn into the layer by `typeset`, as when they start
    /// showing.
    pub fn draw_text(&mut self, cues: &Showing, typeset: &mut dyn Typeset) {
        let text = Text {
            showing: Arc::clone(cues),
            typeset,
        };
        self.layer.draw_text(text, &self.coding);
        assert!(self.layer.shows(), "drawn");
    }

    /// `frame` copied into a pixel buffer, and what's drawn blended into
    /// it, if anything is, as a frame goes to the encoder: the last
    /// frame's blend waited for once this one's has started.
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

    /// Nothing shows from now on.
    pub fn clear(&mut self) {
        self.layer.clear();
    }
}

/// A frame's rows converted for a cast, as its re-encoding converts each
/// HDR frame once it's scaled into RGB48, or Dolby Vision's into 16-bit
/// planes, and before that's scaled into what's encoded: fitted to SDR,
/// or Dolby Vision's reshaped into SDR or HDR10. Its samples ramp along
/// each row.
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
    /// A frame of `size` in PQ or HLG, fitted to SDR by its video's `peak`
    /// in nits, if it's known.
    pub fn fitted(size: (u32, u32), transfer: ::hdr::Transfer, peak: Option<f32>) -> Self {
        Self {
            converter: Converter::with_ramps(size.0, size.1),
            converting: Converting::Fitted(transfer),
            peak,
        }
    }

    /// A frame of `size` in Dolby Vision's IPT, reshaped by `reshaping`
    /// into HDR10 (`hdr10`), or fitted to SDR by its peak.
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

    /// How many pixels it has.
    pub fn pixels(&self) -> usize {
        self.converter.pixels()
    }

    /// Converted, its rows shared out among the threads of the pool it's
    /// in, as a cast's are among the cores.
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
