//! Bitmap subtitles (PGS, DVD and the like) drawn into video as it is
//! re-encoded. The track's packets are decoded as the media is read, and
//! each frame gets what shows at its time: the images, their canvas
//! stretched over the frame, or PGS's fitted to its height, centred, as
//! the player fits it, in the frame's own colors, blended in.
//!
//! A display set shows until the next one, or its own end where it has
//! one; a set with no images clears what showed.
//!
//! A file's (a `.sup`, a VobSub index) is read as the video plays, a
//! packet ahead, timed from the media's start.

use std::collections::VecDeque;
use std::path::Path;
use std::slice;

use ffmpeg::codec::subtitle::{Bitmap, Rect};
use ffmpeg::format::Pixel;
use ffmpeg::format::context::Input;
use ffmpeg::{Packet, codec, ffi, frame};
use ffmpeg_next as ffmpeg;
use subtitles::bitmap::{fit, pgs, vobsub};

use crate::Error;
use crate::encode::Colors;
use crate::media::Source;
use crate::subtitles::Decoded;

/// Leeway for times read from timestamps, in seconds.
const EPSILON: f64 = 1e-3;
/// How long before where it starts a file's subtitles are read from, for
/// what still shows there, in seconds.
const LOOKBACK: f64 = 30.0;
/// How bright subtitles' white is in PQ, as BT.2408 has graphics white.
const PQ_WHITE_NITS: f64 = 203.0;
/// The scene light giving 75% of HLG's signal, BT.2408's graphics white.
const HLG_WHITE: f64 = 0.2647;
/// Linear BT.709 light as BT.2020's primaries have it (BT.2087).
const BT709_TO_BT2020: [[f64; 3]; 3] = [
    [0.627_404, 0.329_283, 0.043_313],
    [0.069_097, 0.919_540, 0.011_362],
    [0.016_391, 0.088_013, 0.895_595],
];

/// How a frame codes its colors, which images are converted to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Coding {
    /// Luma's weights of red and blue.
    kr: f32,
    kb: f32,
    transfer: Transfer,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Transfer {
    Sdr,
    Pq,
    Hlg,
}

impl Coding {
    /// An encoding's, of pictures `height` high: the source's colors it
    /// keeps (`encode::kept_colors`), else SDR's BT.709. A matrix kept
    /// unsaid is BT.709's from 720 lines and BT.601's below, as the player
    /// takes it.
    pub fn of(kept: Option<&Colors>, height: u32) -> Self {
        use ffi::AVColorSpace::*;
        use ffi::AVColorTransferCharacteristic::*;
        let (kr, kb) = match kept.map(|colors| colors.space) {
            None | Some(Some(AVCOL_SPC_BT709)) => (0.2126, 0.0722),
            Some(Some(AVCOL_SPC_BT2020_NCL | AVCOL_SPC_BT2020_CL)) => (0.2627, 0.0593),
            Some(Some(AVCOL_SPC_FCC)) => (0.30, 0.11),
            Some(Some(AVCOL_SPC_SMPTE240M)) => (0.212, 0.087),
            Some(None) if height >= 720 => (0.2126, 0.0722),
            _ => (0.299, 0.114),
        };
        let transfer = match kept.and_then(|colors| colors.transfer) {
            Some(AVCOL_TRC_SMPTE2084) => Transfer::Pq,
            Some(AVCOL_TRC_ARIB_STD_B67) => Transfer::Hlg,
            _ => Transfer::Sdr,
        };
        Self { kr, kb, transfer }
    }

    /// A palette entry, `0xAARRGGBB`, as luma (0 to 1), blue and red
    /// differences (-0.5 to 0.5) and opacity, premultiplied.
    fn color(&self, argb: u32) -> [f32; 4] {
        let alpha = (argb >> 24) as f32 / 255.0;
        let [r, g, b] = self
            .transfer
            .encode([16, 8, 0].map(|shift| f64::from((argb >> shift) & 0xFF) / 255.0));
        let [y, cb, cr, _] = self.ycbcr([r, g, b, 1.0]);
        [y * alpha, cb * alpha, cr * alpha, alpha]
    }

    /// An sRGB color as these frames' transfer has it (`Transfer::encode`).
    pub fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        self.transfer.encode(srgb.map(f64::from))
    }

    /// R'G'B' and opacity as luma, blue and red differences and opacity:
    /// premultiplied, if they are.
    pub fn ycbcr(&self, [r, g, b, alpha]: [f32; 4]) -> [f32; 4] {
        let y = self.kr * r + (1.0 - self.kr - self.kb) * g + self.kb * b;
        let cb = (b - y) / (2.0 * (1.0 - self.kb));
        let cr = (r - y) / (2.0 * (1.0 - self.kr));
        [y, cb, cr, alpha]
    }
}

