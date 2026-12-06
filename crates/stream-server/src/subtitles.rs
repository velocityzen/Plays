//! Subtitles for a cast: every cue of a text track in the media, of a
//! subtitle file (TTML's read whole, as FFmpeg can't, and WebVTT's, as
//! it reads them only in part), or of the CEA-608 or CEA-708 captions a
//! video stream's packets carry, read once through the `subtitles` crate
//! as the player reads them, on a thread of their own (`Reading`), and
//! written as WebVTT (for HLS and Chromecast) or SRT (for DLNA TVs), or
//! kept as a script draws them, with its file's fonts, to be drawn into
//! the video (see `text`). Bitmap subtitles (PGS, DVD) have no text: they
//! go drawn into the video, where it is re-encoded (see `overlay`).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ffmpeg::codec::subtitle::Rect;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{CaptionPacket, SubtitleText};
use network::lock;
use subtitles::ass::{self, Defaults, Script};
use subtitles::captions::{Captions, Cea708, Kind, Ordered, Video};
use subtitles::demuxed::Demuxed;
use subtitles::sami::{self, Synced};
use subtitles::srt;
use subtitles::text::parse_plain;
use subtitles::ttml;
use subtitles::webvtt::{self, CueBox, Sheet, matroska};
use subtitles::{Fonts, Text};

use crate::Error;
use crate::media::{self, Source};
use crate::segments::set_discard;
use crate::sync;

/// A cue's end when its track doesn't say, in seconds after its start.
const UNKNOWN_LENGTH: f64 = 4.0;
/// How long what needs a cast's subtitles waits for them to be read.
const WAIT: Duration = Duration::from_secs(60);

/// Where a cast's subtitles come from.
#[derive(Clone, PartialEq, Debug)]
pub enum SubtitleSource {
    /// A subtitle track of the cast's own media, by stream index: text
    /// ones are served beside the media, bitmap ones drawn into its video
    /// where that is re-encoded.
    Track(usize),
    /// A bitmap subtitle track of the cast's own media, by stream index,
    /// its forced events alone: drawn into its video where that is
    /// re-encoded.
    Forced(usize),
    /// A subtitle stream of a file (SRT, ASS, WebVTT and the like), by
    /// its index there, with its text's encoding by iconv name when it is
    /// neither UTF-8 nor UTF-16, and the class of a SAMI file's paragraphs
    /// to show, where it's one language of several.
    File {
        path: PathBuf,
        stream: usize,
        encoding: Option<String>,
        class: Option<String>,
    },
    /// A bitmap subtitle stream of a file (PGS's `.sup`, a VobSub index),
    /// by its index there, its `forced` events alone or all of them: drawn
    /// into the video where that is re-encoded, timed from the media's
    /// start.
    Bitmaps {
        path: PathBuf,
        stream: usize,
        forced: bool,
    },
    /// The captions of a kind the packets of a video stream of the cast's
    /// own media carry, by its index: served beside the media as text.
    Captions(usize, Kind),
}

impl SubtitleSource {
    /// The media's stream it is, if it's one of the media's.
    pub(crate) fn track(&self) -> Option<usize> {
        match self {
            Self::Track(index) | Self::Forced(index) => Some(*index),
            Self::File { .. } | Self::Bitmaps { .. } | Self::Captions(..) => None,
        }
    }
}

/// A cue, timed from the start of the media: the words of each part of
/// what was decoded, and where they go.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Cue {
    pub start: f64,
    pub end: f64,
    pub texts: Vec<Text>,
}

/// Every cue of a cast's subtitles, read on a thread of their own.
pub(crate) struct Reading {
    cues: Mutex<Option<Result<Arc<Vec<Cue>>, String>>>,
    ready: Condvar,
}

impl Reading {
    /// Read every cue of `subtitles`, for media from `source`, till
    /// `stop`; as a script draws them, if they're `drawn`.
    pub fn start(
        subtitles: SubtitleSource,
        source: Source,
        stop: Arc<AtomicBool>,
        drawn: bool,
    ) -> Arc<Self> {
        Self::read_by(move || read(&subtitles, &source, stop, drawn))
    }

