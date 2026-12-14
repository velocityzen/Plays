//! Subtitle files that go with a video: beside it and named after it
//! (`Movie.srt`, `Movie.en.srt`, `Movie.English.forced.ass` for
//! `Movie.mkv`), the same in a `Subs` or `Subtitles` folder beside it, and
//! every subtitle file in `Subs/Movie/`, as releases often lay them out.
//!
//! A file's name says its language and whether it is forced or for the
//! hearing impaired. They are opened, to see what they hold, while the
//! video opens, several at once. When one is picked, all its packets are
//! read, on a thread of its own, as a bitmap file can be tens of megabytes
//! and on a share far away, and fed to its decoder a little ahead of the
//! playhead.

use std::fs::{self, DirEntry, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use anyhow::{Context as _, Result, anyhow, bail};
use ffmpeg::{Dictionary, Packet, codec};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::SubtitleText;
use subtitles::{Cue, CueContent, Fonts, ttml, webvtt};

use super::source::{is_file, is_folder};
use super::subtitles::SubtitleDecoder;
use super::tracks::{FileStream, Track, language_code, language_name};

/// The subtitle files FFmpeg reads, and TTML's, which the `subtitles`
/// crate reads, by extension.
const EXTENSIONS: &[&str] = &[
    "srt", "ass", "ssa", "vtt", "webvtt", "sup", "idx", "sub", "smi", "sami", "scc", "mks", "mpl",
    "mpl2", "rt", "jss", "pjs", "aqt", "stl", "ttml", "dfxp",
];

/// The ones that aren't text in an encoding to tell: bitmaps,
/// Matroska's, whose text is UTF-8, and TTML's XML, which says its own.
const UNTOLD_EXTENSIONS: &[&str] = &["sup", "idx", "mks", "ttml", "dfxp"];

/// How many subtitle files are opened at once.
const OPENED_AT_ONCE: usize = 8;

/// How much of a text file is read to tell its encoding.
const ENCODING_SAMPLE_BYTES: u64 = 4 * 1024 * 1024;

/// After a seek, packets from this long before it are decoded again, for
/// the cues still showing then.
const LOOKBACK: f64 = 30.0;

/// For tests: files that take this much longer to open (`Found::track`)
/// or read (`SubtitleFile::open`), as on a share far away; or that wait
/// at a gate to, till a test lets them.
#[cfg(test)]
pub(super) mod slow {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use crate::testing::Gate;

    pub static TO_OPEN: Mutex<Vec<(PathBuf, Duration)>> = Mutex::new(Vec::new());
    pub static TO_READ: Mutex<Vec<(PathBuf, Duration)>> = Mutex::new(Vec::new());
    static HELD_OPENING: Mutex<Vec<(PathBuf, Arc<Gate>)>> = Mutex::new(Vec::new());
    static HELD_READING: Mutex<Vec<(PathBuf, Arc<Gate>)>> = Mutex::new(Vec::new());

    /// The gate opening `path` waits at from now on, held.
    pub fn held_opening(path: PathBuf) -> Arc<Gate> {
        held(&HELD_OPENING, path)
    }

    /// The gate reading `path` waits at from now on, held.
    pub fn held_reading(path: PathBuf) -> Arc<Gate> {
        held(&HELD_READING, path)
    }

    fn held(files: &Mutex<Vec<(PathBuf, Arc<Gate>)>>, path: PathBuf) -> Arc<Gate> {
        let gate = Arc::new(Gate::held());
        files.lock().unwrap().push((path, gate.clone()));
        gate
    }

    /// Open `path` as slowly as it's slowed, once it's let.
    pub fn opening(path: &Path) {
        wait(&TO_OPEN, &HELD_OPENING, path);
    }

    /// Read `path` as slowly as it's slowed, once it's let.
    pub fn reading(path: &Path) {
        wait(&TO_READ, &HELD_READING, path);
    }

    fn wait(
        files: &Mutex<Vec<(PathBuf, Duration)>>,
        held: &Mutex<Vec<(PathBuf, Arc<Gate>)>>,
        path: &Path,
    ) {
        let slow = files
            .lock()
            .unwrap()
            .iter()
            .find(|(slow, _)| slow == path)
            .map(|(_, took)| *took);
        if let Some(took) = slow {
            std::thread::sleep(took);
        }
        let gate = (held.lock().unwrap().iter())
            .find(|(held, _)| held == path)
            .map(|(_, gate)| gate.clone());
        if let Some(gate) = gate {
            gate.pass();
        }
    }
}

/// A subtitle file found for a video.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub naming: Naming,
}

