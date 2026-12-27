//! The loader, which fetches media as a streaming device does.
//!
//! The loader fetches media ahead of the playback position, within the speed
//! limit of the emulated network. It also keeps the playback position.
//!
//! For HLS, the loader reads the versions in the master playlist, as an Apple
//! TV does. It then fetches the segments of one version, and the cues of the
//! subtitles. The [`abr`] crate selects the version in the same way as the
//! dash.js player. If a segment arrives too slowly, the loader drops it and
//! changes to a lighter version.
//!
//! A file is fetched in ranges. If the server does not support ranges, the
//! file is read as one stream.
//!
//! The loader works in turns. A call of [`Loader::turn`] gives it the current
//! time, and the result says when the next turn is due. The thread of a player
//! uses the time of its clock, and a test uses its own time.
//!
//! The loader puts the fetched data in a buffer for the decoder. Bytes of a
//! file that the decoder waits for are fetched first, and data far behind the
//! playback position is removed. Playback starts after the first output of the
//! decoder.
//!
//! The bytes per second of a film are not constant. The loader therefore uses
//! the progress of the decoder to find the time at which the bytes of a file
//! play.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use abr::{Abr, Throughput};
use hls::MediaPlaylist as Media;
use url::Url;

use crate::buffer::{self, Buffer, Decoded, Place};
use crate::fetch::{self, Body, Client, Error, Fetched};
use crate::speed::{Limit, Set};

/// The time to fetch ahead of the playback position, in seconds.
pub const AHEAD: f64 = 30.0;
/// The loaded time ahead, in seconds, at which playback is likely to continue
/// without a pause at any throughput.
pub const LIKELY: f64 = 10.0;
/// The loaded time ahead, in seconds, that playback needs to continue after it
/// waited for data.
pub const ENOUGH: f64 = 2.0;
/// The number of tries before a fetch fails for good.
pub const TRIES: u32 = 3;
/// The delay before a failed fetch is tried again.
pub const RETRY: Duration = Duration::from_secs(1);
/// The largest number of fetches in [`Playback::fetches`].
pub const LISTED: usize = 50;
/// The failure text of a segment that was dropped for a lighter version.
pub const DROPPED: &str = "dropped, too slow";
/// The time behind the playback position for which loaded data is kept, in
/// seconds.
pub const BEHIND: f64 = 60.0;
/// How fast a file it's told no length of plays: bytes a second.
const FILE_RATE: f64 = 1_000_000.0;
/// How much of a stream is decoded, in seconds, before how fast it plays
/// goes by that.
const STREAM_KNOWN: f64 = 10.0;
/// How much of a file a range fetches: as long as plays in this many
/// seconds, within `RANGE_BYTES`.
const RANGE_SECONDS: f64 = 4.0;
const RANGE_BYTES: (u64, u64) = (256 * 1024, 16 * 1024 * 1024);

/// The position where playback starts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Start {
    /// A position in seconds.
    Seconds(f64),
    /// A share of the duration, from 0 to 1.
    Share(f64),
}

/// The time of the next turn of a loader.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Next {
    /// Immediately.
    Now,
    /// At this time, or earlier after a command.
    At(Instant),
    /// Only after a command: a seek, a new rate, or a change of the network.
    Told,
}

/// The playback position at one moment, and how it changes from there.
///
/// Playback continues from `position` at `rate`, until the loaded data ends.
/// While `waiting` is `true`, the position does not change.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Playhead {
    /// The position at the time `since`, in seconds.
    pub position: f64,
    /// The time at which playback was at `position`.
    pub since: Instant,
    /// The playback rate that was asked for. 1 is normal speed, and 0 is a
    /// pause.
    pub rate: f64,
    /// Whether playback waits for more data. This is the case at the start,
    /// after a seek, and when the loaded data runs out.
    pub waiting: bool,
}

impl Playhead {
    fn new(position: f64, rate: f64, now: Instant) -> Self {
        Self {
            position,
            since: now,
            rate,
            waiting: true,
        }
    }

    /// Returns the position at `now`, in seconds.
    ///
    /// `end` is the position where the loaded data ends. The result is not
    /// after it, except when playback already started after it.
    pub fn at(&self, now: Instant, end: f64) -> f64 {
        if self.waiting || self.rate <= 0.0 {
            return self.position;
        }
        if self.reaches(end).is_some_and(|reached| now >= reached) {
            return end;
        }
        let played = now.saturating_duration_since(self.since).as_secs_f64() * self.rate;
        (self.position + played).min(end.max(self.position))
    }

    /// When it reaches `end`, playing on: none if it doesn't.
    fn reaches(&self, end: f64) -> Option<Instant> {
        if self.waiting || self.rate <= 0.0 || end <= self.position {
            return None;
        }
        Some(self.since + Duration::from_secs_f64((end - self.position) / self.rate))
    }
}

/// The playback position as it changes over time, with the position where the
/// loaded data ends.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Moving {
    playhead: Playhead,
    end: f64,
    failed: bool,
}

impl Moving {
    /// Returns the position at `now`, in seconds.
    pub fn position(&self, now: Instant) -> f64 {
        self.playhead.at(now, self.end)
    }

    /// Returns the current playback rate. It is 0 while playback is paused,
    /// waits for data, or failed.
    pub fn rate(&self) -> f64 {
        if self.playhead.waiting || self.failed {
            0.0
        } else {
            self.playhead.rate.max(0.0)
        }
    }
}

/// The loaded parts of the media, as start and end times in seconds.
///
/// The parts are in order, and they do not touch each other.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Ranges(Vec<(f64, f64)>);

/// How near ranges are to be taken as one.
const TOUCHING: f64 = 1e-3;

impl Ranges {
    /// Adds the part from `start` to `end`, in seconds. Parts that touch or
    /// overlap become one.
    pub fn add(&mut self, start: f64, end: f64) {
        let mut start = start;
        let mut end = end;
        self.0.retain(|&(from, to)| {
            let apart = to < start - TOUCHING || from > end + TOUCHING;
            if !apart {
                start = start.min(from);
                end = end.max(to);
            }
            apart
        });
        let at = self.0.partition_point(|&(from, _)| from < start);
        self.0.insert(at, (start, end));
    }

    /// Returns the end of the loaded part that contains `at`, or `at` if
    /// nothing is loaded there.
    pub fn end_from(&self, at: f64) -> f64 {
        self.0
            .iter()
            .find(|&&(from, to)| from <= at + TOUCHING && at < to)
            .map_or(at, |&(_, to)| to)
    }

