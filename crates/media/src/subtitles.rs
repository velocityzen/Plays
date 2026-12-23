//! Subtitles: text and bitmap subtitle streams decoded by FFmpeg into the
//! cues of the `subtitles` crate, which the block draws over the video.
//!
//! Text is read as a cast reads it (`decoders::subtitles`); a WebVTT file
//! is read whole by the crate, as FFmpeg splits its cues only at blank
//! lines (`external`). Bitmap formats (PGS, VobSub, DVB) become images
//! placed on the picture as fractions of its size.

use std::path::Path;
use std::slice;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use decoders::subtitles::{End, Timeline, Words, demuxed_cues, demuxed_of};
use ffmpeg::codec::subtitle as rect;
use ffmpeg::{Packet, Rational, codec};
use ffmpeg_next as ffmpeg;
use subtitles::bitmap::{Image, fit, pgs, pixels, vobsub};
use subtitles::captions::Cea708;
use subtitles::demuxed::Demuxed;
use subtitles::{Bitmap, Cue, CueContent, Fonts};

pub struct SubtitleDecoder {
    pub index: usize,
    /// FFmpeg's decoder of it, unless its cues are given decoded or it's
    /// read by the crate (`demuxed`).
    decoder: Option<ffmpeg::decoder::Subtitle>,
    demuxed: Option<Demuxed>,
    time_base: f64,
    /// The video's coded size: what bitmaps are placed on when the stream
    /// doesn't say, and on SD video the shape a PGS canvas fits to.
    canvas: Option<(u32, u32)>,
    /// How its text is read.
    words: Words,
    /// Whether its bitmaps' canvas is fitted to the picture's height.
    fitted: bool,
    /// What a VobSub track's index says of how its subpictures show; and
    /// whether a bitmap track's forced events show alone.
    vobsub: vobsub::Index,
    /// The part of each object a PGS track's latest composition shows.
    pgs: Option<pgs::Crops>,
    /// Its CEA-708 captions, decoded here, as FFmpeg has no decoder of
    /// them, where it's theirs rather than CEA-608's; and what they show.
    cea708: Option<Cea708>,
    showing: Option<Arc<CueContent>>,
}

impl SubtitleDecoder {
    /// A decoder for a subtitle stream. Text in another `encoding` than
    /// UTF-8 (an iconv name) is converted, where FFmpeg can; told none, it's
    /// read in the encoding it looks to be in. An ASS or SSA
    /// track's lines are drawn with the fonts its script brings, then
    /// `fonts`, its file's. A DVD's subpictures are drawn in the palette
    /// of the IFO at `palette`, where one's given.
    pub fn new(
        index: usize,
        parameters: &codec::Parameters,
        time_base: Rational,
        canvas: Option<(u32, u32)>,
        encoding: Option<&str>,
        fonts: Option<Arc<Fonts>>,
        palette: Option<&Path>,
    ) -> Result<Self> {
        if let Some(demuxed) = demuxed_of(parameters) {
            return Ok(Self {
                demuxed: Some(demuxed),
                time_base: f64::from(time_base),
                ..Self::given(index)
            });
        }
        let decoder = ffmpeg_safe::subtitle_decoder(parameters, time_base, encoding, palette)
            .context("opening the subtitle decoder")?;
        Ok(Self {
            index,
            words: Words::of_track(parameters.id(), &decoder, encoding, fonts),
            decoder: Some(decoder),
            demuxed: None,
            time_base: f64::from(time_base),
            canvas,
            fitted: ffmpeg_safe::fitted_to_height(parameters.id()),
            vobsub: vobsub_index(parameters),
            pgs: (parameters.id() == codec::Id::HDMV_PGS_SUBTITLE).then(pgs::Crops::default),
            cea708: None,
            showing: None,
        })
    }

    /// As it is, its bitmaps' forced events shown `alone`, if so, as well
    /// as where its VobSub index says they are.
    #[must_use]
    pub fn forced_alone(mut self, alone: bool) -> Self {
        self.vobsub.forced_only |= alone;
        self
    }

    /// A decoder for a track read whole, whose cues are given decoded (a
    /// TTML file's), with nothing to decode itself.
    pub fn given(index: usize) -> Self {
        Self {
            index,
            decoder: None,
            demuxed: None,
            time_base: 1.0,
            canvas: None,
            words: Words::none(),
            fitted: false,
            vobsub: vobsub::Index::default(),
            pgs: None,
            cea708: None,
            showing: None,
        }
    }

    /// As it is, each line of its file `given` its length, or not, so
    /// one of no length shows nothing where it is.
    #[must_use]
    pub fn lengths_given(mut self, given: bool) -> Self {
        self.words = self.words.lengths_given(given);
        self
    }

    /// Decoding the DTVCC packets of a picture's pairs, CEA-708's
    /// captions, on a picture `wide` (16:9) or not, rather than CEA-608's.
    #[must_use]
    pub fn cea708(mut self, wide: bool) -> Self {
        self.cea708 = Some(Cea708::new(wide));
        self
    }

    /// Showing a SAMI file's paragraphs of `class` alone, if it's given
    /// one, rather than all of them.
    #[must_use]
    pub fn showing(mut self, class: Option<String>) -> Self {
        self.words = self.words.showing(class);
        self
    }

    /// As it is, read as its stream of ID `id` (FFmpeg's) in the file at
    /// `path` is, where the file's movie says more of it than FFmpeg gives
    /// (`Demuxed::in_file`).
    #[must_use]
    pub fn in_file(mut self, path: &Path, id: i32) -> Self {
        self.demuxed = self.demuxed.map(|demuxed| demuxed.in_file(path, id));
        self
    }