/// What a subtitle file's name says about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Naming {
    pub language: Option<String>,
    /// The rest of the name, if any.
    pub title: Option<String>,
    pub forced: bool,
    pub hearing_impaired: bool,
    pub default: bool,
}

/// The subtitle files for the video at `video`, those beside it first,
/// each folder's in name order.
pub fn find(video: &Path) -> Vec<Found> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem().and_then(|s| s.to_str()))
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let beside = listing(dir);
    collect(&beside, Some(stem), &mut found);
    for folder in folders(&beside, |name| {
        name.eq_ignore_ascii_case("subs") || name.eq_ignore_ascii_case("subtitles")
    }) {
        let in_folder = listing(&folder);
        collect(&in_folder, Some(stem), &mut found);
        for inner in folders(&in_folder, |name| name.eq_ignore_ascii_case(stem)) {
            collect(&listing(&inner), None, &mut found);
        }
    }
    found
}

/// What's in `dir`, read once; nothing if it can't be.
fn listing(dir: &Path) -> Vec<DirEntry> {
    fs::read_dir(dir)
        .map(|entries| entries.flatten().collect())
        .unwrap_or_default()
}

/// The folders among `entries` whose names pass `matches`.
fn folders(entries: &[DirEntry], matches: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = entries
        .iter()
        .filter(|entry| entry.file_name().to_str().is_some_and(&matches))
        .filter(|entry| is_folder(entry))
        .map(DirEntry::path)
        .collect();
    folders.sort();
    folders
}

/// Add the subtitle files among `entries` named after `stem`, or all of
/// them.
fn collect(entries: &[DirEntry], stem: Option<&str>, found: &mut Vec<Found>) {
    let mut files: Vec<(String, PathBuf)> = entries
        .iter()
        .filter_map(|entry| Some((entry.file_name().to_str()?.to_owned(), entry)))
        .filter(|(name, _)| {
            split_extension(name).is_some_and(|(base, _)| middle(base, stem).is_some())
        })
        .filter(|(_, entry)| is_file(entry))
        .map(|(name, entry)| (name, entry.path()))
        .collect();
    files.sort_by_cached_key(|(name, _)| name.to_lowercase());
    // VobSub is an `.idx` file and a `.sub` file; FFmpeg opens the `.idx`.
    let vobsubs: Vec<String> = files
        .iter()
        .filter_map(|(name, _)| split_extension(name))
        .filter(|(_, extension)| extension == "idx")
        .map(|(base, _)| base.to_lowercase())
        .collect();
    for (name, path) in &files {
        let Some((base, extension)) = split_extension(name) else {
            continue;
        };
        if extension == "sub" && vobsubs.contains(&base.to_lowercase()) {
            continue;
        }
        let Some(middle) = middle(base, stem) else {
            continue;
        };
        found.push(Found {
            path: path.clone(),
            naming: Naming::parse(middle),
        });
    }
}

/// What a subtitle file's name, `base` without its extension, says between
/// the video's name, `stem`, and the extension: `en.forced` of
/// `Movie.en.forced` for `Movie`. All of it if there's no video's name, and
/// `None` for another video's, such as `Movie 2` for `Movie`.
fn middle<'a>(base: &'a str, stem: Option<&str>) -> Option<&'a str> {
    let Some(stem) = stem else {
        return Some(base);
    };
    match strip_prefix_ignore_case(base, stem)? {
        "" => Some(""),
        rest => rest.strip_prefix('.'),
    }
}