    /// Returns all parts, as pairs of a start and an end.
    pub fn all(&self) -> &[(f64, f64)] {
        &self.0
    }

    /// Removes everything before `at`, in seconds.
    pub fn forget_before(&mut self, at: f64) {
        self.0.retain_mut(|(from, to)| {
            *from = from.max(at);
            *to > at
        });
    }
}

/// The fetch that stopped playback.
#[derive(Clone, PartialEq, Debug)]
pub struct Failed {
    /// The name of the content that was fetched.
    pub name: String,
    /// The reason for the failure.
    pub error: Error,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.name, self.error)
    }
}

/// The state of a loader, for the window and for the answers to senders.
#[derive(Clone, PartialEq, Debug)]
pub struct Playback {
    /// The URL that the sender gave.
    pub url: Url,
    /// The playback position at the last turn.
    pub playhead: Playhead,
    /// The loaded parts of the media.
    pub loaded: Ranges,
    /// The duration in seconds, or `None` if it is not known yet.
    pub duration: Option<f64>,
    /// Whether everything up to the end is loaded. The loader then fetches no
    /// more media.
    pub to_end: bool,
    /// The fetch that failed for good and stopped playback, or `None`.
    pub failed: Option<Failed>,
    /// The versions of an HLS stream, with the lightest first. It is empty for
    /// a file.
    pub versions: Vec<Version>,
    /// The index in `versions` of the version that is fetched now, or `None`
    /// for a file.
    pub version: Option<usize>,
    /// The throughput in bits per second, as dash.js estimates it. `None` if
    /// nothing is measured yet.
    pub throughput: Option<f64>,
    /// The bits per second that playback needs, or `None` if this is not known
    /// yet.
    pub bitrate: Option<f64>,
    /// The name of the running fetch and the number of its received bytes, or
    /// `None` if no fetch runs.
    pub fetching: Option<(String, u64)>,
    /// The last fetches, with the latest first.
    pub fetches: VecDeque<Fetched>,
}

impl Playback {
    /// Returns the playback position at `now`, in seconds.
    pub fn position(&self, now: Instant) -> f64 {
        self.moving().position(now)
    }

    /// Returns the playback position as it changes over time.
    pub fn moving(&self) -> Moving {
        Moving {
            playhead: self.playhead,
            end: self.end(),
            failed: self.failed.is_some(),
        }
    }

    /// Returns `true` if the media at the position of the last turn is loaded.
    pub fn ready(&self) -> bool {
        self.loaded.end_from(self.playhead.position) > self.playhead.position || self.to_end
    }

    /// Returns `true` if playback is at the end at `now`, with everything
    /// loaded.
    pub fn ended(&self, now: Instant) -> bool {
        self.duration
            .is_some_and(|duration| self.to_end && self.position(now) >= duration)
    }

    /// Returns `true` if playback used up the loaded data at `now`, before the
    /// end of the media.
    pub fn empty(&self, now: Instant) -> bool {
        !self.to_end && self.position(now) >= self.end()
    }

    /// Returns the seconds of media that are loaded after the position at
    /// `now`.
    pub fn ahead(&self, now: Instant) -> f64 {
        let position = self.position(now);
        self.loaded.end_from(position) - position
    }

    /// Returns `true` if playback is likely to continue without a pause.
    ///
    /// This is the case in one of these situations:
    ///
    /// - everything is loaded
    /// - at least [`LIKELY`] seconds are loaded ahead
    /// - at least [`ENOUGH`] seconds are loaded ahead, and the throughput is
    ///   not below the bit rate of the media
    pub fn likely_to_keep_up(&self, now: Instant) -> bool {
        let ahead = self.ahead(now);
        let keeps_up = matches!(
            (self.throughput, self.bitrate),
            (Some(throughput), Some(bitrate)) if throughput >= bitrate
        );
        self.to_end || ahead >= LIKELY || (ahead >= ENOUGH && keeps_up)
    }

    /// Where what's loaded from where it is ends: as far as it plays on.
    fn end(&self) -> f64 {
        let end = self.loaded.end_from(self.playhead.position);
        match self.duration {
            Some(duration) if self.to_end => end.max(duration),
            _ => end,
        }
    }
}

/// What it fetches, as it finds out what it was told to play.
enum Source {
    /// Not fetched yet.
    Unknown,
    Hls(Box<Hls>),
    File(File),
}

struct Hls {
    versions: Vec<Version>,
    /// What its master playlist defines, for its media playlists to import.
    variables: hls::Variables,
    /// The version fetched now.
    version: usize,
    /// Each version's playlist, once read.
    playlists: Vec<Option<Playlist>>,
    /// The init segments loaded, by their version.
    inits: BTreeMap<usize, Arc<Vec<u8>>>,
    /// The next segment to fetch, by its number in the stream.
    next: u64,
    /// What picks the version: none with versions it can't pick between,
    /// as a media playlist's one.
    abr: Option<Abr>,
    subtitles: Option<Subtitles>,
}

/// A version's playlist, as read last: when, and where its first segment
/// starts in what plays. That's where the same segment starts in the
/// playlists read before, so a live window that moves on keeps its times.
struct Playlist {
    media: Media,
    read: Instant,
    offset: f64,
}

impl Playlist {
    /// Where segment `index` starts.
    fn start(&self, index: usize) -> f64 {
        self.offset + start_of(&self.media, index)
    }

    /// Where its last segment ends.
    fn end(&self) -> f64 {
        self.offset + self.media.duration()
    }

    /// The segment playing at `at`: the last if it's past them.
    fn sequence_at(&self, at: f64) -> Option<u64> {
        sequence_at(&self.media, at - self.offset)
    }

    /// Where the segment numbered `sequence` is in it.
    fn index_of(&self, sequence: u64) -> Option<usize> {
        let first = self.media.segments.first()?.sequence;
        let index = usize::try_from(sequence.checked_sub(first)?).ok()?;
        (index < self.media.segments.len()).then_some(index)
    }
}

impl Hls {
    /// Where the first segment of `media`, a playlist just read, starts:
    /// where the first of its segments that a playlist read before has
    /// starts there, less what's before it; else on from the last read,
    /// a target a segment missed; else at the start.
    fn offset_of(&self, media: &Media) -> f64 {
        let known = self.playlists.iter().flatten();
        for (index, segment) in media.segments.iter().enumerate() {
            for playlist in known.clone() {
                if let Some(at) = playlist.index_of(segment.sequence) {
                    return playlist.start(at) - start_of(media, index);
                }
            }
        }
        let latest = known.max_by_key(|playlist| playlist.read);
        match (latest, media.segments.first()) {
            (Some(latest), Some(first)) => {
                let last = latest.media.segments.last().map_or(0, |last| last.sequence);
                let missed = first.sequence.saturating_sub(last + 1);
                latest.end() + missed as f64 * target(media)
            }
            _ => 0.0,
        }
    }
}