    pub fn reset(&mut self) {
        if let Some(decoder) = &mut self.decoder {
            decoder.flush();
        }
        if let Some(captions) = &mut self.cea708 {
            captions.clear();
        }
        self.showing = None;
    }

    /// Decode a packet into the cues it gives, timed on the media's
    /// timeline (which starts at `offset` in the file's timestamps), to
    /// `each`: one, if any, but a TTML sample's in MP4, one each time what
    /// it shows changes.
    pub fn decode(&mut self, packet: &Packet, offset: f64, mut each: impl FnMut(Cue)) {
        let at = Timeline {
            time_base: self.time_base,
            offset,
        };
        let Some(demuxed) = &self.demuxed else {
            if let Some(cue) = self.cue(packet, at) {
                each(cue);
            }
            return;
        };
        demuxed_cues(demuxed, packet, at, |start, end, texts| {
            let content = CueContent {
                texts,
                ..CueContent::default()
            };
            each(Cue::new(start, end, Some(Arc::new(content))));
        });
    }

    /// The cue a packet FFmpeg decodes gives, if any.
    fn cue(&mut self, packet: &Packet, at: Timeline) -> Option<Cue> {
        if self.cea708.is_some() {
            return self.dtvcc(packet, at);
        }
        if let (Some(crops), Some(data)) = (&mut self.pgs, packet.data()) {
            crops.read(data);
        }
        let shown = self.words.read(self.decoder.as_mut()?, packet, at)?;
        let bitmaps = shown.decoded.bitmaps();
        let content = CueContent {
            texts: shown.texts,
            bitmaps: bitmaps
                .filter_map(|(at, bitmap)| self.bitmap(&bitmap, at))
                .collect(),
        };
        let end = match shown.end {
            End::At(end) => Some(end),
            End::Next | End::Unknown => None,
        };
        Some(Cue::new(
            shown.start,
            end,
            (!content.is_empty()).then(|| Arc::new(content)),
        ))
    }

    /// The cue a packet of a picture's pairs shows from that picture till
    /// the next, if their DTVCC packets change what shows.
    fn dtvcc(&mut self, packet: &Packet, at: Timeline) -> Option<Cue> {
        let captions = self.cea708.as_mut()?;
        if !captions.read(packet.data()?) {
            return None;
        }
        let mut texts = Vec::new();
        captions.shown(&mut texts);
        let same = match &self.showing {
            Some(showing) => showing.texts == texts,
            None => texts.is_empty(),
        };
        if same {
            return None;
        }
        let start = packet.pts()? as f64 * at.time_base - at.offset;
        self.showing = (!texts.is_empty()).then(|| {
            Arc::new(CueContent {
                texts,
                ..CueContent::default()
            })
        });
        Some(Cue::new(start, None, self.showing.clone()))
    }

    /// The size bitmaps are placed on: the stream's own, else the video's.
    fn canvas(&self) -> Option<(u32, u32)> {
        let own = self.decoder.as_ref().and_then(decoders::subtitles::canvas);
        own.or(self.canvas)
    }

    /// A subtitle's `at`th rect, its image placed on its canvas: of a
    /// PGS object, the part its composition shows.
    fn bitmap(&self, bitmap: &rect::Bitmap, at: usize) -> Option<Bitmap> {
        let (canvas_width, canvas_height) = self.canvas()?;
        // SAFETY: the rect belongs to the subtitle being read. Its `data[0]`
        // holds `h` rows of `w` palette indices, `linesize[0]` bytes apart,
        // and `data[1]` its `nb_colors` palette entries.
        let (pixels, width, height, x, y) = unsafe {
            let raw = &*bitmap.as_ptr();
            if !self
                .vobsub
                .shows(raw.flags & ffmpeg::ffi::AV_SUBTITLE_FLAG_FORCED != 0)
            {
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
            let indices = slice::from_raw_parts(raw.data[0], stride * (height - 1) + width);
            let crop = self.pgs.and_then(|crops| crops.of(at));
            let (indices, (width, height)) = pgs::cropped(indices, stride, (width, height), crop)?;
            let palette = slice::from_raw_parts(
                raw.data[1].cast::<u32>(),
                raw.nb_colors.clamp(0, 256) as usize,
            );
            let palette = self.vobsub.palette(palette);
            let pixels = pixels(indices, stride, (width, height), palette)?;
            let (x, y) = self.vobsub.place((raw.x, raw.y));
            (pixels, width as u32, height as u32, x, y)
        };
        let (cw, ch) = (canvas_width as f32, canvas_height as f32);
        let bitmap = Bitmap {
            image: Image::from_bgra(width, height, pixels)?,
            rect: [
                x as f32 / cw,
                y as f32 / ch,
                width as f32 / cw,
                height as f32 / ch,
            ],
            fitted: self.fitted.then_some(cw / ch),
        };
        // On SD video, a PGS canvas's pixels are the video's, as decoded:
        // placed on its shape now, it's stretched with the picture.
        Some(match self.canvas.and_then(fit::sd_shape) {
            Some(shape) => Bitmap {
                rect: bitmap.rect_on(shape),
                fitted: None,
                ..bitmap
            },
            None => bitmap,
        })
    }
}

/// What a VobSub track's index, its header, says of how it shows; nothing
/// for other tracks.
fn vobsub_index(parameters: &codec::Parameters) -> vobsub::Index {
    if parameters.id() != codec::Id::DVD_SUBTITLE {
        return vobsub::Index::default();
    }
    vobsub::Index::of(ffmpeg_safe::extradata(parameters))
}

#[cfg(test)]
#[path = "tests/subtitles.rs"]
pub mod tests;
