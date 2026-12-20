//! The segments FFmpeg reads of an HLS stream whose versions the player
//! switches between (`versions`). Plays fetches them in FFmpeg's place,
//! one at a time as FFmpeg reads on, over FFmpeg's own protocols. Before
//! each segment of the version, the abr crate picks the version to fetch
//! it in. A segment of the version is timed for the abr crate, and held
//! till all of it came, so that one coming too slowly is dropped before
//! FFmpeg reads any of it, as dash.js drops one. Where FFmpeg asks for a
//! run of segments of one file at once, each is still fetched on its own.

use std::io::{self, Cursor, Read};
use std::sync::Arc;
use std::time::{Duration, Instant};

use abr::{Abr, Buffer, Fetch, Throughput};
use ffmpeg_next as ffmpeg;
use parking_lot::Mutex;

use super::fetch::Connection;
use super::media_playlist::MediaPlaylist;
use crate::clock::Time;

/// What a fetch gives up by: the player stopping, or a seek waiting.
pub(super) type Stop = Arc<dyn Fn() -> bool + Send + Sync>;

/// How much of a segment is read at once, at most: a piece, as the abr
/// crate times a fetch.
const PIECE: usize = 64 * 1024;

/// How often a wait for a live stream's server to list more looks whether
/// it is still wanted, as FFmpeg's does.
const WAIT_STEP: Duration = Duration::from_millis(100);

/// The network segments are fetched over.
pub(super) trait Network: Send + Sync {
    /// A connection to `url`, opened with `options` over the network's
    /// own, whose reads give up once `stop` says so.
    fn connect(
        &self,
        url: &str,
        options: &[(String, String)],
        stop: Stop,
    ) -> io::Result<Box<dyn Link>>;
}

/// A connection a segment comes over.
pub(super) trait Link: Send {
    /// Read what comes next into `buffer`: none at its end.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize>;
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
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let most = usize::try_from(self.left).map_or(buffer.len(), |left| left.min(buffer.len()));
        let read = self.link.read(&mut buffer[..most])?;
        self.left -= read as u64;
        Ok(read)
    }

    fn size(&self) -> Option<u64> {
        Some(self.left)
    }
}

/// The network as FFmpeg reaches it.
pub(super) struct Ffmpeg;

impl Network for Ffmpeg {
    fn connect(
        &self,
        url: &str,
        options: &[(String, String)],
        stop: Stop,
    ) -> io::Result<Box<dyn Link>> {
        let mut dictionary = ffmpeg_safe::network_options();
        for (key, value) in options {
            dictionary.set(key, value);
        }
        let connection = Connection::open(url, dictionary, move || stop()).map_err(io_error)?;
        Ok(Box::new(connection))
    }
}

impl<S: Fn() -> bool + Send> Link for Connection<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        Connection::read(self, buffer).map_err(io_error)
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

/// Which version to fetch, kept from one input of the stream to the next.
pub(super) struct Control {
    abr: Abr,
    throughput: Throughput,
    /// The bitrate of each version, lightest first.
    bitrates: Vec<u64>,
    /// It no longer switches: a version it switched to played otherwise.
    pub fixed: bool,
}

impl Control {
    /// For versions of `bitrates`, lightest first, starting at `start`.
    pub fn new(bitrates: Vec<u64>, start: usize) -> Option<Self> {
        Some(Self {
            abr: Abr::starting_at(&bitrates, start)?,
            throughput: Throughput::default(),
            bitrates,
            fixed: false,
        })
    }