struct Subtitles {
    url: Url,
    playlist: Option<Media>,
    /// The cues fetched, by their index.
    fetched: BTreeSet<usize>,
}

struct File {
    /// How long it is, in bytes: none for a stream.
    whole: Option<u64>,
    /// Whether it's fetched in ranges; a stream is read as it comes.
    ranged: bool,
    /// Bytes a second, as it plays.
    rate: f64,
    /// Whether it came to its end.
    ended: bool,
    /// How far its decoder is, which its other bytes are placed by: its
    /// start, where that isn't known.
    place: Place,
    /// Where what's loaded from there on ends.
    next: u64,
}

impl File {
    /// Whether byte `at` is in it.
    fn has(&self, at: u64) -> bool {
        self.whole.is_none_or(|whole| at < whole)
    }

    /// Whether all of it is loaded, from where it plays to its end.
    fn to_end(&self) -> bool {
        self.ended || self.whole.is_some_and(|whole| self.next >= whole)
    }

    /// Where byte `at` plays, in seconds: `duration` where it ends, if
    /// that's known.
    fn time(&self, at: u64, duration: Option<f64>) -> f64 {
        let time = self.place.time + (at as f64 - self.place.byte as f64) / self.rate;
        match duration {
            Some(duration) if self.whole == Some(at) => duration,
            Some(duration) => time.clamp(0.0, duration),
            None => time.max(0.0),
        }
    }

    /// The byte that plays at `time`.
    fn byte(&self, time: f64) -> u64 {
        // Not below 0, as it's cast.
        (self.place.byte as f64 + (time - self.place.time) * self.rate) as u64
    }
}

/// A fetch under way.
struct Fetching {
    goal: Goal,
    url: Url,
    name: String,
    version: Option<usize>,
    body: Body,
    /// What came, kept for what's read: playlists, init segments, segments
    /// and cues.
    kept: Vec<u8>,
    bytes: u64,
    started: Instant,
    /// Each piece as it came, which measures the throughput.
    measured: abr::Fetch,
}

/// What a fetch is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Goal {
    /// What it was told to play, to find out what it is.
    First,
    Playlist(usize),
    Init(usize),
    Segment {
        version: usize,
        sequence: u64,
    },
    Subtitles,
    Cue(usize),
    /// `bytes` of a file from `from`, or all that comes of a stream.
    Range {
        from: u64,
        bytes: Option<u64>,
    },
}

impl Goal {
    /// Whether it's a fetch of what plays, which measures the throughput.
    fn measures(self) -> bool {
        matches!(self, Self::Segment { .. } | Self::Range { .. })
    }
}

/// The loader of one item of media, with its playback position.
pub struct Loader {
    client: Client,
    url: Url,
    start: Start,
    /// How long it lasts, as the sender said, or as a file's decoder
    /// found.
    known_duration: Option<f64>,
    limit: Limit,
    playhead: Playhead,
    loaded: Ranges,
    source: Source,
    fetching: Option<Fetching>,
    /// Tries of the fetch that failed last, and when to try it again.
    tries: u32,
    retry_at: Option<Instant>,
    failed: Option<Failed>,
    fetches: VecDeque<Fetched>,
    /// How fast what plays comes.
    throughput: Throughput,
    buffer: Arc<Buffer>,
}

impl Loader {
    /// Creates a loader that plays `url` from `start` at `rate`.
    ///
    /// A `rate` of 1 is normal speed, and 0 is a pause. `duration` is the
    /// duration in seconds if the sender gave it. `set` is the state of the
    /// emulated network at the time `now`. The first fetch starts at the first
    /// turn.
    pub fn new(
        client: Client,
        url: Url,
        start: Start,
        rate: f64,
        duration: Option<f64>,
        set: Set,
        now: Instant,
    ) -> Self {
        let position = match start {
            Start::Seconds(seconds) => seconds.max(0.0),
            Start::Share(_) => 0.0,
        };
        Self {
            client,
            url,
            start,
            known_duration: duration,
            limit: Limit::new(set, now),
            playhead: Playhead::new(position, rate, now),
            loaded: Ranges::default(),
            source: Source::Unknown,
            fetching: None,
            tries: 0,
            retry_at: None,
            failed: None,
            fetches: VecDeque::new(),
            throughput: Throughput::default(),
            buffer: {
                let buffer = Buffer::new();
                if position > 0.0 {
                    buffer.seek(position);
                }
                buffer
            },
        }
    }

    /// Returns the buffer that the decoder reads the fetched data from.
    pub fn buffer(&self) -> Arc<Buffer> {
        Arc::clone(&self.buffer)
    }

    /// Returns the state after the last turn.
    pub fn playback(&self) -> Playback {
        let (versions, version, bitrate) = match &self.source {
            Source::Hls(hls) => (
                hls.versions.clone(),
                Some(hls.version),
                Some(hls.versions[hls.version].bandwidth as f64),
            ),
            Source::File(file) => (Vec::new(), None, Some(file.rate * 8.0)),
            Source::Unknown => (Vec::new(), None, None),
        };
        Playback {
            url: self.url.clone(),
            playhead: self.playhead,
            loaded: self.loaded.clone(),
            duration: self.duration(),
            to_end: self.to_end(),
            failed: self.failed.clone(),
            versions,
            version,
            throughput: self.throughput.average(),
            bitrate,
            fetching: self
                .fetching
                .as_ref()
                .map(|fetching| (fetching.name.clone(), fetching.bytes)),
            fetches: self.fetches.clone(),
        }
    }

    /// Seeks to the position `to`, in seconds. The position is limited to the
    /// duration, if it is known.
    pub fn seek(&mut self, now: Instant, to: f64) {
        self.go_on(now);
        let to = match self.duration() {
            Some(duration) => to.clamp(0.0, duration),
            None => to.max(0.0),
        };
        self.playhead.position = to;
        self.playhead.waiting = true;
        self.buffer.seek(to);
        match &mut self.source {
            Source::Hls(hls) => {
                if let Some(playlist) = &hls.playlists[hls.version] {
                    hls.next = playlist.sequence_at(to).unwrap_or(hls.next);
                }
                if let Some(abr) = &mut hls.abr {
                    abr.seeked();
                }
                // What it fetched for where it was is let go.
                if self.fetching.as_ref().is_some_and(|fetching| {
                    matches!(fetching.goal, Goal::Segment { .. } | Goal::Cue(_))
                }) {
                    self.fetching = None;
                }
            }
            Source::File(file) if file.ranged => {
                if self
                    .fetching
                    .as_ref()
                    .is_some_and(|fetching| matches!(fetching.goal, Goal::Range { .. }))
                {
                    self.fetching = None;
                }
            }
            // A stream goes on as it comes.
            Source::File(_) | Source::Unknown => {}
        }
        self.go_on(now);
    }