    /// The cues `read` reads, on a thread of their own.
    pub(crate) fn read_by(
        read: impl FnOnce() -> Result<Vec<Cue>, Error> + Send + 'static,
    ) -> Arc<Self> {
        let reading = Arc::new(Self {
            cues: Mutex::default(),
            ready: Condvar::new(),
        });
        let spawned = thread::Builder::new()
            .name("stream-server subtitles".into())
            .spawn({
                let reading = Arc::clone(&reading);
                move || {
                    let read = sync::unwound("reading the subtitles", read)
                        .map(Arc::new)
                        .map_err(|err| err.to_string());
                    if let Err(err) = &read {
                        log::warn!("can't read the subtitles: {err}");
                    }
                    *lock(&reading.cues) = Some(read);
                    reading.ready.notify_all();
                }
            });
        if let Err(err) = spawned {
            *lock(&reading.cues) = Some(Err(err.to_string()));
        }
        reading
    }

    /// The cues, once they're read, waited for a while at the most.
    pub fn cues(&self) -> Result<Arc<Vec<Cue>>, String> {
        self.cues_within(WAIT)
            .unwrap_or_else(|| Err("reading the subtitles took too long".into()))
    }

    /// The cues, or why they couldn't be read, if that's known within
    /// `wait`.
    pub fn cues_within(&self, wait: Duration) -> Option<Result<Arc<Vec<Cue>>, String>> {
        let deadline = Instant::now() + wait;
        let mut cues = lock(&self.cues);
        loop {
            if let Some(result) = &*cues {
                return Some(result.clone());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            cues = sync::wait_timeout(&self.ready, cues, left);
        }
    }
}

/// Read every cue of `subtitles`, for media from `source`: as a script
/// draws them, with the fonts its file brings, if they're `drawn`, else
/// as a cast writes them (`cast`).
pub(crate) fn read(
    subtitles: &SubtitleSource,
    source: &Source,
    stop: Arc<AtomicBool>,
    drawn: bool,
) -> Result<Vec<Cue>, Error> {
    if let SubtitleSource::File { path, .. } = subtitles
        && ttml::is_named(path)
    {
        return read_ttml(path);
    }
    // An embedded track is timed from the start of the media it is in; a
    // file from zero, where the media starts too.
    let (mut input, offset, (index, file), encoding, class) = match subtitles {
        SubtitleSource::Track(index) => {
            let (input, offset) = ahead(source, stop)?;
            let file = match source {
                Source::File(path) => Some(path.as_path()),
                Source::Stream { .. } => None,
            };
            (input, offset, (*index, file), None, None)
        }
        SubtitleSource::File {
            path,
            stream,
            encoding,
            class,
        } => (
            ffmpeg_safe::input_file(path)
                .map_err(|err| Error::Source(format!("can't open {}: {err}", path.display())))?,
            0.0,
            (*stream, Some(path.as_path())),
            encoding.as_deref(),
            class.as_deref(),
        ),
        SubtitleSource::Captions(video, kind) => return captions((*video, *kind), source, stop),
        SubtitleSource::Bitmaps { .. } | SubtitleSource::Forced(_) => {
            return Err(Error::Unsupported(
                "bitmap subtitles have no text to serve".into(),
            ));
        }
    };
    let (parameters, time_base, id) = {
        let stream = input
            .stream(index)
            .ok_or_else(|| Error::Unsupported(format!("there is no stream {index}")))?;
        if !ffmpeg_safe::is_subtitles(&stream.parameters()) {
            return Err(Error::Unsupported(format!(
                "stream {index} isn't subtitles"
            )));
        }
        (stream.parameters(), stream.time_base(), stream.id())
    };
    if let SubtitleSource::File { path, .. } = subtitles
        && input.format().name() == "webvtt"
    {
        drop(input);
        return read_webvtt(path, encoding);
    }
    if let Some(demuxed) = demuxed_of(&parameters) {
        // Where its file's movie says more of it than FFmpeg gives.
        let demuxed = match file {
            Some(path) => demuxed.in_file(path, id),
            None => demuxed,
        };
        return Ok(read_demuxed(
            &mut input,
            (index, f64::from(time_base)),
            &demuxed,
            offset,
        ));
    }
    let mut decoder = ffmpeg_safe::subtitle_decoder(&parameters, time_base, encoding, None)
        .map_err(|err| Error::Source(format!("can't read the subtitles: {err}")))?;
    set_discard(&mut input, Some(index));

    let time_base = f64::from(time_base);
    let mut words = Words::of_track(parameters.id(), &decoder, encoding, class);
    if let SubtitleSource::File { .. } = subtitles {
        words.lengths_given = ffmpeg_safe::lengths_given(input.format().name(), parameters.id());
    }
    if drawn {
        words.drawn = true;
        let fonts = Fonts::new(ffmpeg_safe::attached_fonts(&input), None);
        words.script = words.script.map(|script| script.with_fonts(fonts));
    }
    let mut gathered = Gathered::default();
    for (stream, packet) in input.packets() {
        if stream.index() != index {
            continue;
        }
        if let Some(given) = words.cue(&mut decoder, &packet, (time_base, offset)) {
            gathered.take(given);
        }
    }
    Ok(gathered.cues())
}

/// The subtitles of `parameters`, where FFmpeg demuxes them but can't
/// decode them: read by the `subtitles` crate.
pub(crate) fn demuxed_of(parameters: &ffmpeg::codec::Parameters) -> Option<Demuxed> {
    Demuxed::of(
        parameters.id().name(),
        ffmpeg_safe::codec_tag(parameters),
        ffmpeg_safe::extradata(parameters),
    )
}

/// Every cue of stream `index` of `input`, its packets `time_base` apart,
/// which FFmpeg demuxes but can't decode: read by the `subtitles` crate,
/// timed on the media's timeline, which starts at `offset`.
fn read_demuxed(
    input: &mut Input,
    (index, time_base): (usize, f64),
    demuxed: &Demuxed,
    offset: f64,
) -> Vec<Cue> {
    set_discard(input, Some(index));
    let mut gathered = Gathered::default();
    for (stream, packet) in input.packets() {
        let (Some(pts), Some(data)) = (packet.pts(), packet.data()) else {
            continue;
        };
        if stream.index() != index {
            continue;
        }
        let start = pts as f64 * time_base;
        let end = (packet.duration() > 0).then(|| start + packet.duration() as f64 * time_base);
        let addition = ffmpeg_safe::block_addition(&packet, matroska::ADDITION);
        demuxed.cues(
            data,
            addition,
            (start, end),
            time_base,
            |start, end, texts| {
                gathered.take((start - offset, end.map(|end| end - offset), texts));
            },
        );
    }
    gathered.cues()
}

/// Every cue of the TTML file at `path`, which FFmpeg can't read: read
/// whole by the `subtitles` crate, timed from zero.
fn read_ttml(path: &Path) -> Result<Vec<Cue>, Error> {
    let bytes = std::fs::read(path)
        .map_err(|err| Error::Source(format!("can't read {}: {err}", path.display())))?;
    let document = ttml::Document::read(&bytes)
        .ok_or_else(|| Error::Unsupported(format!("{} isn't TTML", path.display())))?;
    let mut gathered = Gathered::default();
    for shown in document.cues {
        gathered.take((shown.start, shown.end, shown.texts));
    }
    Ok(gathered.cues())
}

/// Every cue of the WebVTT file at `path`, read whole by the `subtitles`
/// crate, as FFmpeg ends its blocks only at blank lines, so a cue with
/// none before it is lost, and drops its STYLE and REGION blocks: timed
/// from zero, its text in `encoding` where it isn't UTF-8 and has no byte
/// order mark.
fn read_webvtt(path: &Path, encoding: Option<&str>) -> Result<Vec<Cue>, Error> {
    let bytes = std::fs::read(path)
        .map_err(|err| Error::Source(format!("can't read {}: {err}", path.display())))?;
    let text = SubtitleText::told(encoding).file(&bytes);
    let file = webvtt::File::read(&text)
        .ok_or_else(|| Error::Unsupported(format!("{} isn't WebVTT", path.display())))?;
    let mut gathered = Gathered::default();
    for shown in file.cues {
        gathered.take((shown.start, Some(shown.end), vec![shown.text]));
    }
    Ok(gathered.cues())
}

/// The media, opened to read a stream of its own ahead, and where it
/// starts in its timestamps, in seconds.
fn ahead(source: &Source, stop: Arc<AtomicBool>) -> Result<(Input, f64), Error> {
    if source.is_live() {
        return Err(Error::Unsupported(
            "a live stream's subtitle track can't be read ahead".into(),
        ));
    }
    let input = media::open(source, stop)?;
    // SAFETY: the context is open while `input` is.
    let start = unsafe { (*input.as_ptr()).start_time };
    let start = if start == ffmpeg::ffi::AV_NOPTS_VALUE {
        0.0
    } else {
        start as f64 / f64::from(ffmpeg::ffi::AV_TIME_BASE)
    };
    Ok((input, start))
}

/// Every cue of the captions of `kind` the packets of the media's `video`
/// stream carry, given in the order its pictures show, as FFmpeg's
/// decoders give them: CEA-608's decoded by FFmpeg, CEA-708's by the
/// `subtitles` crate, as the player decodes them.
fn captions(
    (video, kind): (usize, Kind),
    source: &Source,
    stop: Arc<AtomicBool>,
) -> Result<Vec<Cue>, Error> {
    let (mut input, offset) = ahead(source, stop)?;
    let (parameters, time_base, shape) = {
        let stream = input
            .stream(video)
            .ok_or_else(|| Error::Unsupported(format!("there is no stream {video}")))?;
        let parameters = stream.parameters();
        let shape = ffmpeg_safe::container_aspect(&stream)
            .or_else(|| ffmpeg_safe::coded_aspect(&parameters))
            .map_or(1.0, f64::from);
        (parameters, stream.time_base(), shape)
    };
    let carrier = Video::named(parameters.id().name())
        .ok_or_else(|| Error::Unsupported(format!("stream {video} carries no captions")))?;
    let reader = Captions::new(carrier, ffmpeg_safe::extradata(&parameters));
    set_discard(&mut input, Some(video));

    let mut gathered = Gathered::default();
    match kind {
        Kind::Cea608 => {
            let mut decoder = ffmpeg_safe::subtitle_decoder(
                &ffmpeg_safe::caption_parameters(),
                time_base,
                None,
                None,
            )
            .map_err(|err| Error::Source(format!("can't read the captions: {err}")))?;
            let mut words = Words::of_track(ffmpeg::codec::Id::EIA_608, &decoder, None, None);
            let (mut made, mut kept) = (CaptionPacket::default(), Vec::new());
            let time_base = f64::from(time_base);
            pictures(&mut input, (video, reader), |pts, pairs| {
                kept.clear();
                kind.keep(pairs, &mut kept);
                let packet = made.of(&kept, pts);
                if let Some(given) = words.cue(&mut decoder, packet, (time_base, offset)) {
                    gathered.take(given);
                }
            });
        }
        Kind::Cea708 => {
            let wide = ffmpeg_safe::coded_size(&parameters)
                .is_none_or(|size| Cea708::is_wide(size, shape));
            let (mut captions, mut texts) = (Cea708::new(wide), Vec::new());
            let time_base = f64::from(time_base);
            pictures(&mut input, (video, reader), |pts, pairs| {
                if !captions.read(pairs) {
                    return;
                }
                captions.shown(&mut texts);
                // Shown till what shows changes.
                let same = gathered
                    .showing
                    .as_ref()
                    .map_or(texts.is_empty(), |cue| cue.texts == texts);
                if !same {
                    let start = pts as f64 * time_base - offset;
                    gathered.take((start, None, std::mem::take(&mut texts)));
                }
            });
        }
    }
    Ok(gathered.cues())
}

/// Each of the media's `video` pictures' pairs, as `reader` reads them
/// from its packets, given in the order the pictures show, with when.
fn pictures(
    input: &mut Input,
    (video, mut reader): (usize, Captions),
    mut give: impl FnMut(i64, &[u8]),
) {
    let mut ordered = Ordered::default();
    let mut pairs = Vec::new();
    for (stream, packet) in input.packets() {
        if stream.index() != video {
            continue;
        }
        pairs.clear();
        reader.read(packet.data().unwrap_or_default(), &mut pairs);
        ordered.push((packet.pts(), packet.dts()), &pairs, &mut give);
    }
    ordered.finish(&mut give);
}

/// A track's cues, gathered as its packets give them.
#[derive(Default)]
struct Gathered {
    cues: Vec<Cue>,
    /// The cue shown till the next, while it shows.
    showing: Option<Cue>,
}

impl Gathered {
    /// Take the cue a packet gives, which ends the one showing till it.
    fn take(&mut self, (start, end, texts): Given) {
        if let Some(shown) = self.showing.take()
            && start > shown.start
        {
            self.cues.push(Cue {
                end: start,
                ..shown
            });
        }
        if texts.is_empty() {
            return;
        }
        let cue = |end| Cue { start, end, texts };
        match end {
            // Till the next, or for as long as cues of unknown length show.
            None => self.showing = Some(cue(start + UNKNOWN_LENGTH)),
            Some(end) if end > start => self.cues.push(cue(end)),
            Some(_) => {}
        }
    }

