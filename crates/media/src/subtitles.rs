//! The decoding of subtitle streams into the cues of the `subtitles` crate.
//!
//! A cue is a subtitle with its start time and end time. Text formats become
//! styled text. Bitmap formats (PGS, VobSub and DVB) become images, with a
//! position relative to the size of the picture.
//!
//! FFmpeg decodes most formats. The `subtitles` crate decodes the formats that
//! FFmpeg can read but not decode.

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

/// A decoder for one subtitle track.
pub struct SubtitleDecoder {
    /// The index of the track.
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
    /// Creates a decoder for a subtitle stream.
    ///
    /// - `parameters` and `time_base` are those of the stream.
    /// - `canvas` is the coded size of the video. Bitmaps are placed on it if
    ///   the stream does not state a size.
    /// - `encoding` is the text encoding by its iconv name. With `None`, the
    ///   encoding is detected.
    /// - `fonts` are the fonts of the file. The lines of an ASS or SSA track
    ///   use them after the fonts of its own script.
    /// - `palette` is the path of the IFO file of a DVD. It gives the colors
    ///   of the subtitles.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg cannot open a decoder for the stream.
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
                ..Self::predecoded(index)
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

    /// Adds the files of the fonts of the file, which [`Fonts::new`] returned.
    /// Only an ASS or SSA track keeps them.
    #[must_use]
    pub fn with_font_files(mut self, files: Vec<Vec<u8>>) -> Self {
        self.words = self.words.with_font_files(files);
        self
    }

    /// Returns the files of the fonts that the lines of an ASS or SSA track can
    /// use. Give them to a [`FontLoader`](subtitles::FontLoader) before a line
    /// is drawn.
    ///
    /// Returns `None` for other tracks. The decoder does not keep the files, so
    /// a second call returns none of them.
    pub fn take_font_files(&mut self) -> Option<Vec<Vec<u8>>> {
        self.words.take_font_files()
    }

    /// Shows only the forced events of a bitmap track if `alone` is `true`.
    /// With `false`, nothing changes. The index of a VobSub track can also
    /// request this.
    #[must_use]
    pub fn forced_alone(mut self, alone: bool) -> Self {
        self.vobsub.forced_only |= alone;
        self
    }

    /// Creates a decoder that decodes nothing, for a track whose cues are
    /// already decoded, for example from a TTML file.
    pub fn predecoded(index: usize) -> Self {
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

    /// Sets whether the file states the length of each line. If `given` is
    /// `true`, a line without a length shows nothing.
    #[must_use]
    pub fn with_durations(mut self, given: bool) -> Self {
        self.words = self.words.with_durations(given);
        self
    }

    /// Decodes the CEA-708 captions in the packets, and not the CEA-608
    /// captions. `wide` is whether the picture has the shape 16:9.
    #[must_use]
    pub fn cea708(mut self, wide: bool) -> Self {
        self.cea708 = Some(Cea708::new(wide));
        self
    }

    /// Shows only the paragraphs of this class of a SAMI file. A class is
    /// usually one language. With `None`, all paragraphs show.
    #[must_use]
    pub fn with_class(mut self, class: Option<String>) -> Self {
        self.words = self.words.with_class(class);
        self
    }

    /// Reads details of the track from the MP4 file at `path` that FFmpeg does
    /// not report. `id` is the id of the stream in FFmpeg.
    ///
    /// This only has an effect on a track that the `subtitles` crate decodes.
    #[must_use]
    pub fn in_file(mut self, path: &Path, id: i32) -> Self {
        self.demuxed = self
            .demuxed
            .map(|demuxed| demuxed.with_file_details(path, id));
        self
    }

    /// Clears the state of the decoder. Call this after a seek.
    pub fn reset(&mut self) {
        if let Some(decoder) = &mut self.decoder {
            decoder.flush();
        }
        if let Some(captions) = &mut self.cea708 {
            captions.clear();
        }
        self.showing = None;
    }

    /// Decodes `packet`, and calls `each` with each cue in it.
    ///
    /// The times of the cues are positions in the media. `offset` is the time
    /// in the file where the media starts, in seconds. A packet usually has
    /// one cue or none. A TTML packet in an MP4 file has one cue for each
    /// change of the text.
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