    /// Sets the playback rate. 1 is normal speed, and 0 is a pause.
    pub fn set_rate(&mut self, now: Instant, rate: f64) {
        self.go_on(now);
        self.playhead.rate = rate;
    }

    /// Changes the speed or the connection of the emulated network from `now`
    /// on.
    pub fn set_network(&mut self, now: Instant, set: Set) {
        self.limit.set(now, set);
    }

    /// Does the next step of the work at the time `now`, and returns when to
    /// call this method again.
    ///
    /// A step reads one piece of the running fetch, or starts the next fetch.
    /// If there is nothing to do yet, only the playback position changes.
    pub fn turn(&mut self, now: Instant) -> Next {
        self.go_on(now);
        if self.failed.is_some() {
            return Next::Told;
        }
        if let Some(at) = self.retry_at {
            if at > now {
                return self.wait(now, Some(at));
            }
            self.retry_at = None;
        }
        if self.fetches_the_unwanted() {
            self.fetching = None;
        }
        if self.fetching.is_some() {
            return self.read(now);
        }
        match self.next_goal(now) {
            Ok(goal) => {
                self.open(now, goal);
                Next::Now
            }
            Err(until) => self.wait(now, until),
        }
    }

    /// Whether the range of a file under way holds up its decoder, which
    /// gave nothing to play yet and waits to read elsewhere: at the index at
    /// its end, or where a seek goes.
    fn fetches_the_unwanted(&self) -> bool {
        let (Some(fetching), Source::File(file)) = (&self.fetching, &self.source) else {
            return false;
        };
        let Goal::Range {
            from,
            bytes: Some(bytes),
        } = fetching.goal
        else {
            return false;
        };
        let to_come = from + fetching.bytes..from + bytes;
        self.buffer.decoded() == Decoded::Nothing
            && !to_come.is_empty()
            && (self.buffer.wanted()).is_some_and(|at| file.has(at) && !to_come.contains(&at))
    }

    /// Play on to `now`: wait where what's loaded runs out, short of the
    /// end, and play on once enough more is loaded, and decoded from there.
    fn go_on(&mut self, now: Instant) {
        // Never back: it may be told something as its turn begins.
        let now = now.max(self.playhead.since);
        self.take_duration();
        self.place_file();
        let end = self.play_end();
        let at = self.playhead.at(now, end);
        self.playhead.position = at;
        self.playhead.since = now;
        let ahead = self.loaded.end_from(at) - at;
        let to_end = self.to_end();
        if self.playhead.waiting {
            let enough = ahead >= ENOUGH || (to_end && ahead > 0.0);
            if enough && self.buffer.decoded() != Decoded::Nothing {
                self.playhead.waiting = false;
            }
        } else if at >= end && !to_end {
            self.playhead.waiting = true;
        }
        self.forget_behind();
    }

    /// Take how long a file lasts from its decoder, where it wasn't told:
    /// it's fetched by the rate that gives, and a share starts by it.
    fn take_duration(&mut self) {
        if self.known_duration.is_some() {
            return;
        }
        let Some(duration) = self.buffer.duration().filter(|&duration| duration > 0.0) else {
            return;
        };
        self.known_duration = Some(duration);
        if let Source::File(file) = &mut self.source
            && let Some(whole) = file.whole
        {
            file.rate = whole as f64 / duration;
        }
        self.start_at_share();
    }

    /// Place what's loaded of a file: by how far its decoder is, once it
    /// gave something, else by how many bytes a second it is as a whole.
    fn place_file(&mut self) {
        let Source::File(file) = &mut self.source else {
            return;
        };
        let (runs, decoded) = self.buffer.runs();
        file.place = Place::default();
        let mut from = file.byte(self.playhead.position);
        if let Decoded::To(place) = decoded {
            // A stream says no length to tell its rate by.
            if file.whole.is_none() && place.time >= STREAM_KNOWN {
                file.rate = place.byte as f64 / place.time;
            }
            file.place = place;
            from = place.byte;
        }
        file.next = (runs.iter())
            .find(|&&(start, end)| (start..=end).contains(&from))
            .map_or(from, |&(_, end)| end);
        let file = &*file;
        let duration = self.known_duration;
        self.loaded = Ranges::default();
        for (start, end) in runs {
            (self.loaded).add(file.time(start, duration), file.time(end, duration));
        }
        // What its decoder went through is there, however many bytes a
        // second that took.
        if let Decoded::To(place) = decoded {
            let to = file.time(file.next, duration).max(place.time);
            self.loaded.add(self.playhead.position.min(place.time), to);
        }
    }

    /// Let go of what's far behind where it plays.
    fn forget_behind(&mut self) {
        let before = self.playhead.position - BEHIND;
        if before <= 0.0 {
            return;
        }
        self.loaded.forget_before(before);
        let byte = match &self.source {
            // Where its decoder will read isn't known.
            Source::File(_) if self.buffer.decoded() == Decoded::Nothing => 0,
            Source::File(file) => file.byte(before),
            Source::Hls(_) | Source::Unknown => 0,
        };
        self.buffer.forget_before(before, byte);
    }

    /// Where it plays on to from where it is.
    fn play_end(&self) -> f64 {
        let end = self.loaded.end_from(self.playhead.position);
        match self.duration() {
            Some(duration) if self.to_end() => end.max(duration),
            _ => end,
        }
    }

    /// Wait till `until` at the latest, or till told something; and till
    /// where it plays runs out of what's loaded, or gets to its end, which
    /// changes what it says.
    fn wait(&self, now: Instant, until: Option<Instant>) -> Next {
        let runs_out = self
            .playhead
            .reaches(self.play_end())
            .filter(|&at| at > now);
        match (until, runs_out) {
            (Some(until), Some(runs_out)) => Next::At(until.min(runs_out)),
            (Some(at), None) | (None, Some(at)) => Next::At(at),
            (None, None) => Next::Told,
        }
    }

