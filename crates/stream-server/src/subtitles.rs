//! The subtitles of a cast that are text.
//!
//! The sources are a text track of the media, a subtitle file, and the CEA-608
//! or CEA-708 captions in a video stream. A `Reading` reads all cues once, on
//! its own thread. The server then writes them as WebVTT or SRT, or `text`
//! draws them into the video. Bitmap subtitles have no text, and `overlay`
//! draws them.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use decoders::subtitles::{End, Shown, Timeline, Words, demuxed_cues, demuxed_of};
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{CaptionPacket, SubtitleText};
use network::clock::Clock;
use network::lock;
use subtitles::captions::{Captions, Cea708, Kind, Ordered, Video};
use subtitles::demuxed::Demuxed;
use subtitles::srt;
use subtitles::ttml;
use subtitles::webvtt;
use subtitles::{FontLoader, Fonts, Text};

use crate::Error;
use crate::media::{Opener, Source};
use crate::segments::set_discard;
use crate::sync;

/// A cue's end when its track doesn't say, in seconds after its start.
const UNKNOWN_LENGTH: f64 = 4.0;
/// How long what needs a cast's subtitles waits for them to be read.
const WAIT: Duration = Duration::from_secs(60);

/// The source of the subtitles of a cast.
#[derive(Clone, PartialEq, Debug)]
pub enum SubtitleSource {
    /// A subtitle track of the media, by its stream index.
    ///
    /// The server sends text subtitles beside the media, or draws them into
    /// the video. It can only draw bitmap subtitles, so it must re-encode the
    /// video for them.
    Track(usize),
    /// The forced subtitles of a bitmap track of the media, by its stream
    /// index.
    ///
    /// Forced subtitles always show, for example for a sign or for speech in
    /// another language. The server draws them into the video.
    Forced(usize),
    /// A text subtitle file, for example SRT, ASS or WebVTT.
    File {
        /// The path of the file.
        path: PathBuf,
        /// The index of the subtitle stream in the file.
        stream: usize,
        /// The `iconv` name of the character encoding.
        ///
        /// `None` if the text is in UTF-8 or UTF-16.
        encoding: Option<String>,
        /// The class of the paragraphs to show, for a SAMI file with more than
        /// one language.
        ///
        /// `None` for other files.
        class: Option<String>,
    },
    /// A bitmap subtitle file, for example a PGS `.sup` file or a VobSub
    /// `.idx` file.
    ///
    /// The server draws the subtitles into the video. Their times count from
    /// the start of the media.
    Bitmaps {
        /// The path of the file.
        path: PathBuf,
        /// The index of the subtitle stream in the file.
        stream: usize,
        /// Whether to show only the forced subtitles, see
        /// [`Forced`](Self::Forced).
        forced: bool,
    },
    /// Closed captions of one kind in a video stream of the media, by its
    /// stream index.
    ///
    /// The server handles them like text subtitles.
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

/// The cues of a cast's subtitles read so far: in the order they start,
/// every one starting before `to`, but `showing`, the last, shown till
/// the next, whose end isn't known yet.
#[derive(Clone, Debug)]
pub(crate) struct SoFar {
    pub cues: Arc<Vec<Cue>>,
    pub showing: Option<Cue>,
    pub to: f64,
}

impl Default for SoFar {
    fn default() -> Self {
        Self {
            cues: Arc::default(),
            showing: None,
            to: f64::NEG_INFINITY,
        }
    }
}

impl SoFar {
    /// Returns the time up to which all cues are complete, with their ends.
    ///
    /// This is the start of the cue that still shows, if there is one.
    pub fn whole_to(&self) -> f64 {
        self.showing
            .as_ref()
            .map_or(self.to, |cue| cue.start.min(self.to))
    }