    /// Every cue, in the order they start.
    fn cues(mut self) -> Vec<Cue> {
        self.cues.extend(self.showing);
        self.cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.cues
    }
}

/// When a decoded `subtitle` of `packet` starts and ends, on the media's
/// timeline, which starts at `offset` in its timestamps, `time_base` apart;
/// no end for one shown `till_next`, and as it starts for a line of no
/// length where its file's lines are each given theirs (`lengths_given`).
fn times(
    subtitle: &ffmpeg::Subtitle,
    packet: &ffmpeg::Packet,
    (time_base, offset): (f64, f64),
    (till_next, lengths_given): (bool, bool),
) -> Option<(f64, Option<f64>)> {
    let decoded = subtitle
        .pts()
        .map(|pts| pts as f64 / f64::from(ffmpeg::ffi::AV_TIME_BASE));
    let sent = packet.pts().map(|pts| pts as f64 * time_base);
    // Cues shown till the next are timed by their packets, as Plays times
    // them.
    let base = if till_next {
        sent.or(decoded)
    } else {
        decoded.or(sent)
    }? - offset;
    let start = base + f64::from(subtitle.start()) / 1000.0;
    let end = match subtitle.end() {
        u32::MAX if till_next => None,
        // A line of no length (FFmpeg ends a text line of any).
        0 if lengths_given => Some(start),
        0 | u32::MAX if packet.duration() > 0 => Some(base + packet.duration() as f64 * time_base),
        0 | u32::MAX => Some(start + UNKNOWN_LENGTH),
        end => Some(base + f64::from(end) / 1000.0),
    };
    Some((start, end))
}

/// A cue a packet gives: when it starts, and ends unless it's shown till
/// the next, and its words, none where it clears what showed.
type Given = (f64, Option<f64>, Vec<Text>);

/// How a track's words are read: as the player reads them.
struct Words<'a> {
    /// Its text, in the encoding its file was found in, or looks to be in.
    text: SubtitleText,
    /// How an ASS or SSA track's script places its lines.
    script: Option<Script>,
    /// How another track's lines start, as its header says.
    defaults: Defaults,
    /// Whether its cues are given as they show, each till the next.
    till_next: bool,
    /// Whether its file gives each line its length, so one of no length
    /// shows nothing (`ffmpeg_safe::lengths_given`).
    lengths_given: bool,
    /// Whether it's SubRip, read as its packets have it, into `line`.
    srt: bool,
    /// Whether it's WebVTT, read as its packets have it: a stream's, as
    /// a file is read whole (`read_webvtt`).
    webvtt: bool,
    /// Its SYNCs' reader, if it's SAMI, read as its packets have it, into
    /// `line`: its paragraphs of `class` alone, if it's given one.
    sami: Option<sami::Reader>,
    class: Option<&'a str>,
    line: String,
    /// Whether its texts are kept as its script draws them, rather than
    /// as a cast writes them (`cast`).
    drawn: bool,
}