    /// How long what plays lasts, once known: as the version fetched now
    /// says, or, till its playlist is read, as the playlist read last
    /// says. A device keeps its item's duration between versions.
    fn duration(&self) -> Option<f64> {
        match &self.source {
            Source::Hls(hls) => hls.playlists[hls.version]
                .as_ref()
                .or_else(|| {
                    hls.playlists
                        .iter()
                        .flatten()
                        .max_by_key(|playlist| playlist.read)
                })
                .map(Playlist::end),
            // Not the guess its rate is fetched by.
            Source::File(_) | Source::Unknown => self.known_duration,
        }
    }

    /// Whether all of it is loaded, to its end.
    fn to_end(&self) -> bool {
        match &self.source {
            Source::Hls(hls) => hls.playlists[hls.version].as_ref().is_some_and(|playlist| {
                playlist.media.ended
                    && self.loaded.end_from(self.playhead.position) >= playlist.end() - TOUCHING
            }),
            // Fetched to its last byte.
            Source::File(file) => file.to_end(),
            Source::Unknown => false,
        }
    }

    /// What to fetch next, or till when to wait for it.
    fn next_goal(&mut self, now: Instant) -> Result<Goal, Option<Instant>> {
        let position = self.playhead.position;
        let ahead = self.loaded.end_from(position) - position;
        let to_end = self.to_end();
        let buffer = abr::Buffer {
            ahead,
            ended: to_end,
        };
        let throughput = &self.throughput;
        // When what's loaded to `end` is less than it keeps ahead.
        let playhead = self.playhead;
        let short_at = |end: f64| playhead.reaches(end - AHEAD);
        let wanted = self.buffer.wanted();
        let decoded = self.buffer.decoded();
        match &mut self.source {
            Source::Unknown => Ok(Goal::First),
            Source::Hls(hls) => {
                let Some(playlist) = &hls.playlists[hls.version] else {
                    return Ok(Goal::Playlist(hls.version));
                };
                if let Some(subtitles) = &hls.subtitles
                    && subtitles.playlist.is_none()
                {
                    return Ok(Goal::Subtitles);
                }
                // The next segment not loaded.
                let mut next = None;
                for (index, segment) in playlist.media.segments.iter().enumerate() {
                    if segment.sequence < hls.next {
                        continue;
                    }
                    let start = playlist.start(index);
                    if self.loaded.end_from(start) < start + segment.duration - TOUCHING {
                        next = Some((index, segment.sequence, start));
                        break;
                    }
                }
                if let Some(cue) = cue_to_fetch(hls, &self.loaded, position) {
                    return Ok(Goal::Cue(cue));
                }
                if let Some((_, _, start)) = next
                    && start - position >= AHEAD + TOUCHING
                {
                    return Err(short_at(start));
                }
                let Some((index, sequence, _)) = next else {
                    if playlist.media.ended || to_end {
                        return Err(None);
                    }
                    // A playlist that grows is read again a target on.
                    let again =
                        playlist.read + Duration::from_secs_f64(target(&playlist.media).max(1.0));
                    if again > now {
                        return Err(Some(again));
                    }
                    return Ok(Goal::Playlist(hls.version));
                };
                let duration = playlist.media.segments[index].duration;
                // It picks before each fetch for the segment, as dash.js does:
                // again once the version moved to has its playlist.
                if let Some(abr) = &mut hls.abr {
                    let pick = abr.pick(now, buffer, duration, throughput);
                    if pick.version != hls.version {
                        log::info!(
                            "moves from version {} to {}{}, at {}",
                            hls.version,
                            pick.version,
                            pick.by
                                .map(|rule| format!(" by {rule}"))
                                .unwrap_or_default(),
                            throughput
                                .average()
                                .map_or_else(|| "?".into(), crate::speed::rate)
                        );
                        hls.version = pick.version;
                        hls.next = sequence;
                    }
                    // It waits, as BOLA says, and picks again.
                    if !pick.wait.is_zero() {
                        return Err(Some(now + pick.wait));
                    }
                }
                let version = hls.version;
                let Some(playlist) = &hls.playlists[version] else {
                    return Ok(Goal::Playlist(version));
                };
                if init_of(&playlist.media).is_some() && !hls.inits.contains_key(&version) {
                    return Ok(Goal::Init(version));
                }
                Ok(Goal::Segment { version, sequence })
            }
            // Where the decoder waits to read, first.
            Source::File(file) if file.ranged && wanted.is_some_and(|at| file.has(at)) => {
                Ok(next_range(file, wanted.unwrap_or_default()))
            }
            // A stream is read as one fetch, which ended.
            Source::File(file) if !file.ranged || to_end => Err(None),
            // It says once it wants more, or has something to play.
            Source::File(_) if decoded == Decoded::Nothing => Err(None),
            Source::File(_) if ahead >= AHEAD + TOUCHING => Err(short_at(position + ahead)),
            Source::File(file) => Ok(next_range(file, file.next)),
        }
    }

    /// Start fetching for `goal`.
    fn open(&mut self, now: Instant, goal: Goal) {
        let Some((url, version)) = self.url_of(goal) else {
            let url = self.url.clone();
            let err = Error::Unreadable("nothing to fetch".into());
            self.fail(now, goal, now, &url, None, 0, err);
            return;
        };
        let mut name = fetch::name(&url);
        let mut range = None;
        if let Goal::Range {
            from,
            bytes: Some(bytes),
        } = goal
        {
            name = format!("{name} {from}–{}", from + bytes);
            range = Some((from, Some(from + bytes - 1)));
        }
        match self.client.open(&url, range) {
            Ok(body) => {
                self.fetching = Some(Fetching {
                    goal,
                    url,
                    name,
                    version,
                    measured: abr::Fetch::new(now, body.whole),
                    body,
                    kept: Vec::new(),
                    bytes: 0,
                    started: now,
                });
            }
            Err(err) => self.fail(now, goal, now, &url, version, 0, err),
        }
    }

    /// Where `goal` is fetched from, and of which version.
    fn url_of(&self, goal: Goal) -> Option<(Url, Option<usize>)> {
        let hls = match &self.source {
            Source::Hls(hls) => Some(hls),
            _ => None,
        };
        let media = |version: usize| {
            hls?.playlists[version]
                .as_ref()
                .map(|playlist| &playlist.media)
        };
        Some(match goal {
            Goal::First | Goal::Range { .. } => (self.url.clone(), None),
            Goal::Playlist(version) => (hls?.versions[version].url.clone(), Some(version)),
            Goal::Init(version) => (init_of(media(version)?)?.clone(), Some(version)),
            Goal::Segment { version, sequence } => {
                let segment = media(version)?
                    .segments
                    .iter()
                    .find(|segment| segment.sequence == sequence)?;
                (segment.url.clone(), Some(version))
            }
            Goal::Subtitles => (hls?.subtitles.as_ref()?.url.clone(), None),
            Goal::Cue(index) => {
                let playlist = hls?.subtitles.as_ref()?.playlist.as_ref()?;
                (playlist.segments.get(index)?.url.clone(), None)
            }
        })
    }