impl Transfer {
    /// An image's color, made for SDR in BT.709, in this transfer: its
    /// white at graphics white, not the brightest there is, and in HDR in
    /// BT.2020's primaries, as HDR video has them.
    fn encode(self, rgb: [f64; 3]) -> [f32; 3] {
        let light = || {
            let light = rgb.map(|value| value.powf(2.4));
            BT709_TO_BT2020.map(|row| row[0] * light[0] + row[1] * light[1] + row[2] * light[2])
        };
        let encoded = match self {
            Self::Sdr => rgb,
            Self::Pq => light().map(|light| {
                // SMPTE ST 2084's inverse EOTF.
                let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
                let (c1, c2, c3) = (3424.0 / 4096.0, 2413.0 / 128.0, 2392.0 / 128.0);
                let light = (light * PQ_WHITE_NITS / 10_000.0).powf(m1);
                ((c1 + c2 * light) / (1.0 + c3 * light)).powf(m2)
            }),
            Self::Hlg => light().map(|light| {
                // BT.2100's HLG OETF.
                let (a, b, c) = (0.178_832_77, 0.284_668_92, 0.559_910_73);
                let light = light * HLG_WHITE;
                if light <= 1.0 / 12.0 {
                    (3.0 * light).sqrt()
                } else {
                    a * (12.0 * light - b).ln() + c
                }
            }),
        };
        encoded.map(|value| value as f32)
    }
}

/// What shows from `start`: a display set's images, until the next set
/// or `end`.
struct Set {
    id: u64,
    start: f64,
    end: Option<f64>,
    images: Vec<Image>,
    /// The canvas they are placed on, which the frame stretches over.
    canvas: (u32, u32),
}

/// An image of palette indices, placed on the canvas.
#[derive(Clone)]
pub(crate) struct Image {
    pub x: i32,
    pub y: i32,
    pub width: usize,
    pub height: usize,
    pub indices: Vec<u8>,
    /// `0xAARRGGBB`.
    pub palette: Vec<u32>,
}

/// What's drawn into a frame: each pixel of a box of the frame,
/// premultiplied, as `Coding::ycbcr` gives them, and the chroma samples it
/// covers, worked out from them once for every frame it's blended into.
#[derive(Debug, PartialEq)]
pub(crate) struct Patch {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[f32; 4]>,
    /// Row by row of the frame's chroma from `y / 2`, each from `x / 2`:
    /// its blue and red differences, each with its opacity.
    chroma: Vec<[[f32; 2]; 2]>,
}

impl Patch {
    pub fn new(x: usize, y: usize, width: usize, height: usize, pixels: Vec<[f32; 4]>) -> Self {
        let mut patch = Self {
            x,
            y,
            width,
            height,
            pixels,
            chroma: Vec::new(),
        };
        patch.chroma = patch.chroma();
        patch
    }

    /// How many of the frame's chroma columns it covers.
    fn chroma_columns(&self) -> usize {
        if self.width == 0 {
            return 0;
        }
        (self.x + self.width - 1) / 2 + 1 - self.x / 2
    }

    /// Each chroma sample's blue and red differences and opacity: the
    /// average of the four pixels it goes with, those of them in the patch.
    fn chroma(&self) -> Vec<[[f32; 2]; 2]> {
        if self.width == 0 || self.height == 0 {
            return Vec::new();
        }
        let line = |y: usize| {
            let row = y.checked_sub(self.y).filter(|&row| row < self.height)?;
            self.pixels.get(row * self.width..(row + 1) * self.width)
        };
        // The `k`th column over the patch's columns `2k - lead` and the
        // one after.
        let columns = self.chroma_columns();
        let lead = self.x % 2;
        let rows = self.y / 2..=(self.y + self.height - 1) / 2;
        let mut chroma = Vec::with_capacity(columns * rows.clone().count());
        let sample = |[_, cb, cr, alpha]: [f32; 4]| [[cb, alpha], [cr, alpha]];
        for row in rows {
            let (top, bottom) = (line(2 * row), line(2 * row + 1));
            let average = |k: usize| {
                let mut sum = [0.0f32; 4];
                for (dx, pixels) in [(0, top), (1, top), (0, bottom), (1, bottom)] {
                    let pixel = (2 * k + dx).checked_sub(lead);
                    if let Some(pixel) = pixel.and_then(|at| pixels?.get(at)) {
                        for (sum, value) in sum.iter_mut().zip(pixel) {
                            *sum += value / 4.0;
                        }
                    }
                }
                sum
            };
            // Where all four are, two pixels of each row at once.
            let both = top.zip(bottom).map(|(top, bottom)| {
                (
                    top[lead..].as_chunks::<2>().0,
                    bottom[lead..].as_chunks::<2>().0,
                )
            });
            let middle = both.map_or(0..0, |(top, _)| lead..lead + top.len());
            chroma.extend((0..middle.start).map(|k| sample(average(k))));
            if let Some((top, bottom)) = both {
                chroma.extend(top.iter().zip(bottom).map(|(top, bottom)| {
                    let mut sum = [0.0f32; 4];
                    for pixel in [top[0], top[1], bottom[0], bottom[1]] {
                        for (sum, value) in sum.iter_mut().zip(pixel) {
                            *sum += value / 4.0;
                        }
                    }
                    sample(sum)
                }));
            }
            chroma.extend((middle.end..columns).map(|k| sample(average(k))));
        }
        chroma
    }
}

