//! Downloads the segments of an HLS stream for FFmpeg.
//!
//! FFmpeg asks for one segment after another, and Plays downloads them with
//! the protocols of FFmpeg. If the player switches between versions of the
//! stream (`versions`), the `abr` crate chooses the version before each
//! segment. It uses the time that earlier segments took.
//!
//! A segment is normally held back until it is complete. If it comes too
//! slowly, it can then be dropped before FFmpeg reads any of it. A segment of
//! more than `HELD` bytes is passed on while the rest still arrives.
//!
//! A stream that is opened many times, such as for a cast, is read in one
//! version. Its segments are passed on as they arrive, and are kept for a
//! while for the next reader (`downloads`).

use std::fs::File;
use std::io::{self, Cursor, Read as _, Seek as _, SeekFrom};
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use abr::{Abr, Buffer, Fetch, Throughput};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{Connection, Serve, Served};
use hls::MediaPlaylist;

use super::downloads::{Connect, Downloads};
use super::fetch::{Fetched, fetch};
use super::media_playlist::cut;
use crate::certificates::Certificates;
use crate::clock::Time;

/// What a fetch gives up by: the player stopping, or a seek waiting.
pub(super) type Stop = Arc<dyn Fn() -> bool + Send + Sync>;

/// How much of a segment is read at once, at most: a piece, as the abr
/// crate times a fetch.
pub(super) const PIECE: usize = 64 * 1024;

/// The most of a segment held till more came: about a minute of a 4K
/// stream. A whole film can be one segment, and how long one is said to be
/// may be anything.
pub(super) const HELD: usize = 64 << 20;

/// How often a wait for a live stream's server to list more looks whether
/// it is still wanted, as FFmpeg's does.
pub(super) const WAIT_STEP: Duration = Duration::from_millis(100);

/// The network segments are fetched over.
pub(super) trait Network: Send + Sync {
    /// A connection to `url`, opened with `options` over the network's
    /// own, given up once `stop` says so.
    fn connect(
        &self,
        url: &str,
        options: &[(String, String)],
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Box<dyn Link>>;

    /// The playlist at `url`, read whole, and where it came from; `None` if
    /// it holds more than `limit` bytes. Reads give up once `stop` says so.
    fn fetch(
        &self,
        url: &str,
        limit: usize,
        stop: &dyn Fn() -> bool,
    ) -> anyhow::Result<Option<Fetched>>;
}

/// A connection a segment comes over.
pub(super) trait Link: Send {
    /// Read what comes next into `buffer`: none at its end. It gives up once
    /// `stop` says so.
    fn read(&mut self, buffer: &mut [u8], stop: &dyn Fn() -> bool) -> io::Result<usize>;
    /// How many bytes it has, when it says.
    fn size(&self) -> Option<u64>;
}

/// A segment's bytes, read from a link to more: no further than `left`
/// bytes more. A server may send past the end of the range asked for, and
/// FFmpeg reads no further either.
struct Capped {
    link: Box<dyn Link>,
    left: u64,
}

impl Link for Capped {
    fn read(&mut self, buffer: &mut [u8], stop: &dyn Fn() -> bool) -> io::Result<usize> {
        let most = usize::try_from(self.left).map_or(buffer.len(), |left| left.min(buffer.len()));
        let read = self.link.read(&mut buffer[..most], stop)?;
        self.left -= read as u64;
        Ok(read)
    }

