//! Subtitles: text and bitmap subtitle streams decoded by FFmpeg into the
//! cues of the `subtitles` crate, which the block draws over the video.
//!
//! FFmpeg turns every text format (ASS, MicroDVD) into ASS dialogue
//! lines; an ASS or SSA track's header is its script, and the header it
//! writes for another sets out how its lines start, as a MicroDVD
//! track's default style has them. SubRip, WebVTT and SAMI are read as
//! they're written, their markup by the `subtitles` crate, as FFmpeg
//! strips some of SubRip's, drops WebVTT's classes and joins SAMI's
//! languages; WebVTT's settings, which place its box, are left beside its
//! words. Bitmap formats (PGS, VobSub, DVB) become images placed on the
//! picture as fractions of its size. WebVTT in MP4 and Matroska and TTML
//! in MP4, which FFmpeg demuxes but has no decoder for, and MP4 timed
//! text, whose decoder reads only some of it, are read by the crate from
//! their packets (`subtitles::demuxed`).

use std::path::Path;
use std::slice;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use ffmpeg::codec::subtitle::{self as rect, Rect};
use ffmpeg::format::context::Input;
use ffmpeg::{Packet, Rational, codec, media};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::SubtitleText;
use subtitles::ass::{self, Defaults, Script};
use subtitles::bitmap::{Image, fit, pgs, pixels, vobsub};
use subtitles::captions::Cea708;
use subtitles::demuxed::Demuxed;
use subtitles::sami::{self, Synced};
use subtitles::srt;
use subtitles::text::parse_plain;
use subtitles::webvtt::{self, CueBox, matroska};
use subtitles::{Bitmap, Cue, CueContent, Fonts};

const AV_TIME_BASE: f64 = 1_000_000.0;
/// The media types of attachments taken as fonts, as mpv takes them.
const FONT_TYPES: [&str; 9] = [
    "application/x-truetype-font",
    "application/vnd.ms-opentype",
    "application/x-font-ttf",
    "application/x-font",
    "application/font-sfnt",
    "font/collection",
    "font/otf",
    "font/sfnt",
    "font/ttf",
];
/// How the names of attachments taken as fonts whatever their type end.
const FONT_ENDINGS: [&str; 4] = [".ttf", ".ttc", ".otf", ".otc"];

/// A decoded `AVSubtitle`, freed when dropped.
struct Decoded(ffmpeg::Subtitle);

impl Drop for Decoded {
    fn drop(&mut self) {
        // SAFETY: frees what the decoder allocated for this subtitle (and
        // nothing if it allocated nothing); the struct is zeroed afterwards.
        unsafe { ffmpeg::ffi::avsubtitle_free(self.0.as_mut_ptr()) };
    }
}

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
    /// How an ASS or SSA track's lines are drawn.
    script: Option<Script>,
    /// How another text track's lines start, as its header says.
    defaults: Defaults,
    /// Whether its cues are given as they show, each till the next.
    till_next: bool,
    /// Whether its file gives each line its length, so one of no length
    /// shows nothing (`ffmpeg_safe::lengths_given`).
    lengths_given: bool,
    /// Whether its bitmaps' canvas is fitted to the picture's height.
    fitted: bool,
    /// What a VobSub track's index says of how its subpictures show; and
    /// whether a picture track's forced events show alone.
    vobsub: vobsub::Index,
    /// The part of each object a PGS track's latest composition shows.
    pgs: Option<pgs::Crops>,
    /// Its text, read in the encoding its file was found in, or looks to
    /// be in, where it isn't UTF-8.
    text: SubtitleText,
    /// Whether it's SubRip, read as its packets have it, into `line`.
    srt: bool,
    /// Whether it's WebVTT, read as its packets have it, looking as its
    /// file's STYLE blocks say and placed in its REGION blocks' regions
    /// (`header`).
    webvtt: bool,
    header: webvtt::Header,
    /// Its SYNCs' reader, if it's SAMI, read as its packets have it, into
    /// `line`: its paragraphs of `class` alone, if it's given one.
    sami: Option<sami::Reader>,
    class: Option<String>,
    line: String,
    /// Its CEA-708 captions, decoded here, as FFmpeg has no decoder of
    /// them, where it's theirs rather than CEA-608's; and what they show.
    cea708: Option<Cea708>,
    showing: Option<Arc<CueContent>>,
}