/// A subtitle file's name without its extension, and the extension in
/// lowercase; `None` for other files.
fn split_extension(name: &str) -> Option<(&str, String)> {
    let (base, extension) = name.rsplit_once('.')?;
    let extension = extension.to_ascii_lowercase();
    (!base.is_empty() && EXTENSIONS.contains(&extension.as_str())).then_some((base, extension))
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

impl Naming {
    /// Read the part of a file name between the video's name and the
    /// extension, such as `en.forced` or `2_English`.
    fn parse(middle: &str) -> Self {
        let mut naming = Self::default();
        let mut title = Vec::new();
        for part in middle.split('.').filter(|part| !part.is_empty()) {
            if naming.flag(part) {
                continue;
            }
            if naming.language.is_none()
                && let Some(tag) = language_tag(part)
            {
                naming.language = Some(tag);
                continue;
            }
            // Words, as in `2_English` or `English SDH`. Only names count
            // as languages here: short words are too often codes.
            let mut words = Vec::new();
            for word in part.split(['_', ' ', '-']).filter(|word| !word.is_empty()) {
                if naming.flag(word) {
                    continue;
                }
                if naming.language.is_none()
                    && word.len() > 3
                    && let Some(code) = language_code(word)
                {
                    naming.language = Some(code);
                    continue;
                }
                // Release numbering, as in `2_English`.
                if !word.chars().all(|c| c.is_ascii_digit()) {
                    words.push(word);
                }
            }
            if !words.is_empty() {
                title.push(words.join(" "));
            }
        }
        naming.title = (!title.is_empty()).then(|| title.join(" "));
        naming
    }

    /// Note a word that flags the subtitles, saying whether it was one.
    fn flag(&mut self, word: &str) -> bool {
        match word.to_ascii_lowercase().as_str() {
            "forced" | "foreign" => self.forced = true,
            "sdh" | "cc" | "hoh" => self.hearing_impaired = true,
            // Hindi, unless a language came first, as in `en.hi`.
            "hi" if self.language.is_some() => self.hearing_impaired = true,
            "default" => self.default = true,
            _ => return false,
        }
        true
    }
}

/// A language code or English name, or a code with a region, as in `pt-BR`.
fn language_tag(part: &str) -> Option<String> {
    if let Some(code) = language_code(part) {
        return Some(code);
    }
    let (base, region) = part.split_once(['-', '_'])?;
    let base = language_code(base).filter(|_| base.len() <= 3)?;
    ((2..=4).contains(&region.len()) && region.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| format!("{base}-{region}"))
}

/// The subtitle files for the video at `video` that FFmpeg can read, as
/// tracks, each of their subtitle streams one, numbered as its file numbers
/// it (they follow the video's), those beside it first. Each is opened to
/// see what it holds, which can take a while, so several at once, each on
/// a thread of its own.
pub fn tracks(video: &Path) -> Vec<Track> {
    let found = find(video);
    let mut tracks = Vec::new();
    for some in found.chunks(OPENED_AT_ONCE) {
        let opened: Vec<Result<Vec<Track>>> = std::thread::scope(|scope| {
            let opening: Vec<_> = some
                .iter()
                .map(|found| {
                    let thread = std::thread::Builder::new()
                        .name("subtitle file".into())
                        .spawn_scoped(scope, || found.tracks());
                    (found, thread.ok())
                })
                .collect();
            opening
                .into_iter()
                .map(|(found, thread)| match thread {
                    Some(thread) => thread
                        .join()
                        .unwrap_or_else(|_| Err(anyhow!("opening it panicked"))),
                    // No thread to spare: open it here.
                    None => found.tracks(),
                })
                .collect()
        });
        for (found, opened) in some.iter().zip(opened) {
            match opened {
                Ok(opened) => tracks.extend(opened),
                Err(err) => log::warn!("{}: skipping it: {err:#}", found.path.display()),
            }
        }
    }
    tracks
}

/// The subtitles of the file at `path`, wherever it is and whatever it's
/// called, as tracks: named as its name says, after `video`'s name as
/// those beside it are, else all of it, as those in a folder of the
/// video's own are. Opening it to see can take a while.
pub fn added(path: &Path, video: Option<&Path>) -> Result<Vec<Track>> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let base = split_extension(name).map_or_else(
        || {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
        },
        |(base, _)| base,
    );
    let stem = video
        .and_then(Path::file_stem)
        .and_then(|stem| stem.to_str());
    let naming = middle(base, stem).or_else(|| middle(base, None));
    let found = Found {
        path: path.to_owned(),
        naming: naming.map(Naming::parse).unwrap_or_default(),
    };
    found.tracks()
}