/// Display sets in the order they show, from the one showing.
#[derive(Default)]
struct Sets {
    sets: VecDeque<Set>,
    made: u64,
}

impl Sets {
    fn add(&mut self, start: f64, end: Option<f64>, images: Vec<Image>, canvas: (u32, u32)) {
        self.made += 1;
        let set = Set {
            id: self.made,
            start,
            end,
            images,
            canvas,
        };
        // In order, should a muxer have slipped one in late.
        let at = self
            .sets
            .iter()
            .rposition(|other| other.start <= start)
            .map_or(0, |index| index + 1);
        self.sets.insert(at, set);
    }

    /// The set showing at `time`, if it shows anything; those it has
    /// replaced go.
    fn at(&mut self, time: f64) -> Option<&Set> {
        while self.sets.len() > 1 && self.sets[1].start <= time + EPSILON {
            self.sets.pop_front();
        }
        self.sets.front().filter(|set| {
            set.start <= time + EPSILON
                && set.end.is_none_or(|end| time < end - EPSILON)
                && !set.images.is_empty()
        })
    }
}

/// A bitmap subtitle track, decoded as its packets are read, drawn into
/// frames.
pub(crate) struct Overlay {
    decoder: ffmpeg::decoder::Subtitle,
    stream: usize,
    time_base: f64,
    /// The canvas where the decoder doesn't say: the video's size.
    canvas: (u32, u32),
    /// Whether the canvas is fitted to the frame's height.
    fitted: bool,
    /// What a VobSub track's index says of how its subpictures show; and
    /// whether a bitmap track's forced events show alone.
    vobsub: vobsub::Index,
    /// The part of each object a PGS track's latest composition shows.
    pgs: Option<pgs::Crops>,
    coding: Coding,
    sets: Sets,
    /// The showing set's images as drawn, by its id.
    patches: Option<(u64, Vec<Patch>)>,
    /// The file the subtitles are in, where they aren't the media's.
    file: Option<OwnFile>,
}

/// Subtitles in a file of their own, read as the video plays.
struct OwnFile {
    input: Input,
    /// Where the media starts, which the file's times count from.
    start: f64,
    /// The stream's next packet, read but not yet due.
    next: Option<Packet>,
    ended: bool,
}

// SAFETY: the decoder and the file are used by one thread at a time, the
// job's.
unsafe impl Send for Overlay {}

impl Overlay {
    /// For the subtitles in `stream` of `input`, over video of `size`,
    /// drawn into frames coded as `coding` says; a DVD title set's in the
    /// palette of the IFO beside its VOB, read from `source`.
    pub fn open(
        input: &Input,
        stream: usize,
        size: (u32, u32),
        coding: Coding,
        source: &Source,
    ) -> Result<Self, Error> {
        let palette = match source {
            Source::File(path) => vobsub::ifo_beside(path),
            Source::Stream { .. } => None,
        };
        Self::of(input, stream, size, coding, palette.as_deref())
    }

    /// For the subtitles in `stream` of the file at `path`, timed from
    /// the media's `start`, read from a while before `from` as the video
    /// plays, over video of `size`, drawn into frames coded as `coding`
    /// says.
    pub fn file(
        (path, stream): (&Path, usize),
        (start, from): (f64, f64),
        size: (u32, u32),
        coding: Coding,
    ) -> Result<Self, Error> {
        let mut input = ffmpeg_safe::input_file(path)
            .map_err(|err| Error::Source(format!("can't open {}: {err}", path.display())))?;
        let mut overlay = Self::of(&input, stream, size, coding, None)?;
        let before = from - start - LOOKBACK;
        if before > 0.0 {
            seek_before(&mut input, stream, before);
        }
        overlay.file = Some(OwnFile {
            input,
            start,
            next: None,
            ended: false,
        });
        Ok(overlay)
    }