    fn size(&self) -> Option<u64> {
        Some(self.left)
    }
}

/// The network as FFmpeg reaches it, each server that proves itself with one
/// of these certificates.
#[derive(Default)]
pub(super) struct Ffmpeg(pub Certificates);

impl Network for Ffmpeg {
    fn connect(
        &self,
        url: &str,
        options: &[(String, String)],
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Box<dyn Link>> {
        let mut dictionary = ffmpeg_safe::network_options();
        for (key, value) in options {
            dictionary.set(key, value);
        }
        let certificate = self.0.of(url);
        let connection =
            Connection::open(url.as_bytes(), certificate, dictionary, stop).map_err(io_error)?;
        Ok(Box::new(connection))
    }

    fn fetch(
        &self,
        url: &str,
        limit: usize,
        stop: &dyn Fn() -> bool,
    ) -> anyhow::Result<Option<Fetched>> {
        let options = ffmpeg_safe::network_options();
        fetch(url, self.0.of(url), options, limit, stop)
    }
}

/// Files on disk, as an HLS playlist on disk reaches them: what a `file:`
/// address names, read from the byte FFmpeg asks for, and nothing else.
pub(super) struct Files;

impl Network for Files {
    fn connect(
        &self,
        url: &str,
        options: &[(String, String)],
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Box<dyn Link>> {
        let offset: u64 = option(options, "offset")
            .map_or(Ok(0), str::parse)
            .map_err(io::Error::other)?;
        let Some(inner) = url.strip_prefix("crypto+") else {
            let mut file = File::open(file_path(url)?)?;
            let size = file.metadata()?.len().saturating_sub(offset);
            file.seek(SeekFrom::Start(offset))?;
            return Ok(Box::new(OnDisk { file, size }));
        };
        // Each part of a file is encrypted on its own, from its start.
        if offset > 0 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("{url}: Plays reads no encrypted part of a file"),
            ));
        }
        // By the bytes of its path, which needn't be UTF-8.
        let mut address = b"crypto:".to_vec();
        address.extend_from_slice(file_path(inner)?.as_os_str().as_bytes());
        let mut dictionary = ffmpeg::Dictionary::new();
        dictionary.set("protocol_whitelist", ffmpeg_safe::FILE_PROTOCOLS);
        for (key, value) in options
            .iter()
            .filter(|(key, _)| key != "offset" && key != "end_offset")
        {
            dictionary.set(key, value);
        }
        let connection = Connection::open(&address, None, dictionary, stop).map_err(io_error)?;
        Ok(Box::new(connection))
    }

    fn fetch(
        &self,
        url: &str,
        limit: usize,
        _: &dyn Fn() -> bool,
    ) -> anyhow::Result<Option<Fetched>> {
        let mut body = Vec::new();
        let limited = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
        File::open(file_path(url)?)?
            .take(limited)
            .read_to_end(&mut body)?;
        let location = url.to_owned();
        Ok((body.len() <= limit).then_some(Fetched { body, location }))
    }
}

/// The file the `file:` address `url` names.
fn file_path(url: &str) -> io::Result<PathBuf> {
    (url::Url::parse(url).ok())
        .filter(|parsed| parsed.scheme() == "file")
        .and_then(|parsed| parsed.to_file_path().ok())
        .ok_or_else(|| no_file(url))
}

/// The error of `url`, read as a file it does not name.
fn no_file(url: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, format!("{url} names no file"))
}

/// A file on disk, read on from where it was opened: `size` bytes more.
struct OnDisk {
    file: File,
    size: u64,
}

impl Link for OnDisk {
    fn read(&mut self, buffer: &mut [u8], _: &dyn Fn() -> bool) -> io::Result<usize> {
        self.file.read(buffer)
    }

    fn size(&self) -> Option<u64> {
        Some(self.size)
    }
}

impl Link for Connection {
    fn read(&mut self, buffer: &mut [u8], stop: &dyn Fn() -> bool) -> io::Result<usize> {
        Connection::read(self, buffer, stop).map_err(io_error)
    }

    fn size(&self) -> Option<u64> {
        Connection::size(self)
    }
}

/// `err`, as `io` says it: FFmpeg hands an OS's error back as its own.
fn io_error(err: ffmpeg::Error) -> io::Error {
    match err {
        ffmpeg::Error::Other { errno } => io::Error::from_raw_os_error(errno),
        err => io::Error::other(err),
    }
}

/// The error of a read told to stop.
pub(super) fn stopped() -> io::Error {
    io_error(ffmpeg::Error::Exit)
}

/// Which version to fetch, handed from one input of the stream to the next.
#[derive(Clone)]
pub(super) struct Control {
    abr: Abr,
    throughput: Throughput,
    /// The bitrate of each version, lightest first.
    bitrates: Vec<u64>,
    /// It no longer switches: a version it switched to played otherwise.
    pub fixed: bool,
}