impl Found {
    /// The file's subtitle streams as tracks, numbered as it numbers them,
    /// if FFmpeg can read it: a VobSub index's languages each one. A TTML
    /// file's text is its one track, in the language it says.
    pub fn tracks(&self) -> Result<Vec<Track>> {
        #[cfg(test)]
        slow::opening(&self.path);
        if ttml::is_named(&self.path) {
            let bytes = fs::read(&self.path).context("reading it")?;
            let language = ttml::Document::language(&bytes).context("it isn't TTML")?;
            return Ok(vec![self.named(Track::ttml(language))]);
        }
        let input = ffmpeg_safe::input_file(&self.path).context("FFmpeg can't read it")?;
        let tracks: Vec<Track> = input
            .streams()
            .filter(|stream| ffmpeg_safe::is_subtitles(&stream.parameters()))
            .filter_map(|stream| Some((Track::of(&stream)?, stream)))
            .flat_map(|(track, stream)| by_class(track, &stream.parameters()))
            .map(|track| self.named(track))
            .collect();
        if tracks.is_empty() {
            bail!("it has no subtitles FFmpeg can decode");
        }
        Ok(tracks)
    }

    /// `track` of this file, as its name says too.
    fn named(&self, mut track: Track) -> Track {
        let naming = &self.naming;
        track.file = Some(FileStream {
            path: self.path.clone(),
            stream: track.index,
        });
        // VobSub says its language, and its title; text files only have
        // their names.
        track.language = track.language.or_else(|| naming.language.clone());
        track.title = naming.title.clone().or(track.title);
        track.forced |= naming.forced;
        track.hearing_impaired |= naming.hearing_impaired;
        track.default = naming.default;
        if track.language.is_none() && track.title.is_none() {
            track.title = self
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
        }
        track
    }
}

/// `track` as the tracks it is: a SAMI stream whose header sets out
/// several classes, each a language's, one a class, in its language and
/// called as its class is, unless that's the language's name; else
/// itself.
fn by_class(track: Track, parameters: &codec::Parameters) -> Vec<Track> {
    if parameters.id() != codec::Id::SAMI {
        return vec![track];
    }
    let header = String::from_utf8_lossy(ffmpeg_safe::extradata(parameters));
    let classes = subtitles::sami::classes(&header);
    if classes.len() < 2 {
        return vec![track];
    }
    classes
        .into_iter()
        .map(|class| {
            let language = class
                .language
                .as_deref()
                .and_then(|code| code.split(['-', '_']).next());
            let named = |title: &String| language.is_some_and(|code| language_name(code) == *title);
            Track {
                title: class.title.filter(|title| !named(title)),
                language: class.language,
                class: Some(class.name),
                ..track.clone()
            }
        })
        .collect()
}

/// What a subtitle file takes from the video it goes with.
#[derive(Clone, Debug, Default)]
pub struct Video {
    /// Its coded size, which bitmaps that don't say what they're placed on
    /// go on.
    pub canvas: Option<(u32, u32)>,
    /// Its frames a second, which a file that times its lines in frames
    /// without saying how many a second is timed in.
    pub frame_rate: Option<f64>,
    /// The fonts its file holds, which lines are drawn with after those of
    /// their own file.
    pub fonts: Option<Arc<Fonts>>,
}