    /// Read the next piece of what's fetched, once the network passed the
    /// last.
    fn read(&mut self, now: Instant) -> Next {
        match self.limit.passed_at() {
            None => return self.wait(now, None),
            Some(at) if at > now => return self.wait(now, Some(at)),
            Some(_) => {}
        }
        let Some(fetching) = &mut self.fetching else {
            return Next::Now;
        };
        match fetching.goal {
            Goal::Range {
                bytes: Some(bytes), ..
            } if fetching.bytes >= bytes => {
                let fetching = self.fetching.take().expect("a fetch");
                self.finish(now, fetching);
                return Next::Now;
            }
            // A stream is read as fast as it plays, once enough is ahead.
            Goal::Range { bytes: None, .. } => {
                let position = self.playhead.position;
                let end = self.loaded.end_from(position);
                if end - position >= AHEAD + TOUCHING {
                    let short = self.playhead.reaches(end - AHEAD);
                    return self.wait(now, short);
                }
            }
            _ => {}
        }
        let piece = match self.fetching.as_mut().map(|fetching| fetching.body.piece()) {
            Some(Ok(piece)) => piece,
            Some(Err(err)) => {
                let fetching = self.fetching.take().expect("a fetch");
                self.fail(
                    now,
                    fetching.goal,
                    fetching.started,
                    &fetching.url,
                    fetching.version,
                    fetching.bytes,
                    err,
                );
                return Next::Now;
            }
            None => return Next::Now,
        };
        if piece.is_empty() {
            let fetching = self.fetching.take().expect("a fetch");
            self.finish(now, fetching);
        } else {
            self.took(now, &piece);
        }
        Next::Now
    }

    /// What a piece that came gives.
    fn took(&mut self, now: Instant, piece: &[u8]) {
        self.limit.take(now, piece.len());
        let Some(fetching) = &mut self.fetching else {
            return;
        };
        fetching.bytes += piece.len() as u64;
        fetching.measured.piece(now, piece.len() as u64);
        let first = fetching.bytes == piece.len() as u64;
        match fetching.goal {
            // Not a playlist: a file, or a stream.
            Goal::First if first && !is_playlist(fetching, piece) => {
                let whole = fetching.body.whole;
                let ranged = fetching.body.ranged && whole.is_some();
                self.found_file(whole, ranged, piece);
            }
            // What comes past the range, as it does of the first fetch,
            // which asks for none, is let go.
            Goal::Range { from, bytes } => {
                let before = fetching.bytes - piece.len() as u64;
                let got = bytes.map_or(fetching.bytes, |bytes| fetching.bytes.min(bytes));
                let within = usize::try_from(got.saturating_sub(before)).unwrap_or(usize::MAX);
                self.buffer
                    .put_bytes(from + before, &piece[..within.min(piece.len())]);
                self.place_file();
            }
            Goal::First
            | Goal::Playlist(_)
            | Goal::Subtitles
            | Goal::Init(_)
            | Goal::Segment { .. }
            | Goal::Cue(_) => {
                fetching.kept.extend_from_slice(piece);
            }
        }
        self.drop_if_slow(now);
    }

    /// Drop the segment under way when it comes too slowly to play on
    /// with, as dash.js does, and fetch it again in a lighter version.
    fn drop_if_slow(&mut self, now: Instant) {
        let position = self.playhead.position;
        let buffer = abr::Buffer {
            ahead: self.loaded.end_from(position) - position,
            ended: self.to_end(),
        };
        let Some(fetching) = &self.fetching else {
            return;
        };
        let Goal::Segment { version, sequence } = fetching.goal else {
            return;
        };
        let Source::Hls(hls) = &mut self.source else {
            return;
        };
        let Some(duration) = hls.playlists[version].as_ref().and_then(|playlist| {
            let index = playlist.index_of(sequence)?;
            Some(playlist.media.segments[index].duration)
        }) else {
            return;
        };
        let Some(abr) = &mut hls.abr else {
            return;
        };
        let segment = abr::Segment {
            version,
            number: sequence,
            duration,
        };
        let Some(to) = abr.abandon(now, segment, &fetching.measured, buffer) else {
            return;
        };
        log::info!(
            "drops {} of version {version} for version {to}, coming at {}",
            fetching.name,
            fetching
                .measured
                .sample()
                .map_or_else(|| "?".into(), |sample| crate::speed::rate(sample.rate))
        );
        // The next pick moves to the version it dropped it for.
        let fetching = self.fetching.take().expect("a fetch");
        self.list(Fetched {
            name: fetching.name,
            version: fetching.version,
            bytes: fetching.bytes,
            started: fetching.started,
            took: now.saturating_duration_since(fetching.started),
            failed: Some(DROPPED.into()),
        });
    }

    /// What it was told to play is a file `whole` bytes long, fetched in
    /// ranges if `ranged`, or a stream; the fetch that found it, of which
    /// `piece` came first, is its first range, or the stream.
    fn found_file(&mut self, whole: Option<u64>, ranged: bool, piece: &[u8]) {
        let got = piece.len() as u64;
        let rate = match (whole, self.known_duration) {
            (Some(whole), Some(duration)) if duration > 0.0 => whole as f64 / duration,
            _ => FILE_RATE,
        };
        let bytes = whole
            .map(|whole| range_bytes(rate).min(whole))
            .filter(|_| ranged);
        if let Some(fetching) = &mut self.fetching {
            fetching.goal = Goal::Range { from: 0, bytes };
            if let Some(bytes) = bytes {
                fetching.name = format!("{} 0–{bytes}", fetching.name);
            }
        }
        self.source = Source::File(File {
            whole,
            ranged,
            rate,
            ended: false,
            place: Place::default(),
            next: 0,
        });
        self.start_at_share();
        let got = bytes.map_or(got, |bytes| got.min(bytes));
        self.buffer.found_file(buffer::File { whole, ranged });
        self.buffer
            .put_bytes(0, &piece[..usize::try_from(got).unwrap_or(usize::MAX)]);
        self.place_file();
    }