    /// Put `cue` among the cues, after those starting with it: at their
    /// end, as they're mostly read in order. The cues are copied first
    /// if they've been handed out.
    fn add(&mut self, cue: Cue) {
        let cues = Arc::make_mut(&mut self.cues);
        let at = cues.partition_point(|known| known.start <= cue.start);
        cues.insert(at, cue);
    }
}

/// Every cue of a cast's subtitles, read on a thread of their own, and
/// handed on as they are.
pub(crate) struct Reading {
    state: Mutex<ReadState>,
    ready: Condvar,
    /// What a wait for the cues is timed by.
    clock: Clock,
    /// Rung as one waits, for the tests to see.
    #[cfg(test)]
    waiting: Condvar,
}

struct ReadState {
    so_far: SoFar,
    /// Why reading stopped short, once it has.
    failed: Option<String>,
    /// The least of how far those waiting want the cues read, by `to`
    /// and by `whole_to`: told as soon as they are.
    wanted: (f64, f64),
    /// How many times one has waited, for the tests to see.
    #[cfg(test)]
    waits: usize,
}

impl Default for ReadState {
    fn default() -> Self {
        Self {
            so_far: SoFar::default(),
            failed: None,
            wanted: NONE_WANTED,
            #[cfg(test)]
            waits: 0,
        }
    }
}

const NONE_WANTED: (f64, f64) = (f64::INFINITY, f64::INFINITY);

impl Reading {
    /// Starts a thread that reads all cues of the subtitles.
    ///
    /// `opener` opens `source` for subtitles that are part of the media. If
    /// the subtitles are `drawn` into the video, the cues keep the styles and
    /// positions of their script, and the thread loads the fonts of the script
    /// and its file there. The thread ends when `stop` becomes `true`.
    pub fn start(
        subtitles: SubtitleSource,
        source: Source,
        opener: Opener,
        stop: Arc<AtomicBool>,
        drawn: Option<Arc<dyn FontLoader>>,
    ) -> Arc<Self> {
        Self::read_by(move |reading| {
            let drawn = drawn.as_deref();
            read(&subtitles, (&source, &opener), stop, drawn, Some(reading))
        })
    }

    /// The cues `read` reads, on a thread of their own: those it hands
    /// on to the reading it's given as it goes, and those it gives back.
    pub(crate) fn read_by(
        read: impl FnOnce(&Self) -> Result<Vec<Cue>, Error> + Send + 'static,
    ) -> Arc<Self> {
        Self::timed_by(read, Clock::system())
    }

    /// As `read_by`, its waits timed by `clock`.
    pub(crate) fn timed_by(
        read: impl FnOnce(&Self) -> Result<Vec<Cue>, Error> + Send + 'static,
        clock: Clock,
    ) -> Arc<Self> {
        let reading = Arc::new(Self {
            state: Mutex::default(),
            ready: Condvar::new(),
            clock,
            #[cfg(test)]
            waiting: Condvar::new(),
        });
        let spawned = thread::Builder::new()
            .name("stream-server subtitles".into())
            .spawn({
                let reading = Arc::clone(&reading);
                move || {
                    let read = sync::unwound("reading the subtitles", || read(&reading));
                    let mut state = lock(&reading.state);
                    match read {
                        Ok(rest) => {
                            let so_far = &mut state.so_far;
                            if so_far.cues.is_empty() {
                                so_far.cues = Arc::new(rest);
                            } else {
                                rest.into_iter().for_each(|cue| so_far.add(cue));
                            }
                            so_far.showing = None;
                            so_far.to = f64::INFINITY;
                        }
                        Err(err) => {
                            log::warn!("can't read the subtitles: {err}");
                            state.failed = Some(err.to_string());
                        }
                    }
                    reading.ready.notify_all();
                }
            });
        if let Err(err) = spawned {
            lock(&reading.state).failed = Some(err.to_string());
        }
        reading
    }

    /// Returns all cues, and waits until the thread has read them.
    ///
    /// # Errors
    ///
    /// Returns an error if reading fails, or if it takes longer than 60
    /// seconds.
    pub fn cues(&self) -> Result<Arc<Vec<Cue>>, String> {
        self.read_past(f64::INFINITY).map(|read| read.cues)
    }

    /// Returns the cues so far, and waits until all cues that start before
    /// `time` are complete.
    ///
    /// # Errors
    ///
    /// Returns an error if reading fails, or if it takes longer than 60
    /// seconds.
    pub fn read_past(&self, time: f64) -> Result<SoFar, String> {
        let read = self.read_to(time, true, WAIT)?;
        if read.whole_to() >= time {
            Ok(read)
        } else {
            Err("reading the subtitles took too long".into())
        }
    }