/// A subtitle file being played: all of it, in the order it's decoded,
/// and the next to give.
pub struct SubtitleFile {
    held: Held,
    next: usize,
    /// Where its times start, in its own timestamps.
    start: f64,
}

/// What a subtitle file holds, read.
enum Held {
    /// Its packets, to decode in its order, each with when it's due, in
    /// seconds: when it's sent, or the latest before it is, if later.
    /// A PGS display set's segments, each a packet of a `.sup` file, so
    /// decode together, its composition first though it's sent last.
    /// FFmpeg's text demuxers put their lines in order.
    Packets(Vec<(f64, Packet)>),
    /// Its cues, read whole (TTML's and WebVTT's), each its start, its
    /// end and what it shows.
    Cues(Vec<(f64, Option<f64>, Arc<CueContent>)>),
}

/// What's due next from a subtitle file.
pub enum Due<'a> {
    /// A packet to decode.
    Packet(&'a Packet),
    /// A cue decoded.
    Cue(Cue),
}

impl Due<'_> {
    /// The cues it gives, to `each`: a packet's decoded by `decoder`,
    /// timed on the media's timeline (which starts at `offset` in the
    /// file's timestamps), else its own.
    pub fn cues(self, decoder: &mut SubtitleDecoder, offset: f64, mut each: impl FnMut(Cue)) {
        match self {
            Self::Packet(packet) => decoder.decode(packet, offset, each),
            Self::Cue(cue) => each(cue),
        }
    }
}

impl SubtitleFile {
    /// Read subtitle stream `stream` of the file at `path`, numbered
    /// `index` among the tracks, and open a decoder for it, unless `stop`
    /// is set first. It's timed in `video`'s frames where it doesn't say
    /// at how many a second, bitmaps that don't say what they are placed
    /// on go on its picture, and its lines are drawn with its fonts, then
    /// the video's.
    pub fn open(
        (path, stream): (&Path, usize),
        index: usize,
        video: &Video,
        stop: &AtomicBool,
    ) -> Result<(SubtitleDecoder, Self)> {
        #[cfg(test)]
        slow::reading(path);
        if ttml::is_named(path) {
            return Ok((SubtitleDecoder::given(index), Self::ttml(path)?));
        }
        let mut options = Dictionary::new();
        if let Some(frame_rate) = video.frame_rate {
            // MicroDVD's fallback, which it's otherwise timed at 23.976.
            options.set("subfps", &frame_rate.to_string());
        }
        let mut input = ffmpeg_safe::input_file_with(path, || false, options)
            .context("FFmpeg can't read it")?;
        let stream = input
            .stream(stream)
            .filter(|stream| ffmpeg_safe::is_subtitles(&stream.parameters()))
            .context("it has no such subtitles")?;
        let stream_index = stream.index();
        let id = stream.id();
        let time_base = stream.time_base();
        let parameters = stream.parameters();
        let encoding = text_encoding(path);
        if let Some(encoding) = encoding {
            log::info!("{}: reading it as {encoding}", path.display());
        }
        if input.format().name() == "webvtt" {
            drop(input);
            let file = Self::webvtt(path, encoding)?;
            return Ok((SubtitleDecoder::given(index), file));
        }
        let fonts = Fonts::new(ffmpeg_safe::attached_fonts(&input), video.fonts.clone());
        let decoder = SubtitleDecoder::new(
            index,
            &parameters,
            time_base,
            video.canvas,
            encoding,
            fonts,
            None,
        )?
        .in_file(path, id)
        .lengths_given(ffmpeg_safe::lengths_given(
            input.format().name(),
            parameters.id(),
        ));
        let time_base = f64::from(time_base);
        let mut packets = Vec::new();
        let mut due = f64::NEG_INFINITY;
        for (stream, packet) in input.packets() {
            if stop.load(Ordering::Relaxed) {
                bail!("no longer wanted");
            }
            if stream.index() == stream_index {
                due = due.max(sent(&packet, time_base));
                packets.push((due, packet));
            }
        }
        Ok((
            decoder,
            Self {
                held: Held::Packets(packets),
                next: 0,
                start: 0.0,
            },
        ))
    }