impl Control {
    /// Creates the control for versions with the given bitrates, from the
    /// lowest to the highest.
    ///
    /// `start` is the index of the first version to read. With only one
    /// version, the control never switches. Returns `None` if the versions
    /// cannot be used.
    pub fn new(bitrates: Vec<u64>, start: usize) -> Option<Self> {
        Some(Self {
            abr: Abr::starting_at(&bitrates, start)?,
            throughput: Throughput::default(),
            fixed: bitrates.len() < 2,
            bitrates,
        })
    }

    /// Tells the control that the player moved to another position.
    pub fn seeked(&mut self) {
        self.abr.seeked();
    }

    /// The version to fetch segment `number` of `version` in, which plays for
    /// `duration` seconds, as the abr crate picks it.
    fn pick(&mut self, fetching: &Fetching, version: usize, number: usize, duration: f64) -> usize {
        if self.fixed {
            return version;
        }
        let (now, buffer) = (fetching.time.now(), fetching.buffer());
        let pick = (self.abr).pick(now, buffer, duration, &self.throughput);
        if pick.version != version {
            let by = pick
                .by
                .map_or_else(|| "no rule".to_owned(), |rule| rule.to_string());
            log::info!(
                "{}: segment {number} in version {} of {} bit/s, as {by} picks, {:.1}s ahead",
                fetching.name,
                pick.version,
                self.bitrates[pick.version],
                buffer.ahead,
            );
        }
        pick.version
    }

    /// The version to go on in where `segment`, as `fetch` timed it till
    /// `now`, comes too slowly for what `buffer` has ahead.
    fn abandon(
        &mut self,
        now: Instant,
        segment: abr::Segment,
        fetch: &Fetch,
        buffer: Buffer,
    ) -> Option<usize> {
        if self.fixed {
            return None;
        }
        self.abr.abandon(now, segment, fetch, buffer)
    }

    /// `segment` came, as `fetch` timed it, `before` ahead as it was asked
    /// for: the abr crate is told, and the throughput measured.
    fn fetched(&mut self, now: Instant, segment: abr::Segment, fetch: &Fetch, before: Buffer) {
        self.abr.fetched(now, segment, fetch, before);
        if let Some(sample) = fetch.sample() {
            self.throughput.add(sample);
        }
    }
}

/// What one input of the stream reads.
pub(super) struct Reading {
    /// The version it reads.
    pub version: usize,
    /// The playlists it reads: the version's first, then its renditions'.
    pub lists: Vec<Listed>,
    /// In each list, the segment after the last one it started to read.
    pub reached: Vec<usize>,
    /// The first segment of the version it reads is handed on as it comes:
    /// as it starts and after a seek, to play as soon as it can.
    pub streams_first: bool,
    /// Where it ends, so that the input that follows it goes on from there.
    pub ending: Option<Ending>,
}

impl Reading {
    /// Creates the state for reading `version`, from the first segment of each
    /// playlist.
    ///
    /// If `streams_first` is `true`, the first segment is passed on while it
    /// arrives, so that playback starts sooner.
    pub fn new(version: usize, lists: Vec<Listed>, streams_first: bool) -> Self {
        Self {
            version,
            reached: lists.iter().map(|list| list.first).collect(),
            lists,
            streams_first,
            ending: None,
        }
    }

    /// Returns the version that is read after this input: the one it ends for,
    /// if it ends.
    pub fn goes_on_in(&self) -> usize {
        self.ending.map_or(self.version, |ending| ending.version)
    }

    /// Returns the number of the segment where each rendition continues in the
    /// next input.
    ///
    /// A rendition is a separate audio or subtitle playlist. The number is the
    /// one after the last segment that was started.
    pub fn renditions_on(&self) -> Vec<u64> {
        (self.lists.iter().zip(&self.reached))
            .skip(1)
            .map(|(list, &reached)| list.playlist.sequence_of(reached))
            .collect()
    }