/// The subtitles of `parameters`, where FFmpeg demuxes them but can't
/// decode them: read by the `subtitles` crate.
pub fn demuxed_of(parameters: &codec::Parameters) -> Option<Demuxed> {
    Demuxed::of(
        parameters.id().name(),
        ffmpeg_safe::codec_tag(parameters),
        ffmpeg_safe::extradata(parameters),
    )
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
        let header = header(&decoder);
        let ass = matches!(parameters.id(), codec::Id::ASS | codec::Id::SSA);
        let (script, defaults) = match header.as_deref() {
            Some(header) if ass => (
                Some(Script::parse(header).with_fonts(fonts)),
                Defaults::default(),
            ),
            Some(header) => (None, Defaults::of(header)),
            None => (None, Defaults::default()),
        };
        Ok(Self {
            index,
            script,
            defaults,
            decoder: Some(decoder),
            demuxed: None,
            time_base: f64::from(time_base),
            canvas,
            till_next: ffmpeg_safe::shown_till_next(parameters.id()),
            lengths_given: false,
            fitted: ffmpeg_safe::fitted_to_height(parameters.id()),
            vobsub: vobsub_index(parameters),
            pgs: (parameters.id() == codec::Id::HDMV_PGS_SUBTITLE).then(pgs::Crops::default),
            text: SubtitleText::told(encoding),
            srt: parameters.id() == codec::Id::SUBRIP,
            webvtt: parameters.id() == codec::Id::WEBVTT,
            header: webvtt::Header::default(),
            sami: (parameters.id() == codec::Id::SAMI).then(sami::Reader::default),
            class: None,
            line: String::new(),
            cea708: None,
            showing: None,
        })
    }

    /// As it is, its pictures' forced events shown `alone`, if so, as well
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
            script: None,
            defaults: Defaults::default(),
            till_next: false,
            lengths_given: false,
            fitted: false,
            vobsub: vobsub::Index::default(),
            pgs: None,
            text: SubtitleText::told(None),
            srt: false,
            webvtt: false,
            header: webvtt::Header::default(),
            sami: None,
            class: None,
            line: String::new(),
            cea708: None,
            showing: None,
        }
    }

    /// As it is, each line of its file `given` its length, or not, so
    /// one of no length shows nothing where it is.
    #[must_use]
    pub fn lengths_given(mut self, given: bool) -> Self {
        self.lengths_given = given;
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
        self.class = class;
        self
    }

    /// A WebVTT track's cues looking and placed as `header` says, its
    /// file's STYLE and REGION blocks.
    #[must_use]
    pub fn styled(mut self, header: webvtt::Header) -> Self {
        self.header = header;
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
        let Some(demuxed) = &self.demuxed else {
            if let Some(cue) = self.cue(packet, offset) {
                each(cue);
            }
            return;
        };
        let (Some(pts), Some(data)) = (packet.pts(), packet.data()) else {
            return;
        };
        let start = pts as f64 * self.time_base;
        let end =
            (packet.duration() > 0).then(|| start + packet.duration() as f64 * self.time_base);
        let addition = ffmpeg_safe::block_addition(packet, matroska::ADDITION);
        demuxed.cues(
            data,
            addition,
            (start, end),
            self.time_base,
            |start, end, texts| {
                let content = CueContent {
                    texts,
                    ..CueContent::default()
                };
                let end = end.map(|end| end - offset);
                each(Cue::new(start - offset, end, Some(Arc::new(content))));
            },
        );
    }

    /// The cue a packet FFmpeg decodes gives, if any.
    fn cue(&mut self, packet: &Packet, offset: f64) -> Option<Cue> {
        if self.sami.is_some() {
            return self.sync(packet, offset);
        }
        if self.cea708.is_some() {
            return self.dtvcc(packet, offset);
        }
        if let (Some(crops), Some(data)) = (&mut self.pgs, packet.data()) {
            crops.read(data);
        }
        let mut subtitle = Decoded(ffmpeg::Subtitle::new());
        match self.decoder.as_mut()?.decode(packet, &mut subtitle.0) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(err) => {
                log::debug!("subtitle decode error: {err}");
                return None;
            }
        }
        let subtitle = &subtitle.0;
        let decoded = subtitle.pts().map(|pts| pts as f64 / AV_TIME_BASE);
        let sent = packet.pts().map(|pts| pts as f64 * self.time_base);
        // Cues shown till the next are timed by their packets, as mpv times
        // them all: FFmpeg gives them the time the one before changed.
        let base = if self.till_next {
            sent.or(decoded)
        } else {
            decoded.or(sent)
        }? - offset;
        let start = base + f64::from(subtitle.start()) / 1000.0;
        let end = match subtitle.end() {
            u32::MAX if self.till_next => None,
            // A line of no length (FFmpeg ends a text line of any), where
            // its file gives each its length.
            0 if self.lengths_given => return None,
            0 | u32::MAX => {
                (packet.duration() > 0).then(|| base + packet.duration() as f64 * self.time_base)
            }
            end => Some(base + f64::from(end) / 1000.0),
        };

        let mut content = CueContent::default();
        for (at, rect) in subtitle.rects().enumerate() {
            match rect {
                Rect::Ass(_) if self.srt => {
                    self.line.clear();
                    let at = ffmpeg_safe::subtitle_position(packet);
                    srt::to_ass(&self.text.packet(packet), at, &mut self.line);
                    content.texts.extend(ass::parse(&self.line, None));
                }
                Rect::Ass(_) if self.webvtt => {
                    let id = ffmpeg_safe::cue_identifier(packet);
                    let source = self.text.packet(packet);
                    content
                        .texts
                        .extend(webvtt::parse(&source, &self.header.sheet, id.as_deref()));
                }
                Rect::Ass(rect) => {
                    let event = self.text.ass(&rect);
                    let script = self.script.as_ref();
                    content
                        .texts
                        .extend(ass::parse_event(&event, script, &self.defaults));
                }
                Rect::Text(text) => content.texts.extend(parse_plain(&self.text.plain(&text))),
                Rect::Bitmap(bitmap) => content.bitmaps.extend(self.bitmap(&bitmap, at)),
                Rect::None(_) => {}
            }
        }
        if let Some(cue_box) = ffmpeg_safe::cue_settings(packet)
            .and_then(|settings| CueBox::of_in(&settings, &self.header.regions))
        {
            for text in &mut content.texts {
                text.cue_box = Some(cue_box);
            }
        }
        Some(Cue::new(
            start,
            end.filter(|end| *end > start),
            (!content.is_empty()).then(|| Arc::new(content)),
        ))
    }

    /// The cue a packet of a picture's pairs shows from that picture till
    /// the next, if their DTVCC packets change what shows.
    fn dtvcc(&mut self, packet: &Packet, offset: f64) -> Option<Cue> {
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
        let start = packet.pts()? as f64 * self.time_base - offset;
        self.showing = (!texts.is_empty()).then(|| {
            Arc::new(CueContent {
                texts,
                ..CueContent::default()
            })
        });
        Some(Cue::new(start, None, self.showing.clone()))
    }

    /// A SAMI packet's cue, shown till the next of its class: FFmpeg's
    /// decoder joins every class's paragraphs, ends each SYNC at the next
    /// whatever its class, and turns away one any of which clears. None
    /// for a SYNC with nothing of its class.
    fn sync(&mut self, packet: &Packet, offset: f64) -> Option<Cue> {
        let start = packet.pts()? as f64 * self.time_base - offset;
        let reader = self.sami.as_mut()?;
        self.line.clear();
        let source = self.text.packet(packet);
        let text = match reader.to_ass(&source, self.class.as_deref(), &mut self.line) {
            Synced::Passes => return None,
            Synced::Clears => None,
            Synced::Shows => ass::parse(&self.line, None),
        };
        let content = text.map(|text| {
            Arc::new(CueContent {
                texts: vec![text],
                ..CueContent::default()
            })
        });
        Some(Cue::new(start, None, content))
    }

    /// The size bitmaps are placed on: the stream's own, else the video's.
    fn canvas(&self) -> Option<(u32, u32)> {
        let Some(decoder) = &self.decoder else {
            return self.canvas;
        };
        // SAFETY: the decoder's context is valid while it is. Read through
        // the pointer, never a reference: it holds the file's numbers, which
        // its Rust enums may have no variant for.
        let (width, height) = unsafe {
            let raw = decoder.as_ptr();
            ((*raw).width, (*raw).height)
        };
        if width > 0 && height > 0 {
            Some((width as u32, height as u32))
        } else {
            self.canvas
        }
    }

    /// A subtitle's `at`th rect, its picture placed on its canvas: of a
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