    fn of(
        input: &Input,
        stream: usize,
        size: (u32, u32),
        coding: Coding,
        palette: Option<&Path>,
    ) -> Result<Self, Error> {
        let fail = |err: ffmpeg::Error| Error::Source(format!("can't decode the subtitles: {err}"));
        let (parameters, time_base) = {
            let stream = input
                .stream(stream)
                .ok_or_else(|| Error::Source(format!("there is no stream {stream}")))?;
            (stream.parameters(), stream.time_base())
        };
        let decoder =
            ffmpeg_safe::subtitle_decoder(&parameters, time_base, None, palette).map_err(fail)?;
        let vobsub = if parameters.id() == codec::Id::DVD_SUBTITLE {
            vobsub::Index::of(ffmpeg_safe::extradata(&parameters))
        } else {
            vobsub::Index::default()
        };
        Ok(Self {
            decoder,
            stream,
            time_base: f64::from(time_base),
            canvas: size,
            fitted: ffmpeg_safe::fitted_to_height(parameters.id()),
            vobsub,
            pgs: (parameters.id() == codec::Id::HDMV_PGS_SUBTITLE).then(pgs::Crops::default),
            coding,
            sets: Sets::default(),
            patches: None,
            file: None,
        })
    }

    /// As it is, its forced events drawn `alone`, if so, as well as where
    /// its VobSub index says they are.
    #[must_use]
    pub fn forced_alone(mut self, alone: bool) -> Self {
        self.vobsub.forced_only |= alone;
        self
    }

    /// The media's stream it takes packets of: none, where they're a
    /// file's.
    pub fn stream(&self) -> Option<usize> {
        self.file.is_none().then_some(self.stream)
    }

    /// Take a file's packets due by `time`, keeping only the sets that
    /// may still show.
    fn read_to(&mut self, time: f64) {
        while let Some(packet) = self.due(time) {
            self.take(&packet);
            self.sets.at(time);
        }
    }

    /// The file's next packet, if it's due by `time`.
    fn due(&mut self, time: f64) -> Option<Packet> {
        let stream = self.stream;
        let file = self.file.as_mut()?;
        if file.next.is_none() && !file.ended {
            file.next = file
                .input
                .packets()
                .find(|(of, _)| of.index() == stream)
                .map(|(_, packet)| packet);
            file.ended = file.next.is_none();
        }
        let at = file
            .next
            .as_ref()?
            .pts()
            .map(|pts| pts as f64 * self.time_base);
        // One of no time is taken at once.
        at.is_none_or(|at| file.start + at <= time + EPSILON)
            .then(|| file.next.take())
            .flatten()
    }

    /// Decode a packet of the subtitles.
    pub fn take(&mut self, packet: &Packet) {
        if let (Some(crops), Some(data)) = (&mut self.pgs, packet.data()) {
            crops.read(data);
        }
        let mut decoded = Decoded(ffmpeg::Subtitle::new());
        match self.decoder.decode(packet, &mut decoded.0) {
            Ok(true) => {}
            Ok(false) => return,
            Err(err) => {
                log::debug!("a bitmap subtitle didn't decode: {err}");
                return;
            }
        }
        let subtitle = &decoded.0;
        let Some(base) = subtitle
            .pts()
            .map(|pts| pts as f64 / f64::from(ffi::AV_TIME_BASE))
            .or_else(|| packet.pts().map(|pts| pts as f64 * self.time_base))
        else {
            return;
        };
        // A file's times count from where the media starts.
        let base = base + self.file.as_ref().map_or(0.0, |file| file.start);
        let start = base + f64::from(subtitle.start()) / 1000.0;
        let end = match subtitle.end() {
            0 | u32::MAX if packet.duration() > 0 => {
                Some(base + packet.duration() as f64 * self.time_base)
            }
            0 | u32::MAX => None,
            end => Some(base + f64::from(end) / 1000.0),
        };
        // SAFETY: the decoder is open. PGS's sets its size from the
        // canvas each display set gives. Read through the pointer, never a
        // reference: it holds the file's numbers, which its Rust enums may
        // have no variant for.
        let canvas = unsafe {
            let raw = self.decoder.as_ptr();
            ((*raw).width, (*raw).height)
        };
        let canvas = match canvas {
            (width, height) if width > 0 && height > 0 => (width as u32, height as u32),
            _ => self.canvas,
        };
        let images = subtitle
            .rects()
            .enumerate()
            .filter_map(|(at, rect)| match rect {
                Rect::Bitmap(bitmap) => {
                    let crop = self.pgs.and_then(|crops| crops.of(at));
                    image(&bitmap, &self.vobsub, crop)
                }
                _ => None,
            })
            .collect();
        self.sets.add(start, end, images, canvas);
    }