    /// Returns for each rendition whether any of its segments was read.
    ///
    /// FFmpeg does not read a rendition if it does not need its streams.
    pub fn renditions_read(&self) -> Vec<bool> {
        (self.lists.iter().zip(&self.reached))
            .skip(1)
            .map(|(list, &reached)| reached > list.first)
            .collect()
    }
}

/// A playlist an input reads.
pub(super) struct Listed {
    /// Its address, made whole: what FFmpeg asks for.
    pub url: String,
    pub playlist: Arc<MediaPlaylist>,
    /// Its first segment FFmpeg reads: where it is cut.
    pub first: usize,
}

/// Where an input ends: the version the input that follows reads, and the
/// segment of it that input starts at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ending {
    pub version: usize,
    pub at: usize,
}

/// What the inputs of a stream share as they fetch its segments.
pub(super) struct Fetching {
    pub network: Arc<dyn Network>,
    pub time: Time,
    /// How many seconds are read ahead of where it plays.
    pub ahead: Arc<dyn Fn() -> f64 + Send + Sync>,
    pub stop: Stop,
    /// Wait till then, or till `stop` says to: for a live stream's server
    /// to list more.
    pub wait: Arc<dyn Fn(Instant) + Send + Sync>,
    /// The most bytes of a segment held: `HELD`, but in tests.
    pub held: usize,
    /// Where what's fetched is kept for the stream's other opens, where it
    /// has some.
    pub downloads: Option<Arc<Downloads>>,
    /// What it plays, for the log.
    pub name: String,
    /// The first thing that wouldn't come, and why. FFmpeg passes over a
    /// segment that it can't read, and says nothing.
    pub missed: OnceLock<String>,
}

impl Fetching {
    /// Note that something wouldn't come because of `why`, unless it was told
    /// to stop.
    pub fn miss(&self, why: impl std::fmt::Display) {
        if !(self.stop)() {
            self.missed.get_or_init(|| why.to_string());
        }
    }

    fn buffer(&self) -> Buffer {
        Buffer {
            ahead: (self.ahead)(),
            ended: false,
        }
    }

    /// `url`, opened with `options` and read no further than `length` bytes
    /// where it's said: over the network, or from `downloads` where it's
    /// kept there.
    fn connect(
        &self,
        url: String,
        options: Vec<(String, String)>,
        length: Option<u64>,
        downloads: Option<&Arc<Downloads>>,
    ) -> io::Result<Box<dyn Link>> {
        let network = Arc::clone(&self.network);
        let Some(downloads) = downloads else {
            return capped(&*network, &url, &options, length, &*self.stop);
        };
        let key = (url.clone(), options.clone());
        let connect: Connect =
            Box::new(move |stop| capped(&*network, &url, &options, length, stop));
        Ok(downloads.link(&key.0, &key.1, connect))
    }
}

/// A connection over `network` to `url`, opened with `options`, read no
/// further than `length` bytes where it's said.
fn capped(
    network: &dyn Network,
    url: &str,
    options: &[(String, String)],
    length: Option<u64>,
    stop: &dyn Fn() -> bool,
) -> io::Result<Box<dyn Link>> {
    let link = network.connect(url, options, stop)?;
    Ok(match length {
        Some(left) => Box::new(Capped { link, left }),
        None => link,
    })
}

/// Wait on `time` till `until`, or till `stop` says to.
pub(super) fn wait_until(time: &Time, until: Instant, stop: &dyn Fn() -> bool) {
    loop {
        let left = until.saturating_duration_since(time.now());
        if left.is_zero() || stop() {
            return;
        }
        std::thread::sleep(left.min(WAIT_STEP));
    }
}

/// What one input of a stream reads, which serves FFmpeg in place of what
/// FFmpeg opens: its playlists, as cut, their segments, fetched by Plays, and
/// the maps and keys they name, fetched by Plays as FFmpeg asks for them.
/// Anything else FFmpeg opens.
///
/// The input owns it, and what switches between inputs looks at it between two
/// reads.
pub(super) struct Serving {
    pub fetching: Arc<Fetching>,
    pub reading: Reading,
    pub control: Control,
}