    /// The time now, as waits for the cues are timed.
    pub(crate) fn now(&self) -> Instant {
        self.clock.now()
    }

    /// Returns the cues so far, and waits until the thread has read up to
    /// `time`.
    ///
    /// The wait ends when `wait` is over, even if the thread has not reached
    /// `time`. If `whole` is `true`, the cues before `time` must also have
    /// their ends.
    ///
    /// # Errors
    ///
    /// Returns an error if reading fails.
    pub fn read_to(&self, time: f64, whole: bool, wait: Duration) -> Result<SoFar, String> {
        let deadline = self.clock.now() + wait;
        let mut state = lock(&self.state);
        loop {
            if let Some(err) = &state.failed {
                return Err(err.clone());
            }
            let read = &state.so_far;
            let reached = if whole { read.whole_to() } else { read.to };
            let left = deadline.saturating_duration_since(self.clock.now());
            if reached >= time || left.is_zero() {
                return Ok(read.clone());
            }
            let wanted = if whole {
                &mut state.wanted.1
            } else {
                &mut state.wanted.0
            };
            *wanted = wanted.min(time);
            #[cfg(test)]
            {
                state.waits += 1;
                self.waiting.notify_all();
            }
            state = sync::wait_timeout(&self.ready, state, left);
        }
    }

    /// Take what `gathered` has read since it last handed it on, telling
    /// those waiting for it.
    fn hand_on(&self, gathered: &mut Gathered, took: bool) {
        let mut guard = lock(&self.state);
        let state = &mut *guard;
        let so_far = &mut state.so_far;
        if took {
            gathered.cues.drain(..).for_each(|cue| so_far.add(cue));
            so_far.showing.clone_from(&gathered.showing);
        }
        so_far.to = gathered.to;
        let (by_to, by_whole) = state.wanted;
        if so_far.to >= by_to || so_far.whole_to() >= by_whole {
            state.wanted = NONE_WANTED;
            self.ready.notify_all();
        }
    }
}

#[cfg(test)]
impl Reading {
    /// How many times one has waited for the cues.
    pub(crate) fn waits(&self) -> usize {
        lock(&self.state).waits
    }

    /// Once one has waited for the cues `waits` times in all, however
    /// long that takes.
    pub(crate) fn waited(&self, waits: usize) {
        let mut state = lock(&self.state);
        while state.waits < waits {
            state = sync::wait(&self.waiting, state);
        }
    }

    /// Step its clock on `by`, waking those waiting on it.
    pub(crate) fn step(&self, by: Duration) {
        let _state = lock(&self.state);
        self.clock.step(by);
        self.ready.notify_all();
    }
}

/// Read every cue of `subtitles`, for media from `source`, opened as
/// given: as a script
/// draws them, if they're `drawn` with the fonts it and its file bring,
/// which are loaded there before any cue is handed on, else
/// as a cast writes them (`cast`). Those of a track or captions are
/// handed on to `reading`, if they're read for one, as they're read, the
/// rest given back; a file of its own is read at once.
pub(crate) fn read(
    subtitles: &SubtitleSource,
    (source, opener): (&Source, &Opener),
    stop: Arc<AtomicBool>,
    drawn: Option<&dyn FontLoader>,
    reading: Option<&Reading>,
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
            let (input, offset) = ahead(source, opener, stop)?;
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
            opener.open(&Source::File(path.clone()), Arc::clone(&stop))?,
            0.0,
            (*stream, Some(path.as_path())),
            encoding.as_deref(),
            class.as_deref(),
        ),
        SubtitleSource::Captions(video, kind) => {
            return captions((*video, *kind), (source, opener), stop, reading);
        }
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
    let at = Timeline {
        time_base: f64::from(time_base),
        offset,
    };
    if let Some(demuxed) = demuxed_of(&parameters) {
        // Where its file's movie says more of it than FFmpeg gives.
        let demuxed = match file {
            Some(path) => demuxed.with_file_details(path, id),
            None => demuxed,
        };
        return Ok(read_demuxed(&mut input, index, &demuxed, at, reading));
    }
    let mut decoder = ffmpeg_safe::subtitle_decoder(&parameters, time_base, encoding, None)
        .map_err(|err| Error::Source(format!("can't read the subtitles: {err}")))?;
    set_discard(&mut input, Some(index));

