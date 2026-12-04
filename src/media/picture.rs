//! Decoded pictures in the forms gpui can draw, and the gamma and tone
//! mapping every picture is shown with.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;

use gpui::{ImageId, RenderImage};
use rayon::prelude::*;

#[cfg(target_os = "macos")]
#[path = "picture+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "picture+linux.rs"]
mod os;

pub use os::Frame;

/// A decoded picture, ready to draw.
#[derive(Clone)]
pub enum Picture {
    /// BGRA pixels in memory; gpui uploads them to its texture atlas when
    /// drawn, and they must be dropped from it once off screen.
    Image(Arc<RenderImage>),
    /// A frame in the form the system's GPU draws it: on macOS one decoded
    /// on the GPU that stays there and is drawn as is, on Linux its Y'CbCr
    /// planes, which gpui uploads and converts as it draws them, with the
    /// gamma then.
    Frame(Frame),
}

/// Identifies a picture, to tell whether it is the one that was drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureId {
    Image(ImageId),
    Frame(u64),
}

impl Picture {
    /// Its width and height in pixels.
    pub fn size(&self) -> (u32, u32) {
        match self {
            Picture::Image(image) => {
                let size = image.size(0);
                (size.width.0.max(0) as u32, size.height.0.max(0) as u32)
            }
            Picture::Frame(frame) => frame.size(),
        }
    }

    pub fn id(&self) -> PictureId {
        match self {
            Picture::Image(image) => PictureId::Image(image.id),
            Picture::Frame(frame) => PictureId::Frame(frame.id()),
        }
    }
}

/// Gamma for SDR and HDR video, the same for every player: `[sdr, hdr]`,
/// as f32 bits. 1 leaves pictures as they are.
static GAMMA: [AtomicU32; 2] = [
    AtomicU32::new(1f32.to_bits()),
    AtomicU32::new(1f32.to_bits()),
];

/// Set the gamma of SDR and of HDR video (Dolby Vision included). Decoders
/// use it for every picture they convert from then on; surfaces and planes
/// carry it to the GPU when drawn.
pub fn set_gamma(sdr: f32, hdr: f32) {
    GAMMA[0].store(sdr.to_bits(), Ordering::Relaxed);
    GAMMA[1].store(hdr.to_bits(), Ordering::Relaxed);
}

/// The gamma for HDR video, or for SDR video.
pub fn gamma(hdr: bool) -> f32 {
    if let Some(look) = OWN_LOOK.get() {
        return look.gamma[usize::from(hdr)];
    }
    f32::from_bits(GAMMA[usize::from(hdr)].load(Ordering::Relaxed))
}

/// How pictures are converted: the gamma of SDR and of HDR video, and
/// whether HDR is tone mapped by its video's own curves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub gamma: [f32; 2],
    pub video_tone_mapping: bool,
}

thread_local! {
    /// The look pictures converted on this thread take, rather than every
    /// player's, while `looking` says.
    static OWN_LOOK: Cell<Option<Look>> = const { Cell::new(None) };
}

/// Run `convert` with the pictures it converts on this thread as `look`
/// says, whatever every player's are: for screenshots taken from the
/// command line, which sets no player's.
pub fn looking<T>(look: Look, convert: impl FnOnce() -> T) -> T {
    let before = OWN_LOOK.replace(Some(look));
    let converted = convert();
    OWN_LOOK.set(before);
    converted
}

/// Whether HDR is tone mapped by the curves its video gives for each scene
/// (Dolby Vision's with its trims, else HDR10+'s), where it gives them, the
/// same for every player.
static VIDEO_TONE_MAPPING: AtomicBool = AtomicBool::new(false);

/// Tone map HDR by its video's own curves, or by Plays' own. Decoders do
/// so for every picture they convert from then on; surfaces and planes
/// carry it to the GPU when drawn.
pub fn set_video_tone_mapping(on: bool) {
    VIDEO_TONE_MAPPING.store(on, Ordering::Relaxed);
}

/// Whether HDR is tone mapped by its video's own curves.
pub fn video_tone_mapping() -> bool {
    if let Some(look) = OWN_LOOK.get() {
        return look.video_tone_mapping;
    }
    VIDEO_TONE_MAPPING.load(Ordering::Relaxed)
}

/// Gamma bends an encoded signal (`hdr::apply_gamma`).
pub use ::hdr::apply_gamma;

/// Gamma for 8-bit samples, as a lookup table.
pub fn gamma_table(gamma: f32) -> [u8; 256] {
    std::array::from_fn(|i| (apply_gamma(i as f32 / 255.0, gamma) * 255.0).round() as u8)
}

/// Make a tightly packed `width` x `height` BGRA picture, with `row` filling
/// in each row, spread over the CPU's cores.
pub fn bgra_rows(width: usize, height: usize, row: impl Fn(usize, &mut [u8]) + Sync) -> Vec<u8> {
    rows(width * 4, height, row)
}

/// Make `height` rows of `row_len` items each, with `row` filling in each
/// row, spread over the CPU's cores.
pub fn rows<T: Clone + Default + Send>(
    row_len: usize,
    height: usize,
    row: impl Fn(usize, &mut [T]) + Sync,
) -> Vec<T> {
    // Zeros are asked of the system (calloc), whose fresh pages are.
    let mut out = vec![T::default(); row_len * height];
    in_rows(&mut out, row_len, row);
    out
}

/// Threads at most that share out a picture's rows.
const MOST_BANDS: usize = 8;
/// Rows at least that are worth a thread.
const BAND_ROWS: usize = 64;

/// The threads that convert pictures, kept from one frame to the next;
/// none, should the system refuse them.
fn pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let threads = thread::available_parallelism().map_or(1, |n| n.get());
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads.min(MOST_BANDS))
            .thread_name(|n| format!("pictures {n}"))
            .build()
            .inspect_err(|err| log::warn!("converting pictures on one thread: {err}"))
            .ok()
    })
    .as_ref()
}

/// Run `row` over each of the rows of `row_len` items `pixels` holds, in
/// bands of them spread over the cores. The last may be shorter, as a
/// frame's plane's is, to the end of its picture.
pub fn in_rows<T: Send>(pixels: &mut [T], row_len: usize, row: impl Fn(usize, &mut [T]) + Sync) {
    in_rows_with(pixels, row_len, || (), |(), y, out| row(y, out));
}

/// As `in_rows`, each band's rows given what `kept` makes, once a band,
/// to keep from one row to the next: what a row takes to work out.
pub fn in_rows_with<T: Send, K>(
    pixels: &mut [T],
    row_len: usize,
    kept: impl Fn() -> K + Sync,
    row: impl Fn(&mut K, usize, &mut [T]) + Sync,
) {
    if row_len == 0 || pixels.is_empty() {
        return;
    }
    let height = pixels.len().div_ceil(row_len);
    let band = |(band, out): (usize, &mut [T]), band_rows: usize| {
        let mut kept = kept();
        for (y, out) in out.chunks_mut(row_len).enumerate() {
            row(&mut kept, band * band_rows + y, out);
        }
    };
    let Some(pool) = pool() else {
        band((0, pixels), height);
        return;
    };
    let bands = pool
        .current_num_threads()
        .min(height.div_ceil(BAND_ROWS))
        .max(1);
    let band_rows = height.div_ceil(bands);
    pool.install(|| {
        pixels
            .par_chunks_mut(band_rows * row_len)
            .enumerate()
            .for_each(|out| band(out, band_rows));
    });
}

#[cfg(test)]
#[path = "tests/picture.rs"]
mod tests;