impl Serve for Serving {
    type Reader = Reader;

    fn serve(&mut self, url: &str, options: &[(String, String)]) -> Option<Served<Reader>> {
        let (address, crypto) = match url.strip_prefix("crypto+") {
            Some(inner) => (inner, true),
            None => (url, false),
        };
        let number = |name: &str| option(options, name).and_then(|value| value.parse().ok());
        let lists = &self.reading.lists;
        // A live stream's opens go on from one another, reading none twice.
        let ends = lists.first().is_some_and(|list| list.playlist.ended);
        let downloads = self.fetching.downloads.clone().filter(|_| ends);
        if !crypto && let Some(list) = lists.iter().find(|list| list.url == url) {
            let text = cut(&list.playlist, list.first);
            return Some(Reader::Listed(Cursor::new(text.into_bytes())).into());
        }
        // Where FFmpeg reads from in what it opens, as it seeks there in a
        // file.
        let at = number("offset").unwrap_or(0);
        let found = lists.iter().enumerate().find_map(|(at, listed)| {
            let found = listed.playlist.find(address, number("offset"));
            found.map(|segment| (at, segment))
        });
        let Some((list, first)) = found else {
            let named = (lists.iter()).any(|listed| names(&listed.playlist, address));
            return named.then(|| Served {
                reader: Reader::Named(Named {
                    url: url.to_owned(),
                    options: options.to_vec(),
                    downloads,
                    link: None,
                }),
                at,
            });
        };
        let run = Run {
            list,
            next: first,
            last: run_end(&lists[list].playlist, first, number("end_offset")),
            crypto,
            options: options
                .iter()
                .filter(|(key, _)| key != "offset" && key != "end_offset")
                .cloned()
                .collect(),
            downloads,
            coming: Coming::Next,
        };
        Some(Served {
            reader: Reader::Run(Box::new(run)),
            at,
        })
    }

    fn read(&mut self, reader: &mut Reader, buffer: &mut [u8]) -> io::Result<usize> {
        let read = match reader {
            Reader::Listed(text) => text.read(buffer),
            Reader::Named(named) => named.deliver(&self.fetching, buffer),
            Reader::Run(run) => run.deliver(self, buffer),
        };
        read.inspect_err(|err| self.fetching.miss(err))
    }
}

/// What FFmpeg reads in place of one address.
pub(super) enum Reader {
    /// A playlist, as cut.
    Listed(Cursor<Vec<u8>>),
    /// A map or a key.
    Named(Named),
    /// Segments.
    Run(Box<Run>),
}

/// Whether `playlist` names `address` as a segment's map or key.
fn names(playlist: &MediaPlaylist, address: &str) -> bool {
    playlist.segments.iter().any(|segment| {
        let map = segment
            .map
            .as_ref()
            .is_some_and(|map| map.url.as_str() == address);
        let key =
            (segment.key.as_ref()).is_some_and(|key| key.attributes.get("URI") == Some(address));
        map || key
    })
}

/// A map or a key a playlist names, as FFmpeg reads it: fetched over the
/// network as FFmpeg would fetch it, connected to as FFmpeg first reads.
pub(super) struct Named {
    url: String,
    /// What FFmpeg opens it with, its bytes too.
    options: Vec<(String, String)>,
    /// Where it's kept, if it is.
    downloads: Option<Arc<Downloads>>,
    link: Option<Box<dyn Link>>,
}

impl Named {
    /// What came next of it, in `buffer`, as `fetching` fetches it.
    fn deliver(&mut self, fetching: &Fetching, buffer: &mut [u8]) -> io::Result<usize> {
        let link = match &mut self.link {
            Some(link) => link,
            None => {
                let number = |name: &str| {
                    option(&self.options, name).and_then(|value| value.parse::<u64>().ok())
                };
                let length = (number("offset").zip(number("end_offset")))
                    .map(|(offset, end)| end.saturating_sub(offset));
                let link = fetching.connect(
                    self.url.clone(),
                    self.options.clone(),
                    length,
                    self.downloads.as_ref(),
                )?;
                self.link.insert(link)
            }
        };
        link.read(buffer, &*fetching.stop)
    }
}

