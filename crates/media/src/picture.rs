//! Decoded pictures that gpui can draw, and the gamma and tone mapping that
//! they are shown with.
//!
//! Gamma changes the brightness of the midtones. Tone mapping fits the wide
//! brightness range of HDR video to the range of the screen. The gamma is the
//! same for all players, and each [`SharedTone`] has its own tone mapping.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;

use ::hdr::{ToneCurve, ToneMapping};
use gpui::{ImageId, RenderImage};
use rayon::prelude::*;

#[cfg(target_os = "macos")]
#[path = "picture+macos.rs"]
mod os;
#[cfg(not(target_os = "macos"))]
#[path = "picture+linux.rs"]
mod os;

pub use os::Frame;

/// A decoded picture that is ready to draw.
#[derive(Clone)]
pub enum Picture {
    /// BGRA pixels in memory.
    ///
    /// gpui uploads them to its texture atlas when it draws them. Remove the
    /// image from the atlas when it is no longer on screen.
    Image(Arc<RenderImage>),
    /// A frame that the GPU draws in its video format.
    ///
    /// On macOS, the frame stays in the memory of the GPU. On Linux, gpui
    /// uploads the Y'CbCr planes (brightness and color) of the frame, and
    /// converts them when it draws them. The gamma is applied at the same
    /// time.
    Frame(Frame),
}

/// The id of a picture. Compare it to find out whether a picture is the one
/// that was drawn before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureId {
    /// The id of a picture in memory.
    Image(ImageId),
    /// The id of a frame for the GPU.
    Frame(u64),
}

impl Picture {
    /// Returns the width and height in pixels.
    pub fn size(&self) -> (u32, u32) {
        match self {
            Picture::Image(image) => {
                let size = image.size(0);
                (size.width.0.max(0) as u32, size.height.0.max(0) as u32)
            }
            Picture::Frame(frame) => frame.size(),
        }
    }

    /// Returns the id of the picture.
    pub fn id(&self) -> PictureId {
        match self {
            Picture::Image(image) => PictureId::Image(image.id),
            Picture::Frame(frame) => PictureId::Frame(frame.id()),
        }
    }

    /// Returns the part of the frame that is not black bars, as the Dolby
    /// Vision metadata of the shot describes it.
    ///
    /// Returns `None` if there is no such description, and for a picture in
    /// memory.
    pub fn active_area(&self) -> Option<::hdr::ActiveArea> {
        match self {
            Picture::Image(_) => None,
            Picture::Frame(frame) => frame.active_area(),
        }
    }

    /// Returns the size of the pixels in memory, in bytes.
    pub fn bytes(&self) -> usize {
        match self {
            Picture::Image(image) => image.as_bytes(0).map_or(0, <[u8]>::len),
            Picture::Frame(frame) => frame.bytes(),
        }
    }
}

/// Gamma for SDR and HDR video, the same for every player: `[sdr, hdr]`,
/// as f32 bits. 1 leaves pictures as they are.
static GAMMA: [AtomicU32; 2] = [
    AtomicU32::new(1f32.to_bits()),
    AtomicU32::new(1f32.to_bits()),
];

/// Sets the gamma of SDR video and of HDR video, for all players. Dolby Vision
/// counts as HDR.
///
/// The value 1.0 leaves pictures as they are. Higher values make the midtones
/// brighter. Pictures in memory use the values at the time of their
/// conversion. Frames for the GPU use the values at the time when they are
/// drawn.
pub fn set_gamma(sdr: f32, hdr: f32) {
    GAMMA[0].store(sdr.to_bits(), Ordering::Relaxed);
    GAMMA[1].store(hdr.to_bits(), Ordering::Relaxed);
}

/// Returns the gamma of HDR video if `hdr` is `true`, otherwise the gamma of
/// SDR video.
///
/// Inside [`with_look`], this returns the gamma of that look.
pub fn gamma(hdr: bool) -> f32 {
    if let Some(look) = OWN_LOOK.get() {
        return look.gamma[usize::from(hdr)];
    }
    f32::from_bits(GAMMA[usize::from(hdr)].load(Ordering::Relaxed))
}

