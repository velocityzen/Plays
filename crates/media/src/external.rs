//! Subtitle files that belong to a video.
//!
//! The search finds these files for `Movie.mkv`:
//!
//! - Files beside the video that have its name, such as `Movie.srt`,
//!   `Movie.en.srt` and `Movie.English.forced.ass`.
//! - Files with the same names in a folder `Subs` or `Subtitles` beside the
//!   video.
//! - All subtitle files in a folder with the name of the video inside that
//!   folder, such as `Subs/Movie/`.
//!
//! The name of a file can give its language, and whether it is forced or for
//! the hearing impaired. While the video opens, several files are opened at
//! once to see what they contain.
//!
//! When the user selects a file, a separate thread reads all its packets. This
//! can take a while, because a file with bitmaps can be large and can be on a
//! network share. The packets are then decoded a little ahead of the playhead.

use std::fs::{self, DirEntry, File};
use std::io::Read;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use anyhow::{Context as _, Result, anyhow, bail};
use ffmpeg::{Dictionary, Packet, codec};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::SubtitleText;
use subtitles::{Cue, CueContent, Fonts, ttml, webvtt};

use super::decoder::open_file;
use super::source::{is_file, is_folder};
use super::subtitles::SubtitleDecoder;
use super::tracks::{FileStream, Track, language_code, language_name};
use test_hooks::Unhooked;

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

/// A subtitle file that was found for a video.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub naming: Naming,
}

/// What the name of a subtitle file says about its content.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Naming {
    pub language: Option<String>,
    /// The rest of the name, or `None` if nothing is left.
    pub title: Option<String>,
    pub forced: bool,
    pub hearing_impaired: bool,
    pub default: bool,
}