    /// Blend into `frame`, NV12 or P010, what shows at `time`.
    pub fn draw(&mut self, frame: &mut frame::Video, time: f64) {
        self.read_to(time);
        if ten_bit(frame).is_none() {
            return;
        }
        let Some(set) = self.sets.at(time) else {
            return;
        };
        let size = (frame.width() as usize, frame.height() as usize);
        if self.patches.as_ref().is_none_or(|(id, _)| *id != set.id) {
            let across = across(set.canvas, self.fitted.then_some(self.canvas), size);
            let patches = set
                .images
                .iter()
                .filter_map(|image| patch(image, (set.canvas, across), size, &self.coding))
                .collect();
            self.patches = Some((set.id, patches));
        }
        if let Some((_, patches)) = &self.patches {
            blend(frame, patches);
        }
    }
}

/// Whether `frame` is P010 rather than NV12; neither, it's drawn into not
/// at all.
pub(crate) fn ten_bit(frame: &frame::Video) -> Option<bool> {
    match frame.format() {
        Pixel::NV12 => Some(false),
        Pixel::P010LE => Some(true),
        _ => None,
    }
}

/// Blend `patches` into `frame`, NV12 or P010. On x86_64, built for
/// SSE2, it's built for AVX2 too, and runs so where the CPU has it.
pub(crate) fn blend(frame: &mut frame::Video, patches: &[Patch]) {
    let Some(ten_bit) = ten_bit(frame) else {
        return;
    };
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the CPU has AVX2.
        return unsafe { blend_avx2(frame, patches, ten_bit) };
    }
    blend_as_built(frame, patches, ten_bit);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn blend_avx2(frame: &mut frame::Video, patches: &[Patch], ten_bit: bool) {
    blend_as_built(frame, patches, ten_bit);
}

#[inline(always)]
fn blend_as_built(frame: &mut frame::Video, patches: &[Patch], ten_bit: bool) {
    let (luma, stride) =
        ffmpeg_safe::plane_mut(frame, 0).expect("a frame made here, stored top down");
    for patch in patches {
        blend_luma(luma, stride, patch, ten_bit);
    }
    let (chroma, stride) =
        ffmpeg_safe::plane_mut(frame, 1).expect("a frame made here, stored top down");
    for patch in patches {
        blend_chroma(chroma, stride, patch, ten_bit);
    }
}

/// Seek `input` to its packets of `stream` from at or before `time`, in
/// seconds; else back to its start. FFmpeg's index of a `.sup` holds a
/// display set's last packet, so a seek goes past the rest of it, or past
/// the first set to one after `time`.
fn seek_before(input: &mut Input, stream: usize, time: f64) {
    let ts = (time * f64::from(ffi::AV_TIME_BASE)).round() as i64;
    // SAFETY: the context is open; seeking to the packet at or before
    // `ts`.
    unsafe { ffi::avformat_seek_file(input.as_mut_ptr(), -1, i64::MIN, ts, ts, 0) };
    let landed = input
        .packets()
        .find(|(of, _)| of.index() == stream)
        .and_then(|(of, packet)| Some(packet.pts()? as f64 * f64::from(of.time_base())));
    if landed.is_none_or(|at| at > time) {
        // SAFETY: as above; to its first byte.
        unsafe { ffi::av_seek_frame(input.as_mut_ptr(), -1, 0, ffi::AVSEEK_FLAG_BYTE) };
    }
}

/// A decoded rect's image, copied out of it, as a VobSub track's
/// `index` shows it, if it does: of a PGS object, its part `crop`.
fn image(bitmap: &Bitmap, index: &vobsub::Index, crop: Option<pgs::Crop>) -> Option<Image> {
    // SAFETY: the rect belongs to a subtitle being read. Its `data[0]`
    // holds `h` rows of `w` palette indices, `linesize[0]` bytes apart,
    // and `data[1]` its `nb_colors` palette entries.
    unsafe {
        let raw = &*bitmap.as_ptr();
        if !index.shows(raw.flags & ffi::AV_SUBTITLE_FLAG_FORCED != 0) {
            return None;
        }
        let (width, height) = (raw.w.max(0) as usize, raw.h.max(0) as usize);
        let stride = raw.linesize[0].max(0) as usize;
        if width == 0 || height == 0 || stride < width {
            return None;
        }
        if raw.data[0].is_null() || raw.data[1].is_null() {
            return None;
        }
        let rows = slice::from_raw_parts(raw.data[0], stride * (height - 1) + width);
        let (rows, (width, height)) = pgs::cropped(rows, stride, (width, height), crop)?;
        let palette = slice::from_raw_parts(
            raw.data[1].cast::<u32>(),
            raw.nb_colors.clamp(0, 256) as usize,
        );
        let mut indices = Vec::with_capacity(width * height);
        for row in rows.chunks(stride).take(height) {
            indices.extend_from_slice(&row[..width]);
        }
        let (x, y) = index.place((raw.x, raw.y));
        Some(Image {
            x,
            y,
            width,
            height,
            indices,
            palette: index.palette(palette).to_vec(),
        })
    }
}