/// The gamma and the tone mapping that pictures are converted with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The gamma of SDR video, then the gamma of HDR video.
    pub gamma: [f32; 2],
    /// The tone mapping of HDR video.
    pub tone: ToneMapping,
}

impl Look {
    /// Returns the look that conversions on this thread use now.
    pub fn now() -> Self {
        Self {
            gamma: [gamma(false), gamma(true)],
            tone: tone_mapping(),
        }
    }

    /// Returns the look that the decoder thread of a player uses now, if the
    /// player has the tone mapping `tone`.
    pub fn of(tone: &SharedTone) -> Self {
        Self {
            gamma: GAMMA
                .each_ref()
                .map(|bits| f32::from_bits(bits.load(Ordering::Relaxed))),
            tone: tone.get().mapping(),
        }
    }
}

thread_local! {
    /// The look pictures converted on this thread take, rather than every
    /// player's, while `with_look` says.
    static OWN_LOOK: Cell<Option<Look>> = const { Cell::new(None) };
    /// The tone mapping of the block whose pictures this thread converts,
    /// a player's decoder thread (`SharedTone::follow`).
    static PLAYER_TONE: RefCell<Option<SharedTone>> = const { RefCell::new(None) };
}

/// Runs `convert`, and uses `look` for every picture that it converts on this
/// thread.
///
/// The settings of the players have no effect during the call. Use this for a
/// screenshot without a player.
pub fn with_look<T>(look: Look, convert: impl FnOnce() -> T) -> T {
    let before = OWN_LOOK.replace(Some(look));
    let converted = convert();
    OWN_LOOK.set(before);
    converted
}

fn curve_bits(curve: ToneCurve) -> u8 {
    ToneCurve::ALL
        .iter()
        .position(|&each| each == curve)
        .unwrap_or(0) as u8
}

fn curve_of_bits(bits: u8) -> Option<ToneCurve> {
    ToneCurve::ALL.get(usize::from(bits)).copied()
}

/// The choice of tone mapping for HDR video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    /// Uses the curves in the video. Dolby Vision has one for each shot, and
    /// HDR10+ has one for each scene. Other video uses the BT.2390 curve.
    #[default]
    Auto,
    /// Always uses this curve, and ignores the curves in the video.
    Curve(ToneCurve),
}

impl Tone {
    /// Returns the tone mapping settings of this choice.
    pub fn mapping(self) -> ToneMapping {
        match self {
            Self::Auto => ToneMapping::default(),
            Self::Curve(curve) => ToneMapping { own: false, curve },
        }
    }