    /// Start where the share it was told to start at is, once how long it
    /// is is known.
    fn start_at_share(&mut self) {
        if let (Start::Share(share), Some(duration)) = (self.start, self.duration()) {
            self.playhead.position = share.clamp(0.0, 1.0) * duration;
            self.start = Start::Seconds(self.playhead.position);
            if self.playhead.position > 0.0 {
                self.buffer.seek(self.playhead.position);
            }
        }
    }

    /// What a fetch that came to its end gives.
    fn finish(&mut self, now: Instant, fetching: Fetching) {
        let Fetching {
            goal,
            url,
            name,
            version,
            kept,
            bytes,
            started,
            measured,
            ..
        } = fetching;
        // What was ahead before it came.
        let position = self.playhead.position;
        let before = abr::Buffer {
            ahead: self.loaded.end_from(position) - position,
            ended: self.to_end(),
        };
        let read = match goal {
            Goal::First => self.read_first(now, &url, &kept),
            Goal::Playlist(version) => self.read_playlist(now, version, &url, &kept),
            Goal::Subtitles => self.read_subtitles(&url, &kept),
            Goal::Init(version) => {
                if let Source::Hls(hls) = &mut self.source {
                    hls.inits.insert(version, Arc::new(kept));
                }
                Ok(())
            }
            Goal::Segment { version, sequence } => {
                if let Source::Hls(hls) = &mut self.source
                    && let Some(playlist) = &hls.playlists[version]
                    && let Some(index) = playlist.index_of(sequence)
                {
                    let start = playlist.start(index);
                    let duration = playlist.media.segments[index].duration;
                    let last = playlist.media.ended && index + 1 == playlist.media.segments.len();
                    if let Some(abr) = &mut hls.abr {
                        let segment = abr::Segment {
                            version,
                            number: sequence,
                            duration,
                        };
                        abr.fetched(now, segment, &measured, before);
                    }
                    self.loaded.add(start, start + duration);
                    hls.next = sequence + 1;
                    self.buffer.put_segment(buffer::Segment {
                        name: name.clone(),
                        version,
                        start,
                        duration,
                        init: hls.inits.get(&version).cloned(),
                        bytes: kept,
                        last,
                    });
                }
                Ok(())
            }
            Goal::Cue(index) => {
                if let Source::Hls(hls) = &mut self.source
                    && let Some(subtitles) = &mut hls.subtitles
                {
                    subtitles.fetched.insert(index);
                    self.buffer.put_cues(index, &String::from_utf8_lossy(&kept));
                }
                Ok(())
            }
            Goal::Range { bytes: None, .. } => {
                if let Source::File(file) = &mut self.source {
                    file.ended = true;
                }
                self.buffer.stream_ended();
                Ok(())
            }
            Goal::Range { .. } => Ok(()),
        };
        if let Err(err) = read {
            self.fail(now, goal, started, &url, version, bytes, err);
            return;
        }
        self.tries = 0;
        if goal.measures()
            && let Some(sample) = measured.sample()
        {
            self.throughput.add(sample);
        }
        self.list(Fetched {
            name,
            version,
            bytes,
            started,
            took: now.saturating_duration_since(started),
            failed: None,
        });
        self.go_on(now);
    }

    /// What it was told to play, read: a master playlist, or a media one,
    /// played as the one version.
    fn read_first(&mut self, now: Instant, url: &Url, kept: &[u8]) -> Result<(), Error> {
        let text = String::from_utf8_lossy(kept);
        if hls::is_master(&text) {
            let master = Master::read(&text, url)?;
            let subtitles = master.subtitles.map(|url| Subtitles {
                url,
                playlist: None,
                fetched: BTreeSet::new(),
            });
            let count = master.versions.len();
            let bandwidths: Vec<u64> = master
                .versions
                .iter()
                .map(|version| version.bandwidth)
                .collect();
            let abr = Abr::new(&bandwidths);
            self.source = Source::Hls(Box::new(Hls {
                versions: master.versions,
                variables: master.variables,
                version: abr.as_ref().map_or(0, Abr::version),
                abr,
                playlists: std::iter::repeat_with(|| None).take(count).collect(),
                inits: BTreeMap::new(),
                next: 0,
                subtitles,
            }));
            return Ok(());
        }
        let media = read_media(&text, url, &hls::Variables::default())?;
        self.source = Source::Hls(Box::new(Hls {
            variables: hls::Variables::default(),
            versions: vec![Version {
                url: url.clone(),
                bandwidth: 0,
                codecs: None,
                resolution: None,
                frame_rate: None,
                range: None,
            }],
            version: 0,
            playlists: vec![Some(Playlist {
                media,
                read: now,
                offset: 0.0,
            })],
            inits: BTreeMap::new(),
            next: 0,
            abr: None,
            subtitles: None,
        }));
        self.after_playlist();
        Ok(())
    }

    fn read_playlist(
        &mut self,
        now: Instant,
        version: usize,
        url: &Url,
        kept: &[u8],
    ) -> Result<(), Error> {
        let text = String::from_utf8_lossy(kept);
        if let Source::Hls(hls) = &mut self.source {
            let media = read_media(&text, url, &hls.variables)?;
            let offset = hls.offset_of(&media);
            hls.playlists[version] = Some(Playlist {
                media,
                read: now,
                offset,
            });
        }
        self.after_playlist();
        Ok(())
    }

    /// Once a playlist's read: where it starts, if it was told a share,
    /// and the segment it starts at.
    fn after_playlist(&mut self) {
        self.start_at_share();
        let position = self.playhead.position;
        if let Source::Hls(hls) = &mut self.source
            && let Some(playlist) = &hls.playlists[hls.version]
            && let Some(sequence) = playlist.sequence_at(position)
            && sequence > hls.next
        {
            hls.next = sequence;
        }
    }

    fn read_subtitles(&mut self, url: &Url, kept: &[u8]) -> Result<(), Error> {
        let text = String::from_utf8_lossy(kept);
        if let Source::Hls(hls) = &mut self.source
            && let Some(subtitles) = &mut hls.subtitles
        {
            let media = read_media(&text, url, &hls.variables)?;
            subtitles.playlist = Some(media);
        }
        Ok(())
    }