    let attached = drawn.map(|_| ffmpeg_safe::attached_fonts(&input));
    let (fonts, font_files) = Fonts::new(&attached.unwrap_or_default(), None);
    let given = matches!(subtitles, SubtitleSource::File { .. })
        && ffmpeg_safe::has_durations(input.format().name(), parameters.id());
    let mut words = Words::of_track(parameters.id(), &decoder, encoding, fonts)
        .with_font_files(font_files)
        .with_durations(given)
        .with_class(class.map(str::to_owned));
    if let Some(files) = words.take_font_files().filter(|files| !files.is_empty())
        && let Some(loader) = drawn
    {
        loader.load(files);
    }
    let mut gathered = Gathered::handing_on(reading);
    for (stream, packet) in input.packets() {
        if stream.index() != index {
            continue;
        }
        if let Some(shown) = words.read(&mut decoder, &packet, at) {
            gathered.take(kept(shown, drawn.is_some()));
        }
    }
    Ok(gathered.cues())
}

/// Every cue of stream `index` of `input`, timed as `at` says, which
/// FFmpeg demuxes but can't decode: read by the `subtitles` crate.
fn read_demuxed(
    input: &mut Input,
    index: usize,
    demuxed: &Demuxed,
    at: Timeline,
    reading: Option<&Reading>,
) -> Vec<Cue> {
    set_discard(input, Some(index));
    let mut gathered = Gathered::handing_on(reading);
    for (stream, packet) in input.packets() {
        if stream.index() == index {
            demuxed_cues(demuxed, &packet, at, |start, end, texts| {
                gathered.take((start, end, texts));
            });
        }
    }
    gathered.cues()
}