    /// It seeked.
    pub fn seeked(&mut self) {
        self.abr.seeked();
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
    /// Reading `version` from each list's first segment.
    pub fn new(version: usize, lists: Vec<Listed>, streams_first: bool) -> Self {
        Self {
            version,
            reached: lists.iter().map(|list| list.first).collect(),
            lists,
            streams_first,
            ending: None,
        }
    }

    /// The number of the segment each rendition goes on from in the input
    /// that follows: the one after the last it started to read.
    pub fn renditions_on(&self) -> Vec<u64> {
        (self.lists.iter().zip(&self.reached))
            .skip(1)
            .map(|(list, &reached)| list.playlist.sequence_of(reached))
            .collect()
    }

    /// Whether it read any of each rendition: FFmpeg reads none of one
    /// whose streams it does not need.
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
    pub control: Mutex<Control>,
    /// What it plays, for the log.
    pub name: String,
}

impl Fetching {
    fn buffer(&self) -> Buffer {
        Buffer {
            ahead: (self.ahead)(),
            ended: false,
        }
    }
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

/// What an input reading `reading` serves FFmpeg in place of what FFmpeg
/// opens: its playlists, as cut, and their segments, fetched by Plays.
/// Anything else, as a key or a map, FFmpeg opens.
pub(super) fn serve(fetching: Arc<Fetching>, reading: Arc<Mutex<Reading>>) -> ffmpeg_safe::Serve {
    Box::new(move |url, options| {
        let (address, crypto) = match url.strip_prefix("crypto+") {
            Some(inner) => (inner, true),
            None => (url, false),
        };
        let number = |name: &str| option(options, name).and_then(|value| value.parse().ok());
        let state = reading.lock();
        if !crypto && let Some(list) = state.lists.iter().find(|list| list.url == url) {
            let text = list.playlist.cut(list.first);
            return Some(Box::new(Cursor::new(text.into_bytes())) as ffmpeg_safe::Reader);
        }
        let (list, first) = state.lists.iter().enumerate().find_map(|(at, listed)| {
            let found = listed.playlist.find(address, number("offset"));
            found.map(|segment| (at, segment))
        })?;
        let last = run_end(&state.lists[list].playlist, first, number("end_offset"));
        drop(state);
        Some(Box::new(Run {
            fetching: Arc::clone(&fetching),
            reading: Arc::clone(&reading),
            list,
            next: first,
            last,
            crypto,
            options: options
                .iter()
                .filter(|(key, _)| key != "offset" && key != "end_offset")
                .cloned()
                .collect(),
            coming: Coming::Next,
        }) as ffmpeg_safe::Reader)
    })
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
            .is_some_and(|(offset, length)| offset + length <= end);
        if !(segment.is_followed_by(next) && within) {
            break;
        }
        last += 1;
    }
    last
}

/// What FFmpeg reads in place of segments `next` to `last` of a list: each
/// fetched as FFmpeg reads on, unless the input ends first.
struct Run {
    fetching: Arc<Fetching>,
    reading: Arc<Mutex<Reading>>,
    /// The list the segments are of, in `Reading::lists`.
    list: usize,
    /// The next segment to fetch, and the last.
    next: usize,
    last: usize,
    /// FFmpeg decrypts them as they come.
    crypto: bool,
    /// What FFmpeg opens them with, but their bytes.
    options: Vec<(String, String)>,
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

impl Read for Run {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            match &mut self.coming {
                Coming::Ended => return Ok(0),
                Coming::Held(bytes) => match bytes.read(buffer)? {
                    0 => self.coming = Coming::Next,
                    read => return Ok(read),
                },
                Coming::Streaming(streaming) => match streaming.link.read(buffer)? {
                    0 => {
                        if let Some((segment, fetch, before)) = &streaming.timed {
                            fetched(&self.fetching, *segment, fetch, *before);
                        }
                        self.coming = Coming::Next;
                    }
                    read => {
                        if let Some((_, fetch, _)) = &mut streaming.timed {
                            fetch.piece(self.fetching.time.now(), read as u64);
                        }
                        return Ok(read);
                    }
                },
                Coming::Next => self.coming = self.start()?,
            }
        }
    }
}

impl Run {
    /// Start on the next segment, unless told to stop.
    fn start(&mut self) -> io::Result<Coming> {
        if self.next > self.last {
            return Ok(Coming::Ended);
        }
        if (self.fetching.stop)() {
            return Err(io_error(ffmpeg::Error::Exit));
        }
        let number = self.next;
        let plan = self.plan(number);
        if matches!(plan, Plan::End) {
            return Ok(Coming::Ended);
        }
        self.next += 1;
        let (segment, size) = {
            let reading = self.reading.lock();
            let listed = &reading.lists[self.list].playlist.segments[number];
            let segment = abr::Segment {
                version: reading.version,
                number: number as u64,
                duration: listed.duration,
            };
            (segment, listed.range.map(|(_, length)| length))
        };
        let before = self.fetching.buffer();
        let asked = self.fetching.time.now();
        let link = self.connect(number)?;
        let size = size.or_else(|| link.size());
        let fetch = Fetch::new(asked, size);
        Ok(match plan {
            Plan::Hold => self.hold(link, segment, fetch, before)?,
            Plan::Stream { timed } => Coming::Streaming(Streaming {
                link,
                timed: timed.then_some((segment, fetch, before)),
            }),
            Plan::End => Coming::Ended,
        })
    }