    /// A fetch for `goal` started at `started` that failed: tried again a
    /// while later, unless it failed for good, or as many times as it's
    /// tried. The subtitles that fail are left, and what plays plays on.
    #[expect(clippy::too_many_arguments, reason = "what's listed of a fetch")]
    fn fail(
        &mut self,
        now: Instant,
        goal: Goal,
        started: Instant,
        url: &Url,
        version: Option<usize>,
        bytes: u64,
        err: Error,
    ) {
        let name = fetch::name(url);
        log::warn!("{name}: {err}");
        self.list(Fetched {
            name: name.clone(),
            version,
            bytes,
            started,
            took: now.saturating_duration_since(started),
            failed: Some(err.to_string()),
        });
        if matches!(goal, Goal::Subtitles | Goal::Cue(_)) {
            if let Source::Hls(hls) = &mut self.source {
                hls.subtitles = None;
            }
            return;
        }
        self.tries += 1;
        if err.is_permanent() || self.tries >= TRIES {
            self.failed = Some(Failed { name, error: err });
        } else {
            self.retry_at = Some(now + RETRY);
        }
    }

    fn list(&mut self, fetched: Fetched) {
        self.fetches.push_front(fetched);
        self.fetches.truncate(LISTED);
    }
}

/// Whether what `fetching` fetches, which starts with `piece`, is a
/// playlist: as it says, by its name, or as it starts.
fn is_playlist(fetching: &Fetching, piece: &[u8]) -> bool {
    let kind = fetching.body.kind.as_deref().unwrap_or_default();
    kind.to_ascii_lowercase().contains("mpegurl")
        || fetching.url.path().ends_with(".m3u8")
        || piece.starts_with(b"#EXTM3U")
}

/// The range of `file` to fetch from byte `at`, to its end at most.
fn next_range(file: &File, at: u64) -> Goal {
    let left = file
        .whole
        .map_or(u64::MAX, |whole| whole.saturating_sub(at));
    Goal::Range {
        from: at,
        bytes: Some(range_bytes(file.rate).min(left)),
    }
}

/// How much of a file playing at `rate` bytes a second a range fetches.
fn range_bytes(rate: f64) -> u64 {
    ((rate * RANGE_SECONDS) as u64).clamp(RANGE_BYTES.0, RANGE_BYTES.1)
}

/// Where segment `index` of `media` starts, in seconds: where it ends,
/// past its last.
fn start_of(media: &Media, index: usize) -> f64 {
    (media.segments.get(index)).map_or_else(|| media.duration(), |segment| segment.start)
}

/// The longest `media` says a segment is, in seconds: how often to read it
/// again while it grows.
fn target(media: &Media) -> f64 {
    media.target_duration.unwrap_or(0.0)
}

/// The init segment fMP4 segments of `media` start with: its first
/// segment's map.
pub(crate) fn init_of(media: &Media) -> Option<&Url> {
    let first = media.segments.first()?;
    first.map.as_ref().map(|map| &map.url)
}

/// One version of an HLS stream, with the properties from its master playlist.
#[derive(Clone, PartialEq, Debug)]
pub struct Version {
    /// The URL of the media playlist, which lists the segments of the version.
    pub url: Url,
    /// The peak bit rate in bits per second. It is 0 if the sender gave a
    /// media playlist without a master playlist.
    pub bandwidth: u64,
    /// The codecs, as the playlist lists them.
    pub codecs: Option<String>,
    /// The width and height in pixels.
    pub resolution: Option<(u32, u32)>,
    /// The number of frames per second.
    pub frame_rate: Option<f64>,
    /// The dynamic range: `SDR`, `PQ` or `HLG`.
    pub range: Option<String>,
}

impl Version {
    /// `variant`, as it says itself.
    fn of(variant: &hls::Variant) -> Self {
        Self {
            url: variant.url.clone(),
            bandwidth: variant.bandwidth().unwrap_or(0),
            codecs: variant.attributes.get("CODECS").map(str::to_owned),
            resolution: variant.resolution(),
            frame_rate: variant.frame_rate(),
            range: variant.video_range().map(str::to_owned),
        }
    }
}

/// A master playlist, as a device plays it.
pub(crate) struct Master {
    /// Lightest first.
    pub versions: Vec<Version>,
    /// The first subtitles it offers.
    pub subtitles: Option<Url>,
    /// What it defines, for its media playlists to import.
    pub variables: hls::Variables,
}

impl Master {
    /// The master playlist `text`, read from `url`: each version says its
    /// bandwidth, as a device picks one by it.
    pub(crate) fn read(text: &str, url: &Url) -> Result<Self, Error> {
        let master =
            hls::Master::parse(text, url).map_err(|err| Error::Unreadable(err.to_string()))?;
        if let Some(unsaid) = master
            .variants
            .iter()
            .find(|variant| variant.bandwidth().is_none())
        {
            let said = format!("{} says no bandwidth", unsaid.url);
            return Err(Error::Unreadable(said));
        }
        let mut versions: Vec<Version> = master.variants.iter().map(Version::of).collect();
        versions.sort_by_key(|version| version.bandwidth);
        let subtitles = (master.renditions.iter())
            .filter(|rendition| rendition.kind() == Some("SUBTITLES"))
            .find_map(|rendition| rendition.url.clone());
        Ok(Self {
            versions,
            subtitles,
            variables: master.variables,
        })
    }
}

/// The media playlist `text`, read from `url`, importing what `variables`
/// define.
pub(crate) fn read_media(
    text: &str,
    url: &Url,
    variables: &hls::Variables,
) -> Result<Media, Error> {
    Media::parse(text, url, Some(variables)).map_err(|err| Error::Unreadable(err.to_string()))
}

/// The number of the segment of `media` that's playing at `at`: the last
/// if it's past them.
fn sequence_at(media: &Media, at: f64) -> Option<u64> {
    let mut start = 0.0;
    for segment in &media.segments {
        if at < start + segment.duration - TOUCHING {
            return Some(segment.sequence);
        }
        start += segment.duration;
    }
    media.segments.last().map(|segment| segment.sequence)
}

/// The next cue to fetch: the first of the subtitles' segments that
/// starts in what's loaded from where it plays, not fetched yet.
fn cue_to_fetch(hls: &Hls, loaded: &Ranges, position: f64) -> Option<usize> {
    let subtitles = hls.subtitles.as_ref()?;
    let playlist = subtitles.playlist.as_ref()?;
    let end = loaded.end_from(position);
    let mut start = 0.0;
    for (index, cue) in playlist.segments.iter().enumerate() {
        let cue_end = start + cue.duration;
        if cue_end > position && start < end && !subtitles.fetched.contains(&index) {
            return Some(index);
        }
        if start >= end {
            return None;
        }
        start = cue_end;
    }
    None
}

#[cfg(test)]
#[path = "tests/loader.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/loader_properties.rs"]
mod properties;