    /// Returns the name of this choice in settings and commands: `auto`, or
    /// the key of the curve.
    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Curve(curve) => curve.key(),
        }
    }

    /// Returns the choice with this [`key`](Self::key), or `None` if there is
    /// none.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "auto" => Some(Self::Auto),
            key => ToneCurve::from_key(key).map(Self::Curve),
        }
    }

    /// Returns every choice: first [`Auto`](Self::Auto), then each curve.
    pub fn all() -> impl Iterator<Item = Self> {
        std::iter::once(Self::Auto).chain(ToneCurve::ALL.map(Self::Curve))
    }

    /// Returns the choices to offer for the pictures `offered`, in order.
    ///
    /// If the video has no curves of its own, `Auto` is the same as BT.2390,
    /// so the list leaves out BT.2390. The list is empty for SDR video, which
    /// is not tone mapped.
    pub fn cycle(offered: Offered) -> Vec<Self> {
        if !offered.is_hdr() {
            return Vec::new();
        }
        let own = offered.own_curves().is_some();
        Self::all()
            .filter(|&tone| own || tone != Self::Curve(ToneCurve::default()))
            .collect()
    }

    /// Returns the position of this choice in a list from
    /// [`cycle`](Self::cycle).
    ///
    /// If the list leaves out BT.2390, that curve has the position of `Auto`.
    /// Returns `None` if the list has neither.
    pub fn place(self, cycle: &[Self]) -> Option<usize> {
        let found = |tone: Self| cycle.iter().position(|&each| each == tone);
        found(self).or_else(|| {
            (self == Self::Curve(ToneCurve::default()))
                .then(|| found(Self::Auto))
                .flatten()
        })
    }

    /// Returns the next choice for the pictures `offered`, or the previous one
    /// if `back` is `true`.
    ///
    /// After the last choice, it continues with the first. Returns `None` for
    /// SDR video.
    pub fn step(self, offered: Offered, back: bool) -> Option<Self> {
        let cycle = Self::cycle(offered);
        let count = cycle.len();
        let at = self.place(&cycle)?;
        let to = (if back { at + count - 1 } else { at + 1 }) % count;
        Some(cycle[to])
    }

    /// Returns the name to show to the user, for the pictures `offered`.
    ///
    /// For [`Auto`](Self::Auto), the name says whose curves the video has, or
    /// that it has none.
    pub fn label(self, offered: Offered) -> String {
        match (self, offered.own_curves()) {
            (Self::Curve(curve), _) => curve.name().to_owned(),
            (Self::Auto, Some(whose)) => format!("Auto ({whose})"),
            (Self::Auto, None) => format!("Auto (none, so {})", ToneCurve::default().name()),
        }
    }

    fn bits(self) -> u8 {
        match self {
            Self::Auto => 0,
            Self::Curve(curve) => curve_bits(curve) + 1,
        }
    }

    fn of_bits(bits: u8) -> Self {
        bits.checked_sub(1)
            .and_then(curve_of_bits)
            .map_or(Self::Auto, Self::Curve)
    }
}

impl serde::Serialize for Tone {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key())
    }
}

impl<'de> serde::Deserialize<'de> for Tone {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        Self::from_key(&key)
            .ok_or_else(|| serde::de::Error::custom(format!("no tone mapping {key:?}")))
    }
}

/// The kind of the pictures that a player converted last, and which curves of
/// their own they have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Offered {
    /// SDR pictures, or no picture yet.
    #[default]
    Sdr = 0,
    /// HDR pictures without curves of their own.
    Hdr = 1,
    /// HDR pictures with an HDR10+ curve for each scene.
    Hdr10Plus = 2,
    /// HDR pictures with a Dolby Vision curve for each shot.
    DolbyVision = 3,
}

impl Offered {
    /// Returns `true` if the pictures are HDR, and so are tone mapped.
    pub fn is_hdr(self) -> bool {
        self != Self::Sdr
    }

    /// Returns the name of the format whose curves the pictures have, to show
    /// to the user. Returns `None` if they have no curves.
    pub fn own_curves(self) -> Option<&'static str> {
        match self {
            Self::Hdr10Plus => Some("HDR10+"),
            Self::DolbyVision => Some("Dolby Vision"),
            Self::Sdr | Self::Hdr => None,
        }
    }

    fn of_bits(bits: u8) -> Self {
        match bits {
            1 => Self::Hdr,
            2 => Self::Hdr10Plus,
            3 => Self::DolbyVision,
            _ => Self::Sdr,
        }
    }
}

/// A tone mapping choice that players share with their decoder threads.
///
/// The decoder threads convert pictures with it, and report which kind of
/// pictures they convert. Clones share the same values.
#[derive(Clone, Default)]
pub struct SharedTone(Arc<[AtomicU8; 2]>);

impl SharedTone {
    /// Returns the current choice.
    pub fn get(&self) -> Tone {
        Tone::of_bits(self.0[0].load(Ordering::Relaxed))
    }

    /// Changes the choice. It applies to every picture that is converted from
    /// now on.
    pub fn set(&self, tone: Tone) {
        self.0[0].store(tone.bits(), Ordering::Relaxed);
    }

    /// Returns the kind of the pictures that were converted last.
    pub fn offered(&self) -> Offered {
        Offered::of_bits(self.0[1].load(Ordering::Relaxed))
    }