/// Returns the subtitle files for the video at the path `video`.
///
/// The files beside the video come first. The files of each folder are sorted
/// by name. Names are compared as bytes, because a name on Linux is not always
/// valid UTF-8.
pub fn find(video: &Path) -> Vec<Found> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem()) else {
        return Vec::new();
    };
    let stem = stem.as_bytes();
    let mut found = Vec::new();
    let beside = listing(dir);
    collect(&beside, Some(stem), &mut found);
    for folder in folders(&beside, |name| {
        name.eq_ignore_ascii_case(b"subs") || name.eq_ignore_ascii_case(b"subtitles")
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
fn folders(entries: &[DirEntry], matches: impl Fn(&[u8]) -> bool) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = entries
        .iter()
        .filter(|entry| matches(entry.file_name().as_bytes()))
        .filter(|entry| is_folder(entry))
        .map(DirEntry::path)
        .collect();
    folders.sort();
    folders
}

/// Add the subtitle files among `entries` named after `stem`, or all of
/// them.
fn collect(entries: &[DirEntry], stem: Option<&[u8]>, found: &mut Vec<Found>) {
    let mut files: Vec<(Vec<u8>, PathBuf)> = entries
        .iter()
        .map(|entry| (entry.file_name().into_vec(), entry))
        .filter(|(name, _)| {
            split_extension(name).is_some_and(|(base, _)| middle(base, stem).is_some())
        })
        .filter(|(_, entry)| is_file(entry))
        .map(|(name, entry)| (name, entry.path()))
        .collect();
    files.sort_by_cached_key(|(name, _)| lowercase(name));
    // VobSub is an `.idx` file and a `.sub` file; FFmpeg opens the `.idx`.
    let vobsubs: Vec<Vec<u8>> = files
        .iter()
        .filter_map(|(name, _)| split_extension(name))
        .filter(|(_, extension)| *extension == "idx")
        .map(|(base, _)| lowercase(base))
        .collect();
    for (name, path) in &files {
        let Some((base, extension)) = split_extension(name) else {
            continue;
        };
        if extension == "sub" && vobsubs.contains(&lowercase(base)) {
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
fn middle<'a>(base: &'a [u8], stem: Option<&[u8]>) -> Option<&'a [u8]> {
    let Some(stem) = stem else {
        return Some(base);
    };
    match strip_prefix_ignore_case(base, stem)? {
        b"" => Some(b""),
        rest => rest.strip_prefix(b"."),
    }
}

/// A subtitle file's name without its extension, and the extension, one
/// of `EXTENSIONS`; `None` for other files.
fn split_extension(name: &[u8]) -> Option<(&[u8], &'static str)> {
    let dot = name.iter().rposition(|&byte| byte == b'.')?;
    let (base, extension) = (&name[..dot], &name[dot + 1..]);
    let known = EXTENSIONS
        .iter()
        .find(|known| known.as_bytes().eq_ignore_ascii_case(extension))?;
    (!base.is_empty()).then_some((base, known))
}

fn strip_prefix_ignore_case<'a>(name: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let (head, rest) = name.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(rest)
}

/// `name` in lowercase, but for the bytes in it that aren't UTF-8, left as
/// they are: names that differ in those alone still do.
fn lowercase(name: &[u8]) -> Vec<u8> {
    let mut lower = Vec::with_capacity(name.len());
    for chunk in name.utf8_chunks() {
        lower.extend_from_slice(chunk.valid().to_lowercase().as_bytes());
        lower.extend_from_slice(chunk.invalid());
    }
    lower
}

impl Naming {
    /// Read the part of a file name between the video's name and the
    /// extension, such as `en.forced` or `2_English`; what isn't UTF-8 in
    /// it as replacement characters.
    fn parse(middle: &[u8]) -> Self {
        let middle = String::from_utf8_lossy(middle);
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

/// Returns the tracks of all subtitle files for the video at the path `video`.
///
/// The files beside the video come first. Each subtitle stream of a file is
/// one track, and has the index that it has in its file. A file that cannot be
/// read is left out, and the reason is written to the log.
///
/// This opens every file, which can take a while. Several files are opened at
/// once, each on its own thread.
pub fn tracks(video: &Path) -> Vec<Track> {
    let found = find(video);
    let mut tracks = Vec::new();
    for some in found.chunks(OPENED_AT_ONCE) {
        let opened: Vec<Result<Vec<Track>>> = std::thread::scope(|scope| {
            let opening: Vec<_> = some
                .iter()
                .map(|found| {
                    let carried = Hooked::carried();
                    let thread = std::thread::Builder::new()
                        .name("subtitle file".into())
                        .spawn_scoped(scope, move || {
                            carried();
                            found.tracks()
                        });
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

/// Returns the subtitle tracks of the file at `path`, which can have any name
/// and be in any folder.
///
/// If the name of the file starts with the name of `video`, only the rest of
/// it describes the tracks. Otherwise the whole name does. This opens the
/// file, which can take a while.
///
/// # Errors
///
/// Returns an error if the file cannot be read or has no subtitles that can be
/// decoded.
pub fn added(path: &Path, video: Option<&Path>) -> Result<Vec<Track>> {
    let name = path.file_name().unwrap_or_default().as_bytes();
    let base = split_extension(name).map_or_else(
        || path.file_stem().unwrap_or_default().as_bytes(),
        |(base, _)| base,
    );
    let stem = video.and_then(Path::file_stem).map(|stem| stem.as_bytes());
    let naming = middle(base, stem).or_else(|| middle(base, None));
    let found = Found {
        path: path.to_owned(),
        naming: naming.map(Naming::parse).unwrap_or_default(),
    };
    found.tracks()
}

impl Found {
    /// Returns the subtitle streams of the file as tracks, with the index that
    /// they have in the file.
    ///
    /// A VobSub index has one track for each language. A TTML file has one
    /// track, in the language that the file gives.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read or has no subtitles that
    /// can be decoded.
    pub fn tracks(&self) -> Result<Vec<Track>> {
        Hooked::opening(&self.path);
        if ttml::is_named(&self.path) {
            // Its start alone, as its language is on its root: as the
            // video opens, so are the files beside it.
            let bytes = subtitles::file::start(&self.path).context("reading it")?;
            let language = ttml::Document::language(&bytes).context("it isn't TTML")?;
            return Ok(vec![self.named(Track::ttml(language))]);
        }
        let input = open_file(&self.path, Dictionary::new()).context("FFmpeg can't read it")?;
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

/// The properties of a video that its subtitle files use.
#[derive(Clone, Debug, Default)]
pub struct Video {
    /// The coded size of the video in pixels. It is the canvas for bitmaps in
    /// a file that does not give a canvas size.
    pub canvas: Option<(u32, u32)>,
    /// The frame rate of the video. It is used for a file that gives its times
    /// in frames, but does not give a frame rate.
    pub frame_rate: Option<f64>,
    /// The fonts in the video file. They are used after the fonts in the
    /// subtitle file.
    pub fonts: Option<Arc<Fonts>>,
}

/// The whole content of a subtitle file, with a position for playback.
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

/// The next item of a subtitle file.
pub enum Due<'a> {
    /// A packet that must be decoded.
    Packet(&'a Packet),
    /// A cue that is ready to show.
    Cue(Cue),
}

impl Due<'_> {
    /// Calls `each` for every cue of this item.
    ///
    /// A packet is decoded with `decoder`. `offset` is the time in the
    /// timestamps of the file where the media starts. A cue that is ready is
    /// passed on unchanged.
    pub fn cues(self, decoder: &mut SubtitleDecoder, offset: f64, mut each: impl FnMut(Cue)) {
        match self {
            Self::Packet(packet) => decoder.decode(packet, offset, each),
            Self::Cue(cue) => each(cue),
        }
    }
}

impl SubtitleFile {
    /// Reads the subtitle stream `stream` of the file at `path`, and opens a
    /// decoder for it.
    ///
    /// `index` is the number of the track. `video` gives values that the file
    /// itself can leave out. The fonts of the file are used before the fonts
    /// of the video.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read, or if `stop` becomes
    /// `true` before the end.
    pub fn open(
        (path, stream): (&Path, usize),
        index: usize,
        video: &Video,
        stop: &AtomicBool,
    ) -> Result<(SubtitleDecoder, Self)> {
        Hooked::reading(path);
        if ttml::is_named(path) {
            return Ok((SubtitleDecoder::predecoded(index), Self::ttml(path)?));
        }
        let mut options = Dictionary::new();
        if let Some(frame_rate) = video.frame_rate {
            // MicroDVD's fallback, which it's otherwise timed at 23.976.
            options.set("subfps", &frame_rate.to_string());
        }
        let mut input = open_file(path, options).context("FFmpeg can't read it")?;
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
            return Ok((SubtitleDecoder::predecoded(index), file));
        }
        let (fonts, font_files) =
            Fonts::new(&ffmpeg_safe::attached_fonts(&input), video.fonts.clone());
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
        .with_font_files(font_files)
        .with_durations(ffmpeg_safe::has_durations(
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
        let bytes = subtitles::file::read(path).context("reading it")?;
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
        let bytes = subtitles::file::read(path).context("reading it")?;
        let text = SubtitleText::with_encoding(encoding).file(&bytes);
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

    /// Shifts all times, so that they count from `start`, a time in the
    /// timestamps of the file.
    ///
    /// This is for the subtitles of a video that are read as a whole. Their
    /// times then count from the start of the video.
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

    /// Returns the time in the timestamps of the file that counts as 0. Use it
    /// as the offset to decode packets.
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

    /// Moves to 30 seconds before `time`, so that cues that still show at
    /// `time` are found again.
    pub fn seek(&mut self, time: f64) {
        let before = |at: f64| at < time - LOOKBACK;
        self.next = match &self.held {
            Held::Packets(packets) => packets.partition_point(|(due, _)| before(*due)),
            Held::Cues(cues) => cues.partition_point(|(start, _, _)| before(*start)),
        };
    }

    /// Returns the next item if it is due by `until`, in seconds, and moves
    /// past it.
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

/// Reads the stream `stream` of the file at `path`, and returns the start and
/// end of each line in seconds.
///
/// The times count from `start`, a time in the timestamps of the file. The
/// list leaves out items that only clear the screen. A line without an end
/// ends when the next item starts.
///
/// # Errors
///
/// Returns an error if the file cannot be read, or if `stop` becomes `true`
/// before the end.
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

/// A subtitle file that a separate thread reads. The thread stops if this
/// value is dropped.
pub struct Reading {
    /// The number of the track.
    pub index: usize,
    read: Receiver<Loaded>,
    stop: Arc<AtomicBool>,
}

impl Reading {
    /// Starts to read the stream `stream` of the file at `path` as the track
    /// `index`.
    ///
    /// The times count from `start`, a time in the timestamps of the file. For
    /// a SAMI file, `class` selects the paragraphs of one language. The thread
    /// calls `done` when the result is ready, also after an error.
    ///
    /// # Errors
    ///
    /// Returns an error if the system cannot start a thread.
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
                    .map(|(decoder, file)| (decoder.with_class(class), file.starting_at(start)))
                    .with_context(|| format!("reading {}", path.display()));
                if sender.send(file).is_ok() {
                    done();
                }
            })
            .context("starting to read it")?;
        Ok(Self { index, read, stop })
    }

    /// Returns the decoder and the content of the file, or the error that
    /// stopped the reading.
    ///
    /// Returns `None` while the thread still reads. The result can be taken
    /// only once.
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

/// Returns the encoding of the text subtitle file at `path`, as a name for
/// iconv.
///
/// Returns `None` if FFmpeg does not have to convert the file. This is the
/// case for UTF-8, UTF-16 and formats that are not plain text. It also returns
/// `None` if the file cannot be read.
///
/// This reads up to 4 MiB of the file, so do not call it on the UI thread.
pub fn text_encoding(path: &Path) -> Option<&'static str> {
    let (_, extension) = split_extension(path.file_name()?.as_bytes())?;
    if UNTOLD_EXTENSIONS.contains(&extension) {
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

/// The hooks subtitle files call: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
type Hooked = Unhooked;
#[cfg(any(test, feature = "testing"))]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a test holds subtitle files at.
trait Hooks {
    /// The file at `path` is to be opened, for its tracks: at once.
    fn opening(_path: &Path) {}

    /// The file at `path` is to be read: at once.
    fn reading(_path: &Path) {}

    /// What a thread opening a file for this one does first: nothing.
    fn carried() -> impl FnOnce() + Send {
        || {}
    }
}

#[cfg(any(test, feature = "testing"))]
#[path = "tests/external_hooks.rs"]
pub mod hooks;

#[cfg(test)]
#[path = "tests/external.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/external_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/external_samples.rs"]
mod samples;