impl<'a> Words<'a> {
    /// A track of format `id`, decoded by `decoder`, its file found to be in
    /// `encoding`, showing a SAMI file's paragraphs of `class` alone, if
    /// it's given one.
    fn of_track(
        id: ffmpeg::codec::Id,
        decoder: &ffmpeg::decoder::Subtitle,
        encoding: Option<&str>,
        class: Option<&'a str>,
    ) -> Self {
        let ass = crate::media::is_styled(id);
        let (script, defaults) = match header(decoder) {
            Some(header) if ass => (Some(Script::parse(&header)), Defaults::default()),
            Some(header) => (None, Defaults::of(&header)),
            None => (None, Defaults::default()),
        };
        Self {
            text: SubtitleText::told(encoding),
            script,
            defaults,
            till_next: ffmpeg_safe::shown_till_next(id),
            lengths_given: false,
            srt: id == ffmpeg::codec::Id::SUBRIP,
            webvtt: id == ffmpeg::codec::Id::WEBVTT,
            sami: (id == ffmpeg::codec::Id::SAMI).then(sami::Reader::default),
            class,
            line: String::new(),
            drawn: false,
        }
    }

    /// `text` as it's kept: as its script draws it, or as a cast writes
    /// it.
    fn kept(&self, text: Option<Text>) -> Option<Text> {
        if self.drawn { text } else { cast(text) }
    }