    /// What to do with segment `number`: the version's is picked first.
    fn plan(&self, number: usize) -> Plan {
        let (version, duration) = {
            let mut reading = self.reading.lock();
            if reading.ending.is_some() {
                return Plan::End;
            }
            if self.list != 0 || std::mem::take(&mut reading.streams_first) {
                reading.reached[self.list] = number + 1;
                return Plan::Stream {
                    timed: self.list == 0,
                };
            }
            let duration = reading.lists[0].playlist.segments[number].duration;
            (reading.version, duration)
        };
        let picked = self.pick(version, number, duration);
        let mut reading = self.reading.lock();
        if picked != version {
            reading.ending = Some(Ending {
                version: picked,
                at: number,
            });
            return Plan::End;
        }
        reading.reached[0] = number + 1;
        Plan::Hold
    }

    /// The version to fetch segment `number` of the version in, which
    /// plays for `duration` seconds, as the abr crate picks it.
    fn pick(&self, version: usize, number: usize, duration: f64) -> usize {
        let buffer = self.fetching.buffer();
        let now = self.fetching.time.now();
        let mut control = self.fetching.control.lock();
        if control.fixed {
            return version;
        }
        let Control {
            abr,
            throughput,
            bitrates,
            ..
        } = &mut *control;
        let pick = abr.pick(now, buffer, duration, throughput);
        if pick.version != version {
            let by = pick
                .by
                .map_or_else(|| "no rule".to_owned(), |rule| rule.to_string());
            log::info!(
                "{}: segment {number} in version {} of {} bit/s, as {by} picks, {:.1}s ahead",
                self.fetching.name,
                pick.version,
                bitrates[pick.version],
                buffer.ahead,
            );
        }
        pick.version
    }

    /// Segment `number`, connected to.
    fn connect(&self, number: usize) -> io::Result<Box<dyn Link>> {
        let (url, range) = {
            let reading = self.reading.lock();
            let segment = &reading.lists[self.list].playlist.segments[number];
            (segment.url.clone(), segment.range)
        };
        let url = if self.crypto {
            format!("crypto+{url}")
        } else {
            url
        };
        let mut options = self.options.clone();
        if let Some((offset, length)) = range {
            options.push(("offset".to_owned(), offset.to_string()));
            options.push(("end_offset".to_owned(), (offset + length).to_string()));
        }
        let stop = Arc::clone(&self.fetching.stop);
        let link = self.fetching.network.connect(&url, &options, stop)?;
        Ok(match range {
            Some((_, length)) => Box::new(Capped { link, left: length }),
            None => link,
        })
    }

    /// All of `segment` of the version, read from `link` as `fetch` times
    /// it, `before` ahead as it was asked for; or none, if it comes too
    /// slowly, and the input ends where it was to start.
    fn hold(
        &mut self,
        mut link: Box<dyn Link>,
        segment: abr::Segment,
        mut fetch: Fetch,
        before: Buffer,
    ) -> io::Result<Coming> {
        let size = fetch.size().and_then(|size| usize::try_from(size).ok());
        let mut body = Vec::with_capacity(size.unwrap_or(0));
        let mut piece = vec![0; PIECE];
        loop {
            let read = link.read(&mut piece)?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&piece[..read]);
            let now = self.fetching.time.now();
            fetch.piece(now, read as u64);
            let buffer = self.fetching.buffer();
            let dropped = {
                let mut control = self.fetching.control.lock();
                let fixed = control.fixed;
                (!fixed)
                    .then(|| control.abr.abandon(now, segment, &fetch, buffer))
                    .flatten()
            };
            if let Some(version) = dropped {
                log::info!(
                    "{}: segment {} dropped, coming too slowly, for version {version}",
                    self.fetching.name,
                    segment.number,
                );
                self.reading.lock().ending = Some(Ending {
                    version,
                    at: segment.number as usize,
                });
                return Ok(Coming::Ended);
            }
        }
        fetched(&self.fetching, segment, &fetch, before);
        Ok(Coming::Held(Cursor::new(body)))
    }
}

/// `segment` of the version came, as `fetch` timed it, `before` ahead as
/// it was asked for: the abr crate is told, and the throughput measured.
fn fetched(fetching: &Fetching, segment: abr::Segment, fetch: &Fetch, before: Buffer) {
    let now = fetching.time.now();
    let mut control = fetching.control.lock();
    control.abr.fetched(now, segment, fetch, before);
    if let Some(sample) = fetch.sample() {
        control.throughput.add(sample);
    }
}

#[cfg(test)]
#[path = "tests/segments.rs"]
mod tests;