/// The fonts `input`'s attachments hold, as mpv takes them: those of a
/// font's media type, or named as fonts are.
pub fn attached_fonts(input: &Input) -> Vec<Vec<u8>> {
    input
        .streams()
        .filter(|stream| {
            let metadata = stream.metadata();
            let tag = |key| ffmpeg_safe::tag(&metadata, key);
            stream.parameters().medium() == media::Type::Attachment
                && (tag(c"mimetype").is_some_and(|kind| FONT_TYPES.contains(&kind.as_str()))
                    || tag(c"filename").is_some_and(|name| {
                        FONT_ENDINGS.iter().any(|ending| {
                            name.len() > ending.len()
                                && name
                                    .get(name.len() - ending.len()..)
                                    .is_some_and(|end| end.eq_ignore_ascii_case(ending))
                        })
                    }))
        })
        .map(|stream| ffmpeg_safe::extradata(&stream.parameters()).to_vec())
        .filter(|font| !font.is_empty())
        .collect()
}

/// What a VobSub track's index, its header, says of how it shows; nothing
/// for other tracks.
fn vobsub_index(parameters: &codec::Parameters) -> vobsub::Index {
    if parameters.id() != codec::Id::DVD_SUBTITLE {
        return vobsub::Index::default();
    }
    vobsub::Index::of(ffmpeg_safe::extradata(parameters))
}

/// A text track's header: an ASS or SSA track's own, or the one FFmpeg
/// writes for another.
fn header(decoder: &ffmpeg::decoder::Subtitle) -> Option<String> {
    // SAFETY: the decoder's context is valid while it is, and its header,
    // when it has one, `subtitle_header_size` bytes.
    let header = unsafe {
        let raw = decoder.as_ptr();
        let (data, size) = ((*raw).subtitle_header, (*raw).subtitle_header_size);
        if data.is_null() || size <= 0 {
            return None;
        }
        String::from_utf8_lossy(slice::from_raw_parts(data, size as usize)).into_owned()
    };
    Some(header)
}

#[cfg(test)]
#[path = "tests/subtitles.rs"]
pub(crate) mod tests;