/// Every cue of the TTML file at `path`, which FFmpeg can't read: read
/// whole by the `subtitles` crate, timed from zero.
fn read_ttml(path: &Path) -> Result<Vec<Cue>, Error> {
    let bytes = subtitles::file::read(path)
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
    let bytes = subtitles::file::read(path)
        .map_err(|err| Error::Source(format!("can't read {}: {err}", path.display())))?;
    let text = SubtitleText::with_encoding(encoding).file(&bytes);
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
fn ahead(source: &Source, opener: &Opener, stop: Arc<AtomicBool>) -> Result<(Input, f64), Error> {
    if source.is_live() {
        return Err(Error::Unsupported(
            "a live stream's subtitle track can't be read ahead".into(),
        ));
    }
    let input = opener.open(source, stop)?;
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
    (source, opener): (&Source, &Opener),
    stop: Arc<AtomicBool>,
    reading: Option<&Reading>,
) -> Result<Vec<Cue>, Error> {
    let (mut input, offset) = ahead(source, opener, stop)?;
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

    let mut gathered = Gathered::handing_on(reading);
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
            let (mut made, mut pairs_kept) = (CaptionPacket::default(), Vec::new());
            let at = Timeline {
                time_base: f64::from(time_base),
                offset,
            };
            pictures(&mut input, (video, reader), |pts, pairs| {
                pairs_kept.clear();
                kind.keep(pairs, &mut pairs_kept);
                let packet = made.of(&pairs_kept, pts);
                if let Some(shown) = words.read(&mut decoder, packet, at) {
                    gathered.take(kept(shown, false));
                }
                gathered.passed(pts as f64 * at.time_base - offset);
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
                gathered.passed(pts as f64 * time_base - offset);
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

/// A track's cues, gathered as its packets give them, and handed on to
/// what reads them, if anything does, as they are.
pub(crate) struct Gathered<'a> {
    /// Those not handed on.
    cues: Vec<Cue>,
    /// The cue shown till the next, while it shows.
    showing: Option<Cue>,
    /// How far into the media they're read: every cue starting before
    /// it is.
    to: f64,
    reading: Option<&'a Reading>,
}

impl Default for Gathered<'_> {
    fn default() -> Self {
        Self::handing_on(None)
    }
}

/// How long after the pictures of its time a cue may be read.
const INTERLEAVED: f64 = 1.0;

impl<'a> Gathered<'a> {
    pub(crate) fn handing_on(reading: Option<&'a Reading>) -> Self {
        Self {
            cues: Vec::new(),
            showing: None,
            to: f64::NEG_INFINITY,
            reading,
        }
    }

    /// Note that the pictures at `time`, on the media's timeline, are
    /// read.
    pub(crate) fn passed(&mut self, time: f64) {
        let to = time - INTERLEAVED;
        if to > self.to {
            self.to = to;
            if let Some(reading) = self.reading {
                reading.hand_on(self, false);
            }
        }
    }

    /// Take the cue a packet gives, which ends the one showing till it.
    pub(crate) fn take(&mut self, given: Given) {
        self.to = self.to.max(given.0);
        self.gather(given);
        if let Some(reading) = self.reading {
            reading.hand_on(self, true);
        }
    }

    fn gather(&mut self, (start, end, texts): Given) {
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

    /// Those it didn't hand on, in the order they start.
    pub(crate) fn cues(mut self) -> Vec<Cue> {
        self.cues.extend(self.showing);
        self.cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        self.cues
    }
}

/// A cue a packet gives: when it starts, and ends unless it's shown till
/// the next, and its words, none where it clears what showed.
type Given = (f64, Option<f64>, Vec<Text>);

/// What a packet of a track shows, as it's kept: its texts as its script
/// draws them, if they're `drawn`, else as a cast writes them (`cast`).
fn kept(shown: Shown, drawn: bool) -> Given {
    let end = match shown.end {
        End::At(end) => Some(end),
        End::Next => None,
        End::Unknown => Some(shown.start + UNKNOWN_LENGTH),
    };
    let texts = if drawn {
        shown.texts
    } else {
        shown.texts.into_iter().filter_map(cast).collect()
    };
    (shown.start, end, texts)
}

/// A text as a cast writes it: its words, their italics and bold, and
/// where it goes, without what a script draws it with, its drawings among
/// it, or works out as it shows.
fn cast(text: Text) -> Option<Text> {
    let mut text = text
        .without_drawings()
        .filter(|text| !text.text.trim().is_empty())?;
    text.styled = None;
    text.timed = None;
    Some(text)
}

/// When cues show: at their time multiplied by `speed`, then `delay` seconds
/// after that (negative: before).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    pub(crate) delay: f64,
    pub(crate) speed: f64,
}

impl Default for Timing {
    /// As they're read.
    fn default() -> Self {
        Self {
            delay: 0.0,
            speed: 1.0,
        }
    }
}

impl Timing {
    /// `cues` with when each shows; those that would be over before the
    /// start go.
    fn times(self, cues: &[Cue]) -> impl Iterator<Item = (&Cue, (f64, f64))> {
        let time = move |time: f64| time * self.speed + self.delay;
        (cues.iter())
            .map(move |cue| (cue, (time(cue.start).max(0.0), time(cue.end))))
            .filter(|(_, (_, end))| *end > 0.0)
    }
}

/// Returns WebVTT of the cues that show in `range`, which is a start and an end
/// in seconds, with their `timing` applied. `None` takes all cues.
///
/// For HLS, `mpegts` is the timestamp of the media, in units of 1/90,000 of a
/// second, that belongs to the time 0 of the cues.
pub(crate) fn webvtt(
    cues: &[Cue],
    timing: Timing,
    range: Option<(f64, f64)>,
    mpegts: Option<u64>,
) -> String {
    let mut out = String::new();
    webvtt::write_header(&mut out, mpegts);
    for (cue, (start, end)) in timing.times(cues) {
        if let Some((from, to)) = range
            && (end <= from || start >= to)
        {
            continue;
        }
        webvtt::write_cue(&mut out, (start, end), &cue.texts);
    }
    out
}

pub(crate) fn srt(cues: &[Cue], timing: Timing) -> String {
    let mut out = String::new();
    for (number, (cue, times)) in timing.times(cues).enumerate() {
        srt::write_cue(&mut out, number + 1, times, &cue.texts);
    }
    out
}

#[cfg(test)]
#[path = "tests/subtitles.rs"]
mod tests;