/// Where a set's `canvas` goes across a frame of `size` square pixels: its
/// left and width, in fractions of the frame's width. All of it, or for
/// PGS's, on video coded `fitted`, fitted to its height without
/// stretching, centred, as the player fits it.
fn across(canvas: (u32, u32), fitted: Option<(u32, u32)>, size: (usize, usize)) -> [f64; 2] {
    let Some(video) = fitted else {
        return [0.0, 1.0];
    };
    let shape = fit::sd_shape(video).unwrap_or(size.0 as f32 / size.1 as f32);
    fit::across(canvas.0 as f32 / canvas.1 as f32, shape).map(f64::from)
}

/// `image` as drawn into a frame of `size`, its `canvas` stretched over
/// the frame, or across the part of it `from` and `across` (in fractions
/// of its width) say.
pub(crate) fn patch(
    image: &Image,
    (canvas, [from, across]): ((u32, u32), [f64; 2]),
    size: (usize, usize),
    coding: &Coding,
) -> Option<Patch> {
    if image.indices.len() < image.width * image.height {
        return None;
    }
    // Each index's color, those past the palette clear.
    let mut colors = [[0.0f32; 4]; 256];
    for (color, &argb) in colors.iter_mut().zip(&image.palette) {
        *color = coding.color(argb);
    }
    let scale = |frame: f64, canvas: u32| frame / f64::from(canvas.max(1));
    let scale_x = scale(size.0 as f64 * across, canvas.0);
    // Where it starts, in canvas pixels from the frame's left.
    let (left, columns) = taps(
        f64::from(image.x) + size.0 as f64 * from / scale_x,
        image.width,
        scale_x,
        size.0,
    )?;
    let (top, rows) = taps(
        f64::from(image.y),
        image.height,
        scale(size.1 as f64, canvas.1),
        size.1,
    )?;
    // Across, a row of the image as the rows down first take it, kept
    // while they do: as many rows as one of them takes from, each in a
    // place of its own.
    let width = columns.len();
    let kept = rows.reach();
    let mut across = vec![[0.0f32; 4]; kept * width];
    let mut held = vec![usize::MAX; kept];
    let mut pixels = Vec::with_capacity(rows.len() * width);
    for taps in rows.iter() {
        let start = pixels.len();
        for &(source, weight) in taps.iter().filter(|&&(_, weight)| weight > 0.0) {
            let place = source % kept;
            let row = &mut across[place * width..(place + 1) * width];
            if held[place] != source {
                held[place] = source;
                let line = &image.indices[source * image.width..(source + 1) * image.width];
                match columns.count {
                    1 => mix_across(row, line, &colors, columns.taps.as_chunks::<1>().0),
                    2 => mix_across(row, line, &colors, columns.taps.as_chunks::<2>().0),
                    3 => mix_across(row, line, &colors, columns.taps.as_chunks::<3>().0),
                    _ => mix_across(row, line, &colors, columns.iter()),
                }
            }
            // Down, each tap in turn, the first onto nothing.
            if pixels.len() == start {
                let first = row
                    .iter()
                    .map(|pixel| pixel.map(|value| 0.0 + value * weight));
                pixels.extend(first);
            } else {
                for (out, pixel) in pixels[start..].iter_mut().zip(&*row) {
                    for (sum, value) in out.iter_mut().zip(pixel) {
                        *sum += value * weight;
                    }
                }
            }
        }
        pixels.resize(start + width, [0.0; 4]);
    }
    Some(Patch::new(left, top, width, rows.len(), pixels))
}