/// The value of option `name` of `options`.
fn option<'a>(options: &'a [(String, String)], name: &str) -> Option<&'a str> {
    options
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// The last segment of the run FFmpeg asks for from segment `first` of
/// `playlist`, its bytes ending at `end`: each that follows on in the same
/// file, as FFmpeg reads on, within `end`.
fn run_end(playlist: &MediaPlaylist, first: usize, end: Option<u64>) -> usize {
    let Some(end) = end else {
        return first;
    };
    let mut last = first;
    while let (Some(segment), Some(next)) =
        (playlist.segments.get(last), playlist.segments.get(last + 1))
    {
        let within = next
            .range
            .is_some_and(|(offset, length)| offset.saturating_add(length) <= end);
        if !(segment.is_followed_by(next) && within) {
            break;
        }
        last += 1;
    }
    last
}

/// What FFmpeg reads in place of segments `next` to `last` of a list: each
/// fetched as FFmpeg reads on, unless the input ends first.
pub(super) struct Run {
    /// The list the segments are of, in `Reading::lists`.
    list: usize,
    /// The next segment to fetch, and the last.
    next: usize,
    last: usize,
    /// FFmpeg decrypts them as they come.
    crypto: bool,
    /// What FFmpeg opens them with, but their bytes.
    options: Vec<(String, String)>,
    /// Where they're kept, if they are.
    downloads: Option<Arc<Downloads>>,
    coming: Coming,
}

/// The segment a run reads.
enum Coming {
    /// The next is to be fetched.
    Next,
    /// One held till all of it came, as FFmpeg reads it.
    Held(Cursor<Vec<u8>>),
    /// One handed on as it comes.
    Streaming(Streaming),
    /// None more: the run or the input ended.
    Ended,
}

/// A segment handed on as it comes; timed if it is of the version.
struct Streaming {
    /// What was held of it before, not yet read.
    held: Cursor<Vec<u8>>,
    link: Box<dyn Link>,
    timed: Option<(abr::Segment, Fetch, Buffer)>,
}

/// What to do with a segment, before it is fetched.
enum Plan {
    /// Nothing: the input ends before it.
    End,
    /// Hand it on as it comes, timed if it is of the version.
    Stream { timed: bool },
    /// Hold it till all of it came.
    Hold,
}