    /// The cue `packet` gives, timed on the media's timeline, which starts
    /// at `offset` in its timestamps, `time_base` apart. SAMI's, which
    /// `decoder` isn't given, show till the next SYNC of their class:
    /// FFmpeg's decoder joins every class's paragraphs, and turns away a
    /// SYNC any of which clears.
    fn cue(
        &mut self,
        decoder: &mut ffmpeg::decoder::Subtitle,
        packet: &ffmpeg::Packet,
        (time_base, offset): (f64, f64),
    ) -> Option<Given> {
        if let Some(reader) = &mut self.sami {
            let start = packet.pts()? as f64 * time_base - offset;
            self.line.clear();
            let source = self.text.packet(packet);
            let texts = match reader.to_ass(&source, self.class, &mut self.line) {
                Synced::Passes => return None,
                Synced::Clears => Vec::new(),
                Synced::Shows => self
                    .kept(ass::parse(&self.line, None))
                    .into_iter()
                    .collect(),
            };
            return Some((start, None, texts));
        }
        let mut subtitle = Decoded(ffmpeg::Subtitle::new());
        match decoder.decode(packet, &mut subtitle.0) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(err) => {
                log::debug!("a cue didn't decode: {err}");
                return None;
            }
        }
        let subtitle = &subtitle.0;
        let shown = (self.till_next, self.lengths_given);
        let (start, end) = times(subtitle, packet, (time_base, offset), shown)?;
        Some((start, end, self.texts(subtitle, packet)))
    }

    /// The words of each part of a decoded `subtitle` of `packet`, in the
    /// box a WebVTT cue's settings give it.
    fn texts(&mut self, subtitle: &ffmpeg::Subtitle, packet: &ffmpeg::Packet) -> Vec<Text> {
        let mut texts = Vec::new();
        for rect in subtitle.rects() {
            let text = match rect {
                Rect::Ass(_) if self.srt => {
                    self.line.clear();
                    let at = ffmpeg_safe::subtitle_position(packet);
                    srt::to_ass(&self.text.packet(packet), at, &mut self.line);
                    ass::parse(&self.line, None)
                }
                Rect::Ass(_) if self.webvtt => {
                    let id = ffmpeg_safe::cue_identifier(packet);
                    let source = self.text.packet(packet);
                    webvtt::parse(&source, &Sheet::default(), id.as_deref())
                }
                Rect::Ass(rect) => {
                    let event = self.text.ass(&rect);
                    ass::parse_event(&event, self.script.as_mut(), &self.defaults)
                }
                Rect::Text(text) => parse_plain(&self.text.plain(&text)),
                Rect::Bitmap(_) | Rect::None(_) => None,
            };
            texts.extend(self.kept(text));
        }
        if let Some(cue_box) =
            ffmpeg_safe::cue_settings(packet).and_then(|settings| CueBox::of(&settings))
        {
            for text in &mut texts {
                text.cue_box = Some(cue_box);
            }
        }
        texts
    }
}