    /// A TTML file, read whole by the `subtitles` crate, as FFmpeg can't.
    fn ttml(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).context("reading it")?;
        let document = ttml::Document::read(&bytes).context("it isn't TTML")?;
        let cues = document
            .cues
            .into_iter()
            .map(|shown| {
                let content = CueContent {
                    texts: shown.texts,
                    bitmaps: Vec::new(),
                };
                (shown.start, shown.end, Arc::new(content))
            })
            .collect();
        Ok(Self {
            held: Held::Cues(cues),
            next: 0,
            start: 0.0,
        })
    }

    /// A WebVTT file, read whole by the `subtitles` crate, as FFmpeg ends
    /// its blocks only at blank lines, so a cue with none before it is
    /// lost, and drops its STYLE and REGION blocks; its text in
    /// `encoding`, an iconv name, where it isn't UTF-8 and has no byte
    /// order mark.
    fn webvtt(path: &Path, encoding: Option<&str>) -> Result<Self> {
        let bytes = fs::read(path).context("reading it")?;
        let text = SubtitleText::told(encoding).file(&bytes);
        let file = webvtt::File::read(&text).context("it isn't WebVTT")?;
        let cues = file
            .cues
            .into_iter()
            .map(|shown| {
                let content = CueContent {
                    texts: vec![shown.text],
                    bitmaps: Vec::new(),
                };
                (shown.start, Some(shown.end), Arc::new(content))
            })
            .collect();
        Ok(Self {
            held: Held::Cues(cues),
            next: 0,
            start: 0.0,
        })
    }

    /// Its times taken from `start` on, a time in its own timestamps: a
    /// video's subtitles, read whole, from where the video starts.
    pub fn starting_at(mut self, start: f64) -> Self {
        let shift = start - self.start;
        match &mut self.held {
            Held::Packets(packets) => packets.iter_mut().for_each(|(due, _)| *due -= shift),
            Held::Cues(cues) => cues.iter_mut().for_each(|(start, end, _)| {
                *start -= shift;
                *end = end.map(|end| end - shift);
            }),
        }
        self.start = start;
        self
    }

    /// Where its times start, in its own timestamps: what its packets'
    /// are decoded from.
    pub fn start(&self) -> f64 {
        self.start
    }

    /// When what's at `at` is due, in seconds.
    fn time(&self, at: usize) -> Option<f64> {
        match &self.held {
            Held::Packets(packets) => Some(packets.get(at)?.0),
            Held::Cues(cues) => Some(cues.get(at)?.0),
        }
    }

    /// Go back to a little before `time`.
    pub fn seek(&mut self, time: f64) {
        let before = |at: f64| at < time - LOOKBACK;
        self.next = match &self.held {
            Held::Packets(packets) => packets.partition_point(|(due, _)| before(*due)),
            Held::Cues(cues) => cues.partition_point(|(start, _, _)| before(*start)),
        };
    }

    /// What's next, if it is due by `until`.
    pub fn next(&mut self, until: f64) -> Option<Due<'_>> {
        if self.time(self.next)? > until {
            return None;
        }
        let at = self.next;
        self.next += 1;
        Some(match &self.held {
            Held::Packets(packets) => Due::Packet(&packets[at].1),
            Held::Cues(cues) => {
                let (start, end, content) = &cues[at];
                Due::Cue(Cue::new(*start, *end, Some(content.clone())))
            }
        })
    }
}

