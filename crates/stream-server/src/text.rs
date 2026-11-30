//! Text subtitles drawn into video as it's re-encoded, as the player draws
//! them: every cue read as its script has it, with its file's fonts
//! (`subtitles::Reading`), those showing at a frame's time laid out with
//! the app's text system, in its style and font, on a picture the frame's
//! size, and drawn again only when what shows changes: into tiles of the
//! frame, in its colors, blended into each frame while it shows.

use std::fmt;
use std::sync::Arc;

use ffmpeg::{ffi, frame};
use ffmpeg_next as ffmpeg;
use gpui::{Bounds, ContentTransform, Pixels, SharedString, TextSystem, WindowTextSystem};
use subtitles::render::raster::{self, Target};
use subtitles::render::{Framing, Places};
use subtitles::{CueContent, CueQueue, Matrix, Showing, SubtitleStyle, YCbCr};

use crate::overlay::{self, Coding, Patch};
use crate::subtitles::{Cue, Reading};

/// How many pixels across and down a tile of drawn text is: even, as a
/// chroma sample is of two pixels each way.
const TILE: usize = 64;

/// How text subtitles are drawn into a cast's video, as the app draws
/// them.
#[derive(Clone)]
pub struct TextDrawing {
    /// The app's, which has the fonts it shows and those files bring.
    pub text_system: Arc<TextSystem>,
    pub style: SubtitleStyle,
    /// The font the style's text is in.
    pub font: SharedString,
    /// Drawn in even where the video would be sent as it is, re-encoded for
    /// them; else only where it's re-encoded anyway.
    pub always: bool,
}

impl PartialEq for TextDrawing {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.text_system, &other.text_system)
            && self.style == other.style
            && self.font == other.font
            && self.always == other.always
    }
}

impl fmt::Debug for TextDrawing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextDrawing")
            .field("style", &self.style)
            .field("font", &self.font)
            .field("always", &self.always)
            .finish_non_exhaustive()
    }
}

/// A cast's text subtitles drawn into its video: their cues, being read,
/// and how they're drawn.
pub(crate) struct DrawnText {
    pub reading: Arc<Reading>,
    pub drawing: TextDrawing,
}

/// The picture a cast's subtitles go on: upright, the frame, of the
/// source's pixels, encoded as the source is.
struct Picture {
    pixels: (f32, f32),
    ycbcr: YCbCr,
}

impl Framing for Picture {
    fn fit(&self, bounds: Bounds<Pixels>, _: bool) -> Bounds<Pixels> {
        bounds
    }

    fn decoded(&self, shown: Bounds<Pixels>) -> (f32, f32) {
        (f32::from(shown.size.width), f32::from(shown.size.height))
    }

    fn place(&self, rect: [f32; 4]) -> ([f32; 4], ContentTransform) {
        (rect, ContentTransform::IDENTITY)
    }

    fn pixels(&self) -> Option<(f32, f32)> {
        Some(self.pixels)
    }

    fn ycbcr(&self) -> Option<YCbCr> {
        Some(self.ycbcr)
    }
}

/// How the source's pictures, `height` tall, are encoded, as its tags say:
/// the matrix chosen as the player chooses it.
pub(crate) fn source_ycbcr(tags: &ffmpeg_safe::Tags, height: u32) -> YCbCr {
    use ffi::AVColorSpace::*;
    let matrix = match tags.space() {
        Some(AVCOL_SPC_BT709) => Matrix::Bt709,
        Some(AVCOL_SPC_FCC) => Matrix::Fcc,
        Some(AVCOL_SPC_SMPTE240M) => Matrix::Smpte240M,
        Some(AVCOL_SPC_BT2020_NCL | AVCOL_SPC_BT2020_CL) => Matrix::Bt2020,
        None if height >= 720 => Matrix::Bt709,
        _ => Matrix::Bt601,
    };
    YCbCr {
        matrix,
        full_range: tags.range() == Some(ffi::AVColorRange::AVCOL_RANGE_JPEG),
    }
}

/// Text subtitles drawn into frames.
pub(crate) struct TextOverlay {
    /// Every cue, in the order they start, timed from the media's `start`.
    cues: Arc<Vec<Cue>>,
    start: f64,
    /// How many of them have been queued.
    queued: usize,
    queue: CueQueue,
    text_system: WindowTextSystem,
    style: SubtitleStyle,
    font: SharedString,
    picture: Picture,
    /// Where ASS lines that collide went.
    places: Places,
    coding: Coding,
    /// What showed last, and the patches it was drawn into.
    drawn: Option<(Showing, Vec<Patch>)>,
}

impl TextOverlay {
    /// For `text` of media that starts at `start`, over the source's
    /// `pixels`, encoded as `ycbcr` says, drawn into frames coded as
    /// `coding` says: once its cues are read, or why they weren't.
    pub fn new(
        text: &DrawnText,
        start: f64,
        (pixels, ycbcr): ((u32, u32), YCbCr),
        coding: Coding,
    ) -> Result<Self, String> {
        let cues = text.reading.cues()?;
        let drawing = &text.drawing;
        Ok(Self {
            cues,
            start,
            queued: 0,
            queue: CueQueue::default(),
            text_system: WindowTextSystem::new(Arc::clone(&drawing.text_system)),
            style: drawing.style.clone(),
            font: drawing.font.clone(),
            picture: Picture {
                pixels: (pixels.0 as f32, pixels.1 as f32),
                ycbcr,
            },
            places: Places::default(),
            coding,
            drawn: None,
        })
    }