/// A text as a cast writes it: its words, their italics and bold, and
/// where it goes, without what a script draws it with, its drawings among
/// it, or works out as it shows.
fn cast(text: Option<Text>) -> Option<Text> {
    let mut text = text
        .and_then(Text::without_drawings)
        .filter(|text| !text.text.trim().is_empty())?;
    text.styled = None;
    text.timed = None;
    Some(text)
}

/// `cues`, each shown `delay` seconds after its time (negative: before);
/// those that would be over before the start go.
pub(crate) fn delayed(cues: &[Cue], delay: f64) -> Vec<Cue> {
    cues.iter()
        .filter(|cue| cue.end + delay > 0.0)
        .map(|cue| Cue {
            start: (cue.start + delay).max(0.0),
            end: cue.end + delay,
            ..cue.clone()
        })
        .collect()
}

/// A text track's header: an ASS or SSA track's own, or the one FFmpeg
/// writes for another, whose default style holds what a track says of its
/// lines, as MicroDVD's default line.
fn header(decoder: &ffmpeg::decoder::Subtitle) -> Option<std::borrow::Cow<'_, str>> {
    // SAFETY: the decoder is open, and its header, where it has one, is
    // `subtitle_header_size` bytes it owns.
    let header = unsafe {
        let context = decoder.as_ptr();
        let (data, size) = ((*context).subtitle_header, (*context).subtitle_header_size);
        match usize::try_from(size) {
            Ok(size) if !data.is_null() && size > 0 => {
                String::from_utf8_lossy(std::slice::from_raw_parts(data, size))
            }
            _ => return None,
        }
    };
    Some(header)
}

