//! Decoded pictures in the forms gpui can draw, and the gamma and tone
//! mapping every picture is shown with.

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

    /// The part of it its shot's picture fills, where Dolby Vision's level
    /// 5 says it has bars: none for an image.
    pub fn active_area(&self) -> Option<::hdr::ActiveArea> {
        match self {
            Picture::Image(_) => None,
            Picture::Frame(frame) => frame.active_area(),
        }
    }

    /// How many bytes its pixels take, as it's held.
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

/// How pictures are converted: the gamma of SDR and of HDR video, and how
/// HDR is tone mapped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub gamma: [f32; 2],
    pub tone: ToneMapping,
}

impl Look {
    /// How the pictures converted on this thread look now.
    pub fn now() -> Self {
        Self {
            gamma: [gamma(false), gamma(true)],
            tone: tone_mapping(),
        }
    }

    /// How a player's pictures look now, its block tone mapping as `tone`
    /// says: as its decoder thread converts them (`now`).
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
    /// player's, while `looking` says.
    static OWN_LOOK: Cell<Option<Look>> = const { Cell::new(None) };
    /// The tone mapping of the block whose pictures this thread converts,
    /// a player's decoder thread (`SharedTone::follow`).
    static PLAYER_TONE: RefCell<Option<SharedTone>> = const { RefCell::new(None) };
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

fn curve_bits(curve: ToneCurve) -> u8 {
    ToneCurve::ALL
        .iter()
        .position(|&each| each == curve)
        .unwrap_or(0) as u8
}

fn curve_of_bits(bits: u8) -> Option<ToneCurve> {
    ToneCurve::ALL.get(usize::from(bits)).copied()
}

/// How a block tone maps HDR: as Settings say at first (`tone_mapping`),
/// then as B and Shift+B pick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    /// By its video's own curves (Dolby Vision's for each shot, else
    /// HDR10+'s for each scene), where it gives them, else by BT.2390's.
    #[default]
    Auto,
    /// By one of Plays' curves.
    Curve(ToneCurve),
}

impl Tone {
    /// How it fits pictures now.
    pub fn mapping(self) -> ToneMapping {
        match self {
            Self::Auto => ToneMapping::default(),
            Self::Curve(curve) => ToneMapping { own: false, curve },
        }
    }

    /// Auto's, or a curve's key (`ToneCurve::key`), as commands and
    /// settings name it.
    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Curve(curve) => curve.key(),
        }
    }

    /// The one `key` names.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "auto" => Some(Self::Auto),
            key => ToneCurve::from_key(key).map(Self::Curve),
        }
    }

    /// Every one, the video's own first, then Plays' curves in turn.
    pub fn all() -> impl Iterator<Item = Self> {
        std::iter::once(Self::Auto).chain(ToneCurve::ALL.map(Self::Curve))
    }

    /// The ones H goes through for pictures `offered` as they are, in
    /// turn: the video's own, then Plays' curves, but BT.2390's where the
    /// video's own is BT.2390's, as it has none. None for SDR, which isn't
    /// tone mapped.
    pub fn cycle(offered: Offered) -> Vec<Self> {
        if !offered.is_hdr() {
            return Vec::new();
        }
        let own = offered.own_curves().is_some();
        Self::all()
            .filter(|&tone| own || tone != Self::Curve(ToneCurve::default()))
            .collect()
    }

    /// Where it is in `cycle`: BT.2390's where the video's own is, as the
    /// video has none.
    pub fn place(self, cycle: &[Self]) -> Option<usize> {
        let found = |tone: Self| cycle.iter().position(|&each| each == tone);
        found(self).or_else(|| {
            (self == Self::Curve(ToneCurve::default()))
                .then(|| found(Self::Auto))
                .flatten()
        })
    }

    /// The one after it (`back`, before it) for pictures `offered` as they
    /// are, round `cycle`'s ends. None for SDR.
    pub fn step(self, offered: Offered, back: bool) -> Option<Self> {
        let cycle = Self::cycle(offered);
        let count = cycle.len();
        let at = self.place(&cycle)?;
        let to = (if back { at + count - 1 } else { at + 1 }) % count;
        Some(cycle[to])
    }

    /// Its name, as the reel says it, for pictures `offered` as they are:
    /// a curve's, or the video's, with whose its own curves are, or that it
    /// has none and BT.2390's fit it.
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

/// What the pictures a player converts lately are: SDR, or HDR, and which
/// of their video's own curves they come with, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Offered {
    #[default]
    Sdr = 0,
    Hdr = 1,
    /// HDR10+'s curves for each scene.
    Hdr10Plus = 2,
    /// Dolby Vision's curves for each shot.
    DolbyVision = 3,
}

impl Offered {
    /// Whether it's HDR, which is tone mapped.
    pub fn is_hdr(self) -> bool {
        self != Self::Sdr
    }

    /// Whose own curves they come with, as the reel says it, if any.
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

/// A block's tone mapping, shared with its players' decoder threads, which
/// convert pictures by it; and what they find those pictures are.
#[derive(Clone, Default)]
pub struct SharedTone(Arc<[AtomicU8; 2]>);

impl SharedTone {
    pub fn get(&self) -> Tone {
        Tone::of_bits(self.0[0].load(Ordering::Relaxed))
    }

    pub fn set(&self, tone: Tone) {
        self.0[0].store(tone.bits(), Ordering::Relaxed);
    }

    /// What the pictures converted lately are (`offer`).
    pub fn offered(&self) -> Offered {
        Offered::of_bits(self.0[1].load(Ordering::Relaxed))
    }

    /// Forget what they were, for another file.
    pub fn forget_offered(&self) {
        self.0[1].store(Offered::Sdr as u8, Ordering::Relaxed);
    }

    /// Convert pictures on this thread by it from now on: a player's
    /// decoder thread.
    pub fn follow(&self) {
        PLAYER_TONE.set(Some(self.clone()));
    }
}

/// The tone mapping this thread follows, a player's decoder thread's
/// (`SharedTone::follow`): for another to convert its pictures by.
pub fn followed() -> Option<SharedTone> {
    PLAYER_TONE.with_borrow(Clone::clone)
}

/// How HDR is tone mapped as it's converted on this thread: as `looking`
/// says; else as the block whose decoder thread it is says (`SharedTone`);
/// else by its video's own curves, where it gives them, else by BT.2390's.
pub fn tone_mapping() -> ToneMapping {
    if let Some(look) = OWN_LOOK.get() {
        return look.tone;
    }
    PLAYER_TONE
        .with_borrow(|tone| tone.as_ref().map(SharedTone::get))
        .unwrap_or_default()
        .mapping()
}

/// Tell the block whose decoder thread this is, if it is one, what the
/// picture it's converting is (`SharedTone::offered`).
pub fn offer(offered: Offered) {
    PLAYER_TONE.with_borrow(|tone| {
        if let Some(tone) = tone {
            tone.0[1].store(offered as u8, Ordering::Relaxed);
        }
    });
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

/// Run `work`, its parallel iterators sharing pictures out over the
/// threads that convert them (rayon's own, should the system refuse them).
pub fn in_pool<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    match pool() {
        Some(pool) => pool.install(work),
        None => work(),
    }
}

#[cfg(test)]
#[path = "tests/picture.rs"]
mod tests;