    /// Blend into `frame`, NV12 or P010, what shows at `time`, in the
    /// media's timestamps.
    pub fn draw(&mut self, frame: &mut frame::Video, time: f64) {
        if overlay::ten_bit(frame).is_none() {
            return;
        }
        let time = time - self.start;
        self.queue_to(time);
        let showing = self.queue.showing(time);
        let size = (frame.width() as usize, frame.height() as usize);
        if self
            .drawn
            .as_ref()
            .is_none_or(|(shown, _)| !Arc::ptr_eq(shown, &showing))
        {
            let patches = self.patches(&showing, size);
            self.drawn = Some((showing, patches));
        }
        if let Some((_, patches)) = &self.drawn {
            overlay::blend(frame, patches);
        }
    }

    /// Queue the cues that start by `time`, but those over by then.
    fn queue_to(&mut self, time: f64) {
        while let Some(cue) = self.cues.get(self.queued).filter(|cue| cue.start <= time) {
            self.queued += 1;
            if cue.end > time {
                let content = CueContent {
                    texts: cue.texts.clone(),
                    bitmaps: Vec::new(),
                };
                self.queue.push(subtitles::Cue::new(
                    cue.start,
                    Some(cue.end),
                    Some(Arc::new(content)),
                ));
            }
        }
    }

    /// `showing`, drawn into patches of a frame of `size`.
    fn patches(&mut self, showing: &Showing, size: (usize, usize)) -> Vec<Patch> {
        let paints = raster::text_overlay(
            showing,
            &self.style,
            &self.font,
            (size.0 as f32, size.1 as f32),
            Some(&self.picture),
            &mut self.places,
            &self.text_system,
        );
        // Lines laid out before last time aren't kept.
        self.text_system.finish_frame();
        let mut tiles = Tiles::new(size, self.coding);
        raster::draw_text(&mut tiles, &paints, &self.text_system);
        tiles.patches()
    }
}

/// Text drawn at a frame's size, in tiles `TILE` pixels square, each made
/// as it's first drawn into: premultiplied R'G'B' as the frame's transfer
/// has it, and opacity.
pub(crate) struct Tiles {
    size: (usize, usize),
    coding: Coding,
    /// Across, then down.
    tiles: Vec<Option<Box<[[f32; 4]]>>>,
}

impl Tiles {
    pub fn new(size: (usize, usize), coding: Coding) -> Self {
        Self {
            size,
            coding,
            tiles: vec![None; size.0.div_ceil(TILE) * size.1.div_ceil(TILE)],
        }
    }

    /// Each tile drawn into, as a patch of the frame in its colors.
    pub fn patches(self) -> Vec<Patch> {
        let (frame_width, frame_height) = self.size;
        let across = frame_width.div_ceil(TILE);
        let coding = self.coding;
        self.tiles
            .into_iter()
            .enumerate()
            .filter_map(|(at, tile)| {
                let (x, y) = (at % across * TILE, at / across * TILE);
                let (width, height) = (TILE.min(frame_width - x), TILE.min(frame_height - y));
                // In the tile's own room: the frame's edge cuts some off.
                let pixels = tile?
                    .into_vec()
                    .into_iter()
                    .enumerate()
                    .filter(|(at, _)| at % TILE < width && at / TILE < height)
                    .map(|(_, pixel)| coding.ycbcr(pixel))
                    .collect();
                Some(Patch::new(x, y, width, height, pixels))
            })
            .collect()
    }
}

impl Target for Tiles {
    fn size(&self) -> (usize, usize) {
        self.size
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        self.coding.signal(srgb)
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        self.blend_span(x, y, signal, &[alpha]);
    }

    fn blend_span(&mut self, x: usize, y: usize, signal: [f32; 3], alphas: &[f32]) {
        let (width, height) = self.size;
        if x >= width || y >= height {
            return;
        }
        let alphas = &alphas[..alphas.len().min(width - x)];
        let row = y / TILE * width.div_ceil(TILE);
        // A tile's row at a time, each tile made when something shows in it.
        let (mut from, mut alphas) = (x, alphas);
        while !alphas.is_empty() {
            let (these, rest) = alphas.split_at((TILE - from % TILE).min(alphas.len()));
            alphas = rest;
            let at = from;
            from += these.len();
            if these.iter().all(|&alpha| alpha <= 0.0) {
                continue;
            }
            let Some(tile) = self.tiles.get_mut(row + at / TILE) else {
                return;
            };
            let tile = tile.get_or_insert_with(|| vec![[0.0; 4]; TILE * TILE].into_boxed_slice());
            let start = y % TILE * TILE + at % TILE;
            let pixels = tile.get_mut(start..start + these.len()).unwrap_or_default();
            for (pixel, &alpha) in pixels.iter_mut().zip(these) {
                if alpha <= 0.0 {
                    continue;
                }
                let alpha = alpha.min(1.0);
                for (value, signal) in pixel.iter_mut().zip(signal) {
                    *value = signal * alpha + *value * (1.0 - alpha);
                }
                pixel[3] = alpha + pixel[3] * (1.0 - alpha);
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/text.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/text_properties.rs"]
mod properties;