/// The lines of stream `stream` of the file at `path`, read whole, each
/// its start and end on the media's timeline, its times from `start` on,
/// in its timestamps: what shows, not what only clears the screen, one
/// with no end ending as the next starts. Fails once `stop` is set.
pub fn lines(
    (path, stream): (&Path, usize),
    video: &Video,
    start: f64,
    stop: &AtomicBool,
) -> Result<Vec<(f64, f64)>> {
    let (mut decoder, file) = SubtitleFile::open((path, stream), 0, video, stop)?;
    let mut file = file.starting_at(start);
    let mut cues = Vec::new();
    while let Some(due) = file.next(f64::INFINITY) {
        if stop.load(Ordering::Relaxed) {
            bail!("no longer wanted");
        }
        due.cues(&mut decoder, start, |cue| {
            cues.push((cue.start, cue.end, cue.content.is_some()))
        });
    }
    cues.sort_by(|a, b| a.0.total_cmp(&b.0));
    let ends = cues
        .iter()
        .skip(1)
        .map(|&(next, _, _)| Some(next))
        .chain([None]);
    Ok(cues
        .iter()
        .zip(ends)
        .filter(|((_, _, shows), _)| *shows)
        .filter_map(|(&(start, end, _), next)| Some((start, end.or(next)?)))
        .collect())
}

/// When `packet` is sent, in seconds of `time_base`.
fn sent(packet: &Packet, time_base: f64) -> f64 {
    packet
        .pts()
        .or(packet.dts())
        .map_or(f64::NEG_INFINITY, |time| time as f64 * time_base)
}

/// What reading a subtitle file gives: its decoder and its packets.
type Loaded = Result<(SubtitleDecoder, SubtitleFile)>;

/// A subtitle file being read on a thread of its own, to play once it is.
/// Dropped, it stops reading.
pub struct Reading {
    /// The track it is.
    pub index: usize,
    read: Receiver<Loaded>,
    stop: Arc<AtomicBool>,
}

impl Reading {
    /// Read stream `stream` of the file at `path` as track `index`
    /// (`SubtitleFile::open`), its times from `start` on, showing a SAMI
    /// file's paragraphs of `class` alone if it's given one, calling
    /// `done` once it has.
    pub fn start(
        (path, stream, class): (PathBuf, usize, Option<String>),
        index: usize,
        (video, start): (Video, f64),
        done: impl FnOnce() + Send + 'static,
    ) -> Result<Self> {
        let (sender, read) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::Builder::new()
            .name("subtitle file".into())
            .spawn(move || {
                let file = SubtitleFile::open((&path, stream), index, &video, &stopped)
                    .map(|(decoder, file)| (decoder.showing(class), file.starting_at(start)))
                    .with_context(|| format!("reading {}", path.display()));
                if sender.send(file).is_ok() {
                    done();
                }
            })
            .context("starting to read it")?;
        Ok(Self { index, read, stop })
    }

    /// Its decoder and packets once it is read, or why it couldn't be.
    pub fn take(&self) -> Option<Loaded> {
        match self.read.try_recv() {
            Ok(read) => Some(read),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow!("reading it stopped"))),
        }
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The encoding of a text subtitle file that is neither UTF-8 nor UTF-16
/// (which FFmpeg reads itself), by its iconv name, for FFmpeg to convert.
/// Reads some of it, so not for the UI thread.
pub fn text_encoding(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?;
    let (_, extension) = split_extension(name)?;
    if UNTOLD_EXTENSIONS.contains(&extension.as_str()) {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(ENCODING_SAMPLE_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let whole = bytes.len() < ENCODING_SAMPLE_BYTES as usize;
    encoding(&bytes, whole)
}

/// The encoding of `bytes`, a whole file or its start, by its iconv name;
/// none for UTF-8 and UTF-16.
fn encoding(bytes: &[u8], whole: bool) -> Option<&'static str> {
    let (encoding, _) = ffmpeg_safe::encoding_of(bytes, whole, None);
    if [
        encoding_rs::UTF_8,
        encoding_rs::UTF_16LE,
        encoding_rs::UTF_16BE,
    ]
    .contains(&encoding)
    {
        return None;
    }
    // WHATWG's names, which iconv knows but for these two.
    Some(if encoding == encoding_rs::X_MAC_CYRILLIC {
        "MACCYRILLIC"
    } else if encoding == encoding_rs::ISO_8859_8_I {
        "ISO-8859-8"
    } else {
        encoding.name()
    })
}

#[cfg(test)]
#[path = "tests/external.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/external_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/external_samples.rs"]
mod samples;