/// Each of `row`'s pixels, the image's `line` as `taps` take it across,
/// each in turn.
fn mix_across<'a, T: AsRef<[(usize, f32)]> + ?Sized + 'a>(
    row: &mut [[f32; 4]],
    line: &[u8],
    colors: &[[f32; 4]; 256],
    taps: impl IntoIterator<Item = &'a T>,
) {
    for (pixel, taps) in row.iter_mut().zip(taps) {
        let mut sum = [0.0f32; 4];
        for &(source, weight) in taps.as_ref() {
            let color = colors[usize::from(line[source])];
            for (sum, value) in sum.iter_mut().zip(color) {
                *sum += value * weight;
            }
        }
        *pixel = sum;
    }
}

/// For each frame pixel along an axis, the image's pixels it takes and
/// their weights, `count` of them, the most any takes: those after what
/// it takes weigh nothing, as adding nothing leaves a sum as it was.
struct Taps {
    count: usize,
    taps: Vec<(usize, f32)>,
}

impl Taps {
    fn len(&self) -> usize {
        self.taps.len() / self.count
    }

    fn iter(&self) -> slice::ChunksExact<'_, (usize, f32)> {
        self.taps.chunks_exact(self.count)
    }

    /// How many of the image's pixels a frame pixel takes from, from the
    /// first it takes to the last; one at least.
    fn reach(&self) -> usize {
        let reach = |taps: &[(usize, f32)]| Some(taps.last()?.0 - taps.first()?.0 + 1);
        self.iter().filter_map(reach).max().unwrap_or(1)
    }
}

/// Along one axis, where an image `length` pixels long from `start` on
/// the canvas lands in a frame `size` pixels long, at `scale` frame pixels
/// a canvas pixel: the first frame pixel it may touch, and for each from
/// there the image's pixels it takes and their weights.
fn taps(start: f64, length: usize, scale: f64, size: usize) -> Option<(usize, Taps)> {
    if length == 0 || size == 0 || scale.is_nan() || scale <= 0.0 {
        return None;
    }
    let end = start + length as f64;
    let first = ((start - 1.0) * scale).floor().max(0.0) as usize;
    let last = (((end + 1.0) * scale).ceil().max(0.0) as usize).min(size);
    if first >= last {
        return None;
    }
    let each =
        |out: usize, tap: &mut dyn FnMut(usize, f32)| taps_of(out, start, length, scale, tap);
    let count = (first..last)
        .map(|out| {
            let mut count = 0;
            each(out, &mut |_, _| count += 1);
            count
        })
        .max()
        .unwrap_or(0)
        .max(1);
    let mut taps = Vec::with_capacity((last - first) * count);
    for out in first..last {
        let from = taps.len();
        each(out, &mut |source, weight| taps.push((source, weight)));
        // Its last again, or any.
        let last = taps
            .get(from..)
            .and_then(<[_]>::last)
            .map_or(0, |&(source, _)| source);
        taps.resize(from + count, (last, 0.0));
    }
    Some((first, Taps { count, taps }))
}

/// Of a frame pixel `out` along an axis, as `taps` lays them out, each of
/// the image's pixels it takes and its weight, in turn. Enlarged, the
/// image is interpolated; shrunk, averaged.
fn taps_of(out: usize, start: f64, length: usize, scale: f64, tap: &mut dyn FnMut(usize, f32)) {
    if scale >= 1.0 {
        // Its center, among the image's pixels' centers.
        let at = (out as f64 + 0.5) / scale - start - 0.5;
        let below = at.floor();
        let fraction = (at - below) as f32;
        for (source, weight) in [(below, 1.0 - fraction), (below + 1.0, fraction)] {
            if weight > 0.0 && source >= 0.0 && source < length as f64 {
                tap(source as usize, weight);
            }
        }
    } else {
        // What of the image it covers.
        let (from, to) = (out as f64 / scale - start, (out + 1) as f64 / scale - start);
        let mut source = from.floor().max(0.0);
        while source < to.min(length as f64) {
            let covered = (to.min(source + 1.0) - from.max(source)) * scale;
            if covered > 0.0 {
                tap(source as usize, covered as f32);
            }
            source += 1.0;
        }
    }
}

/// Limited range's levels: black and luma's span, chroma's middle and
/// span, and the most a sample holds.
struct Levels {
    black: f32,
    luma: f32,
    middle: f32,
    chroma: f32,
    most: f32,
}

/// How deep a plane's samples are: NV12's bytes, or P010's 16 bits with
/// the value in the top ten.
trait Depth {
    type Sample: Copy;
    const LEVELS: Levels;

    /// A plane's bytes as its samples, as many as they hold whole.
    fn samples(bytes: &mut [u8]) -> &mut [Self::Sample];

    fn read(sample: Self::Sample) -> f32;

    /// `value` rounded, as much as a sample holds at most.
    fn write(value: f32) -> Self::Sample;
}

