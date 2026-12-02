//! Text subtitles drawn into video as it's re-encoded, as the player draws
//! them: every cue read as its script has it, with its file's fonts
//! (`subtitles::Reading`), those showing at a frame's time laid out with
//! the app's text system, in its style and font, on a picture the frame's
//! size, and drawn again only when what shows changes: into the frames'
//! layer (`layer`), in their colors, blended into each frame while it
//! shows.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use ffmpeg::ffi;
use ffmpeg_next as ffmpeg;
use gpui::{Bounds, ContentTransform, Pixels, SharedString, TextSystem, WindowTextSystem};
use subtitles::render::{Framing, Places};
use subtitles::{CueContent, CueQueue, Matrix, SubtitleStyle, YCbCr};

use crate::layer::{Drawn, Layer, Text};
use crate::overlay::Coding;
use crate::subtitles::{Cue, Reading};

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
    /// them; else only where it's re-encoded anyway, or the device can't
    /// show them as here.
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
pub(crate) struct Picture {
    pixels: (f32, f32),
    ycbcr: YCbCr,
}

impl Picture {
    /// Of the source's `pixels`, encoded as `ycbcr` says.
    pub fn new(pixels: (u32, u32), ycbcr: YCbCr) -> Self {
        Self {
            pixels: (pixels.0 as f32, pixels.1 as f32),
            ycbcr,
        }
    }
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

/// How long a job waits for its subtitles to be read before it goes on
/// without them, drawing them in once they are: a big file far away can
/// take longer than a device waits for the first segment.
const FIRST_CUES: Duration = Duration::from_secs(5);

/// Text subtitles drawn into frames.
pub(crate) struct TextOverlay {
    reading: Arc<Reading>,
    /// Every cue, in the order they start, timed from the media's `start`:
    /// none till they're read.
    cues: Option<Arc<Vec<Cue>>>,
    start: f64,
    /// How many of them have been queued.
    queued: usize,
    queue: CueQueue,
    text_system: WindowTextSystem,
    /// What rasterizes its glyphs.
    fonts: Arc<TextSystem>,
    style: SubtitleStyle,
    font: SharedString,
    picture: Picture,
    /// Where ASS lines that collide went.
    places: Places,
    coding: Coding,
}

impl TextOverlay {
    /// For `text` of media that starts at `start`, over the source's
    /// `pixels`, encoded as `ycbcr` says, drawn into frames coded as
    /// `coding` says, waiting a little for its cues to be read: or why
    /// they couldn't be.
    pub fn new(
        text: &DrawnText,
        start: f64,
        (pixels, ycbcr): ((u32, u32), YCbCr),
        coding: Coding,
    ) -> Result<Self, String> {
        let cues = text.reading.cues_within(FIRST_CUES).transpose()?;
        if cues.is_none() {
            log::info!("the subtitles are drawn in once they're read");
        }
        let drawing = &text.drawing;
        Ok(Self {
            reading: Arc::clone(&text.reading),
            cues,
            start,
            queued: 0,
            queue: CueQueue::default(),
            text_system: WindowTextSystem::new(Arc::clone(&drawing.text_system)),
            fonts: Arc::clone(&drawing.text_system),
            style: drawing.style.clone(),
            font: drawing.font.clone(),
            picture: Picture::new(pixels, ycbcr),
            places: Places::default(),
            coding,
        })
    }

    /// Draw into `layer` what shows at `time`, in the media's timestamps,
    /// once for as long as it shows: nothing till the cues are read.
    pub fn draw(&mut self, layer: &mut Layer, time: f64) {
        if self.cues.is_none() {
            match self.reading.cues_within(Duration::ZERO) {
                None => return layer.clear(),
                Some(Ok(cues)) => self.cues = Some(cues),
                Some(Err(err)) => {
                    log::warn!("the subtitles can't be drawn in: {err}");
                    self.cues = Some(Arc::default());
                }
            }
        }
        let time = time - self.start;
        self.queue_to(time);
        let showing = self.queue.showing(time);
        if showing.is_empty() {
            return layer.clear();
        }
        if layer.show(&Drawn::Text(Arc::clone(&showing))) {
            return;
        }
        let text = Text {
            showing,
            style: &self.style,
            font: &self.font,
            picture: &self.picture,
            places: &mut self.places,
            text_system: &self.text_system,
            fonts: &self.fonts,
        };
        layer.draw_text(text, &self.coding);
        // Lines laid out before last time aren't kept.
        self.text_system.finish_frame();
    }

    /// Queue the cues that start by `time`, but those over by then.
    fn queue_to(&mut self, time: f64) {
        let Some(cues) = &self.cues else {
            return;
        };
        while let Some(cue) = cues.get(self.queued).filter(|cue| cue.start <= time) {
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
}

#[cfg(test)]
#[path = "tests/text.rs"]
mod tests;