/// A decoded `AVSubtitle`, freed when dropped.
pub(crate) struct Decoded(pub ffmpeg::Subtitle);

impl Drop for Decoded {
    fn drop(&mut self) {
        // SAFETY: frees what the decoder allocated for this subtitle (and
        // nothing if it allocated nothing).
        unsafe { ffmpeg::ffi::avsubtitle_free(self.0.as_mut_ptr()) };
    }
}

/// WebVTT of the cues showing between `from` and `to` (all of them with
/// `None`). For HLS, `mpegts` maps the cues' zero to the media's
/// timestamps, in 90 kHz.
pub(crate) fn webvtt(cues: &[Cue], range: Option<(f64, f64)>, mpegts: Option<u64>) -> String {
    let mut out = String::new();
    webvtt::write_header(&mut out, mpegts);
    for cue in cues {
        if let Some((from, to)) = range
            && (cue.end <= from || cue.start >= to)
        {
            continue;
        }
        webvtt::write_cue(&mut out, (cue.start, cue.end), &cue.texts);
    }
    out
}

pub(crate) fn srt(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (number, cue) in cues.iter().enumerate() {
        srt::write_cue(&mut out, number + 1, (cue.start, cue.end), &cue.texts);
    }
    out
}

#[cfg(test)]
#[path = "tests/subtitles.rs"]
mod tests;