struct Eight;

struct Ten;

impl Depth for Eight {
    type Sample = u8;
    const LEVELS: Levels = Levels {
        black: 16.0,
        luma: 219.0,
        middle: 128.0,
        chroma: 224.0,
        most: 255.0,
    };

    #[inline(always)]
    fn samples(bytes: &mut [u8]) -> &mut [u8] {
        bytes
    }

    #[inline(always)]
    fn read(sample: u8) -> f32 {
        f32::from(sample)
    }

    #[inline(always)]
    fn write(value: f32) -> u8 {
        value.round().clamp(0.0, Self::LEVELS.most) as u8
    }
}

impl Depth for Ten {
    type Sample = [u8; 2];
    const LEVELS: Levels = Levels {
        black: 64.0,
        luma: 876.0,
        middle: 512.0,
        chroma: 896.0,
        most: 1023.0,
    };

    #[inline(always)]
    fn samples(bytes: &mut [u8]) -> &mut [[u8; 2]] {
        bytes.as_chunks_mut().0
    }

    #[inline(always)]
    fn read(sample: [u8; 2]) -> f32 {
        f32::from(u16::from_le_bytes(sample) >> 6)
    }

    #[inline(always)]
    fn write(value: f32) -> [u8; 2] {
        ((value.round().clamp(0.0, Self::LEVELS.most) as u16) << 6).to_le_bytes()
    }
}

/// Blend `patch` into a frame's luma plane, `stride` bytes a row, P010's
/// if `ten_bit`, else NV12's.
#[inline(always)]
fn blend_luma(plane: &mut [u8], stride: usize, patch: &Patch, ten_bit: bool) {
    if ten_bit {
        luma::<Ten>(plane, stride, patch);
    } else {
        luma::<Eight>(plane, stride, patch);
    }
}

#[inline(always)]
fn luma<D: Depth>(plane: &mut [u8], stride: usize, patch: &Patch) {
    if patch.width == 0 {
        return;
    }
    let bytes = size_of::<D::Sample>();
    for (row, pixels) in patch.pixels.chunks(patch.width).enumerate() {
        // Each of the row's pixels over a sample, as many as the plane
        // holds whole.
        let start = (patch.y + row) * stride + patch.x * bytes;
        let Some(line) = plane.get_mut(start..) else {
            continue;
        };
        let long = (line.len() / bytes).min(pixels.len());
        let samples = D::samples(&mut line[..long * bytes]);
        for (sample, &[y, _, _, alpha]) in samples.iter_mut().zip(pixels) {
            blend_sample::<D>(sample, (D::LEVELS.black, D::LEVELS.luma), y, alpha);
        }
    }
}

/// Blend `patch` into a frame's chroma plane, `stride` bytes a row: blue
/// and red differences interleaved, each at half the size each way.
#[inline(always)]
fn blend_chroma(plane: &mut [u8], stride: usize, patch: &Patch, ten_bit: bool) {
    if ten_bit {
        chroma::<Ten>(plane, stride, patch);
    } else {
        chroma::<Eight>(plane, stride, patch);
    }
}

#[inline(always)]
fn chroma<D: Depth>(plane: &mut [u8], stride: usize, patch: &Patch) {
    let columns = patch.chroma_columns();
    if columns == 0 {
        return;
    }
    let bytes = size_of::<D::Sample>();
    for (row, values) in (patch.y / 2..).zip(patch.chroma.chunks(columns)) {
        // Each column's pair of samples, as many as the plane holds whole.
        let start = row * stride + patch.x / 2 * 2 * bytes;
        let Some(samples) = plane.get_mut(start..) else {
            continue;
        };
        let long = (samples.len() / (2 * bytes)).min(values.len());
        let samples = D::samples(&mut samples[..long * 2 * bytes]);
        for (sample, &[value, alpha]) in samples.iter_mut().zip(values.as_flattened()) {
            blend_sample::<D>(sample, (D::LEVELS.middle, D::LEVELS.chroma), value, alpha);
        }
    }
}

/// Blend `value`, premultiplied by `alpha`, into `sample`, its levels
/// `base` (where 0 is) and `span`.
#[inline(always)]
fn blend_sample<D: Depth>(
    sample: &mut D::Sample,
    (base, span): (f32, f32),
    value: f32,
    alpha: f32,
) {
    let over = base * alpha + span * value;
    let blended = D::write(D::read(*sample) * (1.0 - alpha) + over);
    // Not where nothing shows.
    *sample = if alpha <= 0.0 { *sample } else { blended };
}

#[cfg(test)]
#[path = "tests/overlay.rs"]
mod tests;