    /// Resets the kind of the pictures to [`Offered::Sdr`], for another file.
    pub fn forget_offered(&self) {
        self.0[1].store(Offered::Sdr as u8, Ordering::Relaxed);
    }

    /// Makes conversions on this thread use this choice from now on. The
    /// decoder thread of a player calls this.
    pub fn follow(&self) {
        PLAYER_TONE.set(Some(self.clone()));
    }
}

/// Returns the choice that this thread uses since [`SharedTone::follow`], so
/// that another thread can use it too. Returns `None` if it uses none.
pub fn followed() -> Option<SharedTone> {
    PLAYER_TONE.with_borrow(Clone::clone)
}

/// Returns the tone mapping that conversions on this thread use.
///
/// This is the tone mapping of the look inside [`with_look`], or else the
/// choice that the thread follows. Other threads use the curves in the video,
/// or BT.2390 if it has none.
pub fn tone_mapping() -> ToneMapping {
    if let Some(look) = OWN_LOOK.get() {
        return look.tone;
    }
    PLAYER_TONE
        .with_borrow(|tone| tone.as_ref().map(SharedTone::get))
        .unwrap_or_default()
        .mapping()
}

/// Reports the kind of the picture that this thread converts now.
///
/// [`SharedTone::offered`] then returns it. This does nothing on a thread that
/// follows no [`SharedTone`].
pub fn offer(offered: Offered) {
    PLAYER_TONE.with_borrow(|tone| {
        if let Some(tone) = tone {
            tone.0[1].store(offered as u8, Ordering::Relaxed);
        }
    });
}

/// The gamma function for one value of an encoded signal.
pub use ::hdr::apply_gamma;

/// Returns the result of `gamma` for each 8-bit sample, as a lookup table.
pub fn gamma_table(gamma: f32) -> [u8; 256] {
    std::array::from_fn(|i| (apply_gamma(i as f32 / 255.0, gamma) * 255.0).round() as u8)
}

/// Creates a BGRA picture with no gaps between its rows.
///
/// `row` gets the number of a row and its bytes, and fills them in. Several
/// threads call it at the same time.
pub fn bgra_rows(width: usize, height: usize, row: impl Fn(usize, &mut [u8]) + Sync) -> Vec<u8> {
    rows(width * 4, height, row)
}

/// Creates `height` rows of `row_len` items each.
///
/// `row` gets the number of a row and its items, and fills them in. Several
/// threads call it at the same time.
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
const MAX_BANDS: usize = 8;
/// Rows at least that are worth a thread.
const BAND_ROWS: usize = 64;

/// The threads that convert pictures, kept from one frame to the next;
/// none, should the system refuse them.
fn pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let threads = thread::available_parallelism().map_or(1, |n| n.get());
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads.min(MAX_BANDS))
            .thread_name(|n| format!("pictures {n}"))
            .build()
            .inspect_err(|err| log::warn!("converting pictures on one thread: {err}"))
            .ok()
    })
    .as_ref()
}

/// Calls `row` for each row of `pixels`, on several threads at the same time.
///
/// `row` gets the number of a row and its `row_len` items. The last row can be
/// shorter, because the last row of a frame can end at the end of the picture.
pub fn in_rows<T: Send>(pixels: &mut [T], row_len: usize, row: impl Fn(usize, &mut [T]) + Sync) {
    in_rows_with(pixels, row_len, || (), |(), y, out| row(y, out));
}

/// Calls `row` for each row of `pixels`, in the same way as [`in_rows`], and
/// lets rows share a value.
///
/// Each thread works on a band of rows that follow each other. `kept` creates
/// one value for each band, and `row` gets that value for every row of the
/// band. Use it for a buffer that is expensive to create.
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

/// Runs `work` on the threads that convert pictures, so that its parallel
/// iterators use them.
///
/// If the system refused to create these threads, `work` uses the default
/// threads of `rayon`.
pub fn in_pool<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    match pool() {
        Some(pool) => pool.install(work),
        None => work(),
    }
}

#[cfg(test)]
#[path = "tests/picture.rs"]
mod tests;