impl Run {
    /// What came next of its segments, in `buffer`, for the input that reads
    /// `from`.
    fn deliver(&mut self, from: &mut Serving, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            match &mut self.coming {
                Coming::Ended => return Ok(0),
                Coming::Held(bytes) => match bytes.read(buffer)? {
                    0 => self.coming = Coming::Next,
                    read => return Ok(read),
                },
                Coming::Streaming(streaming) if !streaming.held.get_ref().is_empty() => {
                    match streaming.held.read(buffer)? {
                        0 => streaming.held = Cursor::default(),
                        read => return Ok(read),
                    }
                }
                Coming::Streaming(streaming) => {
                    match streaming.link.read(buffer, &*from.fetching.stop)? {
                        0 => {
                            if let Some((segment, fetch, before)) = &streaming.timed {
                                let now = from.fetching.time.now();
                                from.control.fetched(now, *segment, fetch, *before);
                            }
                            self.coming = Coming::Next;
                        }
                        read => {
                            if let Some((_, fetch, _)) = &mut streaming.timed {
                                fetch.piece(from.fetching.time.now(), read as u64);
                            }
                            return Ok(read);
                        }
                    }
                }
                Coming::Next => self.coming = self.start(from)?,
            }
        }
    }

    /// Start on the next segment, unless told to stop.
    fn start(&mut self, from: &mut Serving) -> io::Result<Coming> {
        if self.next > self.last {
            return Ok(Coming::Ended);
        }
        if (from.fetching.stop)() {
            return Err(stopped());
        }
        let number = self.next;
        let plan = self.plan(from, number);
        if matches!(plan, Plan::End) {
            return Ok(Coming::Ended);
        }
        self.next += 1;
        let listed = &from.reading.lists[self.list].playlist.segments[number];
        let segment = abr::Segment {
            version: from.reading.version,
            number: number as u64,
            duration: listed.duration,
        };
        let before = from.fetching.buffer();
        let asked = from.fetching.time.now();
        let link = self.connect(&from.fetching, listed)?;
        let size = (listed.range.map(|(_, length)| length)).or_else(|| link.size());
        let fetch = Fetch::new(asked, size);
        Ok(match plan {
            Plan::Hold => hold(from, link, segment, fetch, before)?,
            Plan::Stream { timed } => Coming::Streaming(Streaming {
                held: Cursor::default(),
                link,
                timed: timed.then_some((segment, fetch, before)),
            }),
            Plan::End => Coming::Ended,
        })
    }

    /// What to do with segment `number`: the version's is picked first.
    fn plan(&self, from: &mut Serving, number: usize) -> Plan {
        let reading = &mut from.reading;
        if reading.ending.is_some() {
            return Plan::End;
        }
        // Kept for other opens, it's read in one version, so none is
        // dropped.
        let kept = self.downloads.is_some();
        if self.list != 0 || std::mem::take(&mut reading.streams_first) || kept {
            reading.reached[self.list] = number + 1;
            return Plan::Stream {
                timed: self.list == 0 && !kept,
            };
        }
        let duration = reading.lists[0].playlist.segments[number].duration;
        let picked = (from.control).pick(&from.fetching, reading.version, number, duration);
        if picked != reading.version {
            reading.ending = Some(Ending {
                version: picked,
                at: number,
            });
            return Plan::End;
        }
        reading.reached[0] = number + 1;
        Plan::Hold
    }

    /// The segment `listed`, connected to as `fetching` does.
    fn connect(&self, fetching: &Fetching, listed: &hls::Segment) -> io::Result<Box<dyn Link>> {
        let url = if self.crypto {
            format!("crypto+{}", listed.url)
        } else {
            listed.url.to_string()
        };
        let mut options = self.options.clone();
        if let Some((offset, length)) = listed.range {
            options.push(("offset".to_owned(), offset.to_string()));
            options.push((
                "end_offset".to_owned(),
                offset.saturating_add(length).to_string(),
            ));
        }
        let length = listed.range.map(|(_, length)| length);
        fetching.connect(url, options, length, self.downloads.as_ref())
    }
}

/// All of `segment` of the version, read from `link` as `fetch` times it,
/// `before` ahead as it was asked for; or as much as is held, the rest to
/// come as it's read; or none, if it comes too slowly, and the input that
/// reads `from` ends where it was to start.
fn hold(
    from: &mut Serving,
    mut link: Box<dyn Link>,
    segment: abr::Segment,
    mut fetch: Fetch,
    before: Buffer,
) -> io::Result<Coming> {
    let fetching = &from.fetching;
    let most = fetching.held;
    let size = fetch.size().unwrap_or(0);
    let mut body = Vec::with_capacity(usize::try_from(size).unwrap_or(most).min(most));
    let mut piece = vec![0; PIECE];
    loop {
        if body.len() >= most {
            return Ok(Coming::Streaming(Streaming {
                held: Cursor::new(body),
                link,
                timed: Some((segment, fetch, before)),
            }));
        }
        let left = piece.len().min(most - body.len());
        let read = link.read(&mut piece[..left], &*fetching.stop)?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&piece[..read]);
        let now = fetching.time.now();
        fetch.piece(now, read as u64);
        let buffer = fetching.buffer();
        if let Some(version) = from.control.abandon(now, segment, &fetch, buffer) {
            log::info!(
                "{}: segment {} dropped, coming too slowly, for version {version}",
                fetching.name,
                segment.number,
            );
            from.reading.ending = Some(Ending {
                version,
                at: segment.number as usize,
            });
            return Ok(Coming::Ended);
        }
    }
    let now = fetching.time.now();
    from.control.fetched(now, segment, &fetch, before);
    Ok(Coming::Held(Cursor::new(body)))
}

#[cfg(test)]
#[path = "tests/segments.rs"]
mod tests;
