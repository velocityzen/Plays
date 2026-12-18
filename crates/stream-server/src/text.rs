//! Text subtitles drawn into video as it's re-encoded, as the player draws
//! them: every cue read as its script has it, with its file's fonts
//! (`subtitles::Reading`), those showing at a frame's time laid out by the
//! app's typesetter, in its style and font, on a picture the frame's size,
//! and drawn again only when what shows changes: into the frames' layer
//! (`layer`), in their colors, blended into each frame while it shows.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use ffmpeg::ffi;
use ffmpeg_next as ffmpeg;
use subtitles::typeset::{Picture, Typeset, Typesetter};
use subtitles::{CueContent, CueQueue, Matrix, SubtitleStyle, YCbCr};

use crate::layer::{Drawn, Layer, Text};
use crate::overlay::Coding;
use crate::subtitles::{Cue, Reading, SoFar};

/// How text subtitles are drawn into a cast's video, as the app draws
/// them.
#[derive(Clone)]
pub struct TextDrawing {
    /// The app's, which has the fonts it shows and those files bring, and
    /// the font the style's text is in where it names none.
    pub typesetter: Arc<dyn Typesetter>,
    pub style: SubtitleStyle,
    /// Drawn in even where the video would be sent as it is, re-encoded for
    /// them; else only where it's re-encoded anyway, or the device can't
    /// show them as here.
    pub always: bool,
}

impl PartialEq for TextDrawing {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.typesetter, &other.typesetter)
            && self.style == other.style
            && self.always == other.always
    }
}

impl fmt::Debug for TextDrawing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextDrawing")
            .field("style", &self.style)
            .field("always", &self.always)
            .finish_non_exhaustive()
    }
}

/// A cast's text subtitles drawn into its video: their cues, being read,
/// and how they're drawn.
#[derive(Clone)]
pub(crate) struct DrawnText {
    pub reading: Arc<Reading>,
    pub drawing: TextDrawing,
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

/// How long a job waits, in all, for its subtitles to be read as far as
/// the frames it draws, before it goes on without, drawing them in once
/// they are: reading a big file far away from its start to where a job
/// starts can take longer than a device waits for a segment.
const FIRST_CUES: Duration = Duration::from_secs(5);

/// Text subtitles drawn into frames.
pub(crate) struct TextOverlay {
    reading: Arc<Reading>,
    /// The cues read so far, as last looked at, timed from the media's
    /// `start`.
    read: SoFar,
    start: f64,
    /// How far on their timeline cues have been queued: every one
    /// starting before it.
    queued_to: f64,
    /// Where one queued while it showed starts, its end not known then:
    /// queued again once it's known.
    open: Option<f64>,
    /// How much longer frames may wait for their cues, in all.
    patience: Duration,
    queue: CueQueue,
    /// Lays the text out and draws it, on the picture the frames show.
    typeset: Box<dyn Typeset>,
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
        // Once reading has begun: it can fail at once, as for a file
        // that isn't there.
        let asked = text.reading.now();
        let read = text.reading.read_to(f64::MIN, false, FIRST_CUES)?;
        let drawing = &text.drawing;
        Ok(Self {
            reading: Arc::clone(&text.reading),
            read,
            start,
            queued_to: f64::NEG_INFINITY,
            open: None,
            patience: FIRST_CUES.saturating_sub(text.reading.now() - asked),
            queue: CueQueue::default(),
            typeset: (drawing.typesetter).typeset(&drawing.style, Picture { pixels, ycbcr }),
            coding,
        })
    }

    /// Draw into `layer` what shows at `time`, in the media's timestamps,
    /// once for as long as it shows: waiting a while for the cues to be
    /// read so far, then going on without those that aren't.
    pub fn draw(&mut self, layer: &mut Layer, time: f64) {
        let time = time - self.start;
        self.read_to(time);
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
            typeset: &mut *self.typeset,
        };
        layer.draw_text(text, &self.coding);
    }

    /// Have the cues read as far as `time`, those starting at it too,
    /// waiting while there's patience left, as the reading's clock has it.
    /// Read to `time` alone, one more may start at it.
    fn read_to(&mut self, time: f64) {
        let time = time.next_up();
        if self.read.to >= time {
            return;
        }
        let asked = self.reading.now();
        match self.reading.read_to(time, false, self.patience) {
            Ok(read) => self.read = read,
            Err(err) => {
                log::warn!("the subtitles can't be drawn in: {err}");
                self.read = SoFar::default();
                self.read.to = f64::INFINITY;
            }
        }
        let had = self.patience;
        self.patience = self.patience.saturating_sub(self.reading.now() - asked);
        if self.read.to < time && !had.is_zero() && self.patience.is_zero() {
            log::info!("the subtitles are drawn in once they're read");
        }
    }

    /// Queue the cues that start by `time`, as far as they're read, but
    /// those over by then.
    fn queue_to(&mut self, time: f64) {
        let read_to = self.read.to;
        let cues = Arc::clone(&self.read.cues);
        // One queued while it showed, its end known now.
        if let Some(open) = self.open
            && let Some(cue) = cues
                .get(cues.partition_point(|cue| cue.start < open))
                .filter(|cue| cue.start == open)
        {
            self.open = None;
            self.queue.push(queued(cue, Some(cue.end)));
        }
        let from = cues.partition_point(|cue| cue.start < self.queued_to);
        let known = |cue: &&Cue| cue.start <= time && cue.start < read_to;
        for cue in cues[from..].iter().take_while(known) {
            if cue.end > time {
                self.queue.push(queued(cue, Some(cue.end)));
            }
        }
        self.queued_to = self.queued_to.max(time.next_up().min(read_to));
        if let Some(cue) = &self.read.showing
            && cue.start <= time
            && self.open != Some(cue.start)
        {
            self.open = Some(cue.start);
            self.queue.push(queued(cue, None));
        }
    }
}

/// `cue` as the queue takes it, ending at `end`, or at the next if none.
fn queued(cue: &Cue, end: Option<f64>) -> subtitles::Cue {
    let content = CueContent {
        texts: cue.texts.clone(),
        bitmaps: Vec::new(),
    };
    subtitles::Cue::new(cue.start, end, Some(Arc::new(content)))
}

#[cfg(test)]
#[path = "tests/text.rs"]
pub(crate) mod tests;
