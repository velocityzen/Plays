//! Plays an HLS stream and switches between its versions.
//!
//! A version is the same content at another bitrate, and the `abr` crate
//! chooses which one to read. FFmpeg opens only one version at a time. It gets
//! a master playlist with this version alone, and playlists that Plays cuts to
//! size. Plays also delivers the segments (`segments`).
//!
//! # Switch to another version
//!
//! The current input ends before the segment where the new version starts.
//! After FFmpeg has read everything, the new version opens at that segment.
//! Its packets continue those of the old version, in the streams and time
//! bases of the first input (`splice`). A seek opens the version again if the
//! current input does not contain the target.
//!
//! # Live streams
//!
//! Plays reads the playlist of a live stream again when the server lists more
//! segments. When an input has read everything that was listed, the next one
//! opens at the segment after it. The versions are matched by the numbers of
//! their segments. Playback starts three segments before the end of the
//! playlist.
//!
//! # Start position
//!
//! A stream can ask to start at a certain position (`EXT-X-START`). A live
//! stream is opened there. In a stream that has an end, the player seeks there
//! (`Partway`).

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use ffmpeg::format::context::Input;
use ffmpeg::{Packet, media};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{NotOpened, ServedInput};
use hls::MediaPlaylist;
use url::Url;

use super::demux::{Feed, Landing, ends_before, read_to};
use super::downloads::Downloads;
use super::ladder::{Ladder, Reach};
use super::open::{Listed as ListedSegments, Place};
use super::segments::{Control, Ending, Fetching, HELD, Listed, Reading, Serving, wait_until};
use super::splice::{Splice, Stream};
use super::{AV_TIME_BASE, Partway, Shared};
use crate::certificates::Certificates;
use crate::clock::Time;
use crate::source::Source;

/// A media playlist longer than this isn't read.
const MAX_PLAYLIST_BYTES: usize = 16 << 20;

/// The most inputs it opens to go on in one: each a version that would
/// not open, or whose segment came too slowly as it opened.
const MAX_OPENS: usize = 4;

/// The media playlists read, by address. One that ends is read once. A
/// live one is read again once it is as old as its last segment is long.
/// A live stream's are placed on its timeline by their read before, or
/// else by the one of its playlists read last, the one it ends with too.
#[derive(Default)]
struct Playlists {
    read: HashMap<String, Read>,
    /// The live stream's playlist read last.
    last: Option<Arc<MediaPlaylist>>,
    /// What the master playlist defines, for its media playlists to import.
    variables: hls::Variables,
    /// What the playlists reach.
    reach: Reach,
}

/// A playlist read, and when.
struct Read {
    playlist: Arc<MediaPlaylist>,
    at: Instant,
}

impl Playlists {
    /// The media playlist at `url`, as `fetching` reads it: the one read
    /// before, if it ends or is younger than `within`, or than its last
    /// segment is long where `within` is `None`.
    fn get(
        &mut self,
        fetching: &Fetching,
        url: &str,
        within: Option<Duration>,
    ) -> Result<Arc<MediaPlaylist>> {
        let now = fetching.time.now();
        if let Some(read) = self.read.get(url) {
            let within = within.unwrap_or_else(|| read.playlist.reload_after());
            if read.playlist.ended || now.saturating_duration_since(read.at) < within {
                return Ok(Arc::clone(&read.playlist));
            }
        }
        let mut playlist = playlist(fetching, url, &self.variables, self.reach)?;
        let before = (self.read.get(url).map(|read| &read.playlist)).or(self.last.as_ref());
        if let Some(before) = before {
            playlist.align_to(before);
        }
        let playlist = Arc::new(playlist);
        if !playlist.ended || self.last.is_some() {
            self.last = Some(Arc::clone(&playlist));
        }
        let read = Read {
            playlist: Arc::clone(&playlist),
            at: now,
        };
        self.read.insert(url.to_owned(), read);
        Ok(playlist)
    }

    /// When the playlist at `url` was read last.
    fn read_at(&self, url: &str) -> Option<Instant> {
        self.read.get(url).map(|read| read.at)
    }

    /// The number of the segment of the playlist at `url` playing at
    /// `seconds` on the stream's timeline: 0 if it won't read, as it then
    /// won't open.
    fn number_at(&mut self, fetching: &Fetching, url: &str, seconds: f64) -> u64 {
        self.get(fetching, url, None)
            .map_or(0, |list| list.sequence_of(list.index_at(seconds)))
    }
}

/// What is opened of an HLS stream to switch versions as it plays.
pub(super) struct Switching {
    input: ServedInput<Serving>,
    fetching: Arc<Fetching>,
    ladder: Ladder,
    playlists: Playlists,
    /// Where the stream asks to start, if it's played and does.
    pub partway: Option<Partway>,
}

impl Switching {
    /// Opens the first version of `ladder` for the player that owns `shared`.
    ///
    /// # Errors
    ///
    /// Returns an error if the version cannot be opened.
    pub fn open(
        source: &Source,
        certificates: &Certificates,
        ladder: Ladder,
        shared: &Arc<Shared>,
    ) -> Result<Self> {
        // One with no bitrate is alone: it is never switched from.
        let bitrates = ladder.versions.iter().map(|v| v.bandwidth.max(1)).collect();
        let control = Control::new(bitrates, ladder.start).context("no versions")?;
        let (ahead, stop, waits) = (Arc::clone(shared), Arc::clone(shared), Arc::clone(shared));
        let time = shared.time().clone();
        let fetching = Arc::new(Fetching {
            network: ladder.reach.network(certificates),
            time: time.clone(),
            ahead: Arc::new(move || ahead.read_ahead()),
            stop: Arc::new(move || stop.interrupted()),
            wait: Arc::new(move |until| wait_until(&time, until, &|| waits.interrupted())),
            held: HELD,
            downloads: None,
            name: source.name(),
            missed: OnceLock::new(),
        });
        Self::open_with(fetching, control, ladder, None, true)
    }

    /// Opens the first version of `ladder` without a player.
    ///
    /// Downloaded segments are kept in `downloads`, if it is given. `from` is
    /// the position to start at, and applies only to a stream that has an end.
    /// Network reads end early when `stop` returns `true`.
    ///
    /// # Errors
    ///
    /// Returns an error if the version cannot be opened, or if `stop` ends the
    /// attempt.
    pub fn open_alone(
        source: &Source,
        certificates: &Certificates,
        ladder: Ladder,
        downloads: Option<Arc<Downloads>>,
        from: Option<Place>,
        stop: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Self> {
        let bitrates = ladder.versions.iter().map(|v| v.bandwidth.max(1)).collect();
        let control = Control::new(bitrates, ladder.start).context("no versions")?;
        let stop: super::segments::Stop = Arc::new(stop);
        let waits = Arc::clone(&stop);
        let fetching = Arc::new(Fetching {
            network: ladder.reach.network(certificates),
            time: Time::System,
            ahead: Arc::new(|| 0.0),
            stop,
            wait: Arc::new(move |until| wait_until(&Time::System, until, &|| waits())),
            held: HELD,
            downloads: downloads.filter(|_| ladder.reach == Reach::Network),
            name: source.name(),
            missed: OnceLock::new(),
        });
        Self::open_with(fetching, control, ladder, from, false)
    }

    /// Opens the first version of `ladder` and reads its segments through
    /// `fetching`, in the versions that `control` picks.
    ///
    /// `from` is the position to start at, and applies only to a stream that
    /// has an end. If `played` is `true`, the start position that the stream
    /// asks for is used too.
    ///
    /// # Errors
    ///
    /// Returns an error if the version cannot be opened.
    pub fn open_with(
        fetching: Arc<Fetching>,
        control: Control,
        ladder: Ladder,
        from: Option<Place>,
        played: bool,
    ) -> Result<Self> {
        let mut playlists = Playlists {
            variables: ladder.variables.clone(),
            reach: ladder.reach,
            ..Playlists::default()
        };
        let version = ladder.start;
        let chosen = ladder.versions.get(version).context("no such version")?;
        let list = playlists.get(&fetching, &chosen.playlist, None)?;
        let from = from.filter(|_| list.ended);
        let mut first = from.map_or(list.default_start(), |from| list.index_at(from.picture));
        let usual = list.segments[list.default_start()].start;
        let partway = (played.then(|| list.requested_start(ladder.asks)).flatten())
            .filter(|asked| *asked != usual)
            .map(|asked| {
                if list.ended {
                    return Partway::At(asked);
                }
                first = list.index_at(asked);
                Partway::Behind(usual - asked)
            });
        let at = list.sequence_of(first);
        let mut renditions = Vec::new();
        for url in &ladder.renditions {
            let rendition = playlists.get(&fetching, url, None)?;
            renditions.push(if list.ended {
                rendition.sequence_of(from.map_or(0, |from| rendition.index_at(from.sound)))
            } else {
                at
            });
        }
        let starts = Starts {
            version,
            at,
            renditions: &renditions,
            streams_first: true,
        };
        let opened = open(&fetching, control, &ladder, &mut playlists, starts)?;
        Ok(Self {
            input: opened.map_err(|failed| failed.error)?,
            fetching,
            ladder,
            playlists,
            partway,
        })
    }

    /// Returns the input alone, which reads on in the version it reads.
    pub fn into_input(self) -> Input {
        self.input.into_input()
    }

    /// Returns `true` if the stream has an end, so that it is not live.
    pub fn ends(&self) -> bool {
        (self.input.server().reading.lists.first()).is_some_and(|list| list.playlist.ended)
    }

    /// Returns the start of each segment of the current version.
    ///
    /// Returns `None` for a live stream, and for a stream with interrupted
    /// timestamps or missing segments. `independent` says whether the master
    /// playlist promises that each segment starts with a keyframe. The media
    /// playlist can promise the same.
    pub fn listed(&self, independent: bool) -> Option<ListedSegments> {
        let list = &self.input.server().reading.lists.first()?.playlist;
        let runs_on = |segment: &hls::Segment| {
            segment.discontinuities == 0 && !segment.tags.iter().any(|tag| tag == GAP)
        };
        (list.ended && list.segments.iter().all(runs_on)).then(|| ListedSegments {
            starts: list.segments.iter().map(|segment| segment.start).collect(),
            independent: independent || says_independent(&list.tags),
        })
    }
}

impl Deref for Switching {
    type Target = Input;

    fn deref(&self) -> &Input {
        &self.input
    }
}

/// The tag of a segment its server doesn't have.
const GAP: &str = "#EXT-X-GAP";

/// Whether a playlist of `tags` says each segment starts with a keyframe.
pub(super) fn says_independent(tags: &[String]) -> bool {
    tags.iter().any(|tag| tag == "#EXT-X-INDEPENDENT-SEGMENTS")
}

/// Where an input starts.
#[derive(Clone, Copy)]
struct Starts<'a> {
    /// The version it reads.
    version: usize,
    /// The number of the segment of its playlist it reads first.
    at: u64,
    /// The same of each rendition's.
    renditions: &'a [u64],
    /// Its first segment of the version comes as it is read.
    streams_first: bool,
}

/// An input that opened, or what was to serve it, with how far it got.
type Opened = Result<ServedInput<Serving>, NotOpened<Serving>>;

/// Open `ladder`'s version from where `starts` says, as `fetching` fetches
/// and `control` picks, reading playlists into `playlists`: an error where a
/// playlist won't read.
fn open(
    fetching: &Arc<Fetching>,
    control: Control,
    ladder: &Ladder,
    playlists: &mut Playlists,
    starts: Starts,
) -> Result<Opened> {
    let Starts {
        version,
        at,
        renditions,
        streams_first,
    } = starts;
    let chosen = ladder.versions.get(version).context("no such version")?;
    let mut lists = Vec::new();
    let all = std::iter::once((&chosen.playlist, at))
        .chain(ladder.renditions.iter().zip(renditions.iter().copied()));
    for (url, number) in all {
        let playlist = playlists.get(fetching, url, None)?;
        lists.push(Listed {
            url: url.clone(),
            first: playlist.index_of(number),
            playlist,
        });
    }
    let live = !lists[0].playlist.ended;
    let serving = Serving {
        fetching: Arc::clone(fetching),
        reading: Reading::new(version, lists, streams_first),
        control,
    };
    let stop = Arc::clone(&fetching.stop);
    let options = ladder.reach.options();
    let opened =
        ffmpeg_safe::input_stream_serving(&chosen.master, move || stop(), options, serving);
    Ok(opened.map(|mut input| {
        if live {
            input.forget_length();
        }
        input
    }))
}

/// The media playlist at `url`, with a segment, importing what `variables`
/// define; its segments and maps within `reach`.
fn playlist(
    fetching: &Fetching,
    url: &str,
    variables: &hls::Variables,
    reach: Reach,
) -> Result<MediaPlaylist> {
    let fetched = (fetching
        .network
        .fetch(url, MAX_PLAYLIST_BYTES, &*fetching.stop))?
    .with_context(|| format!("{url} is too long"))?;
    let base = Url::parse(&fetched.location).or_else(|_| Url::parse(url))?;
    let text = String::from_utf8(fetched.body).context("not text")?;
    let read = MediaPlaylist::parse(&text, &base, Some(variables))
        .with_context(|| format!("{url} isn't read"))?;
    ensure!(!read.segments.is_empty(), "{url} lists no segments");
    let listed = (read.segments.iter()).flat_map(|segment| {
        std::iter::once(&segment.url).chain(segment.map.as_ref().map(|map| &map.url))
    });
    if let Some(beyond) = listed.into_iter().find(|listed| !reach.reaches(listed)) {
        bail!("{url} lists {beyond}, which Plays does not reach from it");
    }
    Ok(read)
}

/// Where the picture or sound of `streams`, each's kind and start in
/// seconds if it says, starts first, as the player's time does; 0 where
/// none says.
fn first_start(streams: impl Iterator<Item = (media::Type, Option<f64>)>) -> f64 {
    streams
        .filter(|(medium, _)| matches!(medium, media::Type::Video | media::Type::Audio))
        .filter_map(|(_, start)| start)
        .reduce(f64::min)
        .unwrap_or(0.0)
}

/// An HLS stream, read in the version the abr crate picks.
pub(super) struct Versions {
    input: ServedInput<Serving>,
    fetching: Arc<Fetching>,
    ladder: Ladder,
    playlists: Playlists,
    splice: Splice,
    /// Where the playlists' timeline starts, on the file's, in seconds.
    origin: f64,
}

impl Versions {
    /// Creates the reader for what `switching` opened.
    pub fn new(switching: Switching) -> Self {
        let input = switching.input;
        let streams: Vec<Stream> = input
            .streams()
            .map(|stream| {
                let parameters = stream.parameters();
                Stream {
                    medium: parameters.medium(),
                    id: parameters.id(),
                    time_base: stream.time_base(),
                    subtitles: ffmpeg_safe::is_subtitles(&parameters),
                }
            })
            .collect();
        let extradata = input
            .streams()
            .map(|stream| ffmpeg_safe::extradata(&stream.parameters()).to_vec())
            .collect();
        let starts = first_start(input.streams().map(|stream| {
            let start = stream.start_time();
            let seconds = start as f64 * f64::from(stream.time_base());
            let says = start != ffmpeg::ffi::AV_NOPTS_VALUE;
            (stream.parameters().medium(), says.then_some(seconds))
        }));
        // Where its first segment starts on the playlists' timeline.
        let list = &input.server().reading.lists[0];
        let first = (list.playlist.segments.get(list.first)).map_or(0.0, |segment| segment.start);
        Self {
            splice: Splice::new(streams, extradata),
            origin: starts - first,
            input,
            fetching: switching.fetching,
            ladder: switching.ladder,
            playlists: switching.playlists,
        }
    }

    /// What its input reads.
    fn reading(&self) -> &Reading {
        &self.input.server().reading
    }

    /// What couldn't be read of the stream, if anything: what was read after
    /// it doesn't follow what was read before.
    pub fn missed(&self) -> Option<&str> {
        self.fetching.missed.get().map(String::as_str)
    }

    /// Where the part starts that the server of a live stream still lists, in
    /// seconds of the streams' timeline. `None` for a stream that has an end.
    pub fn oldest(&self) -> Option<f64> {
        let list = &self.reading().lists[0].playlist;
        let first = list.segments.first().filter(|_| !list.ended)?;
        Some(first.start + self.origin)
    }

    /// Whether `input` has the first input's streams, by kind and codec.
    fn plays_as_first(&self, input: &Input) -> bool {
        input.streams().count() == self.splice.streams().len()
            && input
                .streams()
                .zip(self.splice.streams())
                .all(|(stream, first)| {
                    let parameters = stream.parameters();
                    parameters.medium() == first.medium && parameters.id() == first.id
                })
    }

    /// Go on from `input`: its streams' time bases kept, and a stream's new
    /// setup to hand on.
    fn adopt(&mut self, input: ServedInput<Serving>) {
        for (index, stream) in input.streams().enumerate() {
            let parameters = stream.parameters();
            (self.splice).follow(
                index,
                stream.time_base(),
                ffmpeg_safe::extradata(&parameters),
            );
        }
        self.input = input;
    }

    /// Segment `at` of `from`, a version's playlist, as the number of a
    /// segment of version `to`'s: as `from` numbers it if `to`'s won't
    /// read, as the version then won't open.
    fn segment_in(&mut self, from: &MediaPlaylist, at: usize, to: usize) -> u64 {
        let url = &self.ladder.versions[to].playlist;
        match self.playlists.get(&self.fetching, url, None) {
            Ok(to) => to.sequence_of(to.matching_index(from, at)),
            Err(_) => from.sequence_of(at),
        }
    }

    /// The segment numbered `at` of version `from`'s playlist, as the
    /// number of a segment of version `to`'s.
    fn number_in(&mut self, from: usize, at: u64, to: usize) -> u64 {
        let url = &self.ladder.versions[from].playlist;
        match self.playlists.get(&self.fetching, url, None) {
            Ok(list) => self.segment_in(&list, list.index_of(at), to),
            Err(_) => at,
        }
    }

    /// Open where `starts` says and go on from it: from the version the input
    /// read before, if that one won't open or plays otherwise. A segment that
    /// comes too slowly as it opens goes on in the version it was dropped for.
    fn go_on(&mut self, starts: Starts) -> Result<(), ffmpeg::Error> {
        let mut control = self.input.server().control.clone();
        match self.open_on(starts, &mut control) {
            Ok(input) => {
                self.adopt(input);
                Ok(())
            }
            Err(err) => {
                // What the opens that failed measured is known from then on.
                self.input.server_mut().control = control;
                Err(err)
            }
        }
    }

    /// The input `go_on` goes on from, `control` picking its versions and
    /// kept up with each open that fails.
    fn open_on(
        &mut self,
        mut starts: Starts,
        control: &mut Control,
    ) -> Result<ServedInput<Serving>, ffmpeg::Error> {
        let before = self.reading().version;
        for _ in 0..MAX_OPENS {
            let version = starts.version;
            let opened = open(
                &self.fetching,
                control.clone(),
                &self.ladder,
                &mut self.playlists,
                starts,
            );
            let (why, ending) = match opened {
                Ok(Ok(input)) if self.plays_as_first(&input) => return Ok(input),
                Ok(Ok(input)) => {
                    control.clone_from(&input.server().control);
                    ("plays otherwise".to_owned(), None)
                }
                Ok(Err(NotOpened { error, server })) => {
                    *control = server.control;
                    let from = Arc::clone(&server.reading.lists[0].playlist);
                    let ending = server.reading.ending.map(|ending| (ending, from));
                    (format!("won't open: {error}"), ending)
                }
                Err(err) => (format!("won't open: {err:#}"), None),
            };
            if (self.fetching.stop)() {
                return Err(ffmpeg::Error::Exit);
            }
            if let Some((ending, from)) = ending {
                starts.at = self.segment_in(&from, ending.at, ending.version);
                starts.version = ending.version;
                continue;
            }
            let name = &self.fetching.name;
            log::warn!("{name}: version {version} {why}: no more switching");
            control.fixed = true;
            if version == before {
                return Err(ffmpeg::Error::Eof);
            }
            starts.at = self.number_in(version, starts.at, before);
            starts.version = before;
        }
        Err(ffmpeg::Error::Eof)
    }

    /// The input ended as `ending` says: go on in the version it says.
    fn switch(&mut self, ending: Ending) -> Result<(), ffmpeg::Error> {
        let reading = self.reading();
        let from = Arc::clone(&reading.lists[0].playlist);
        let renditions = reading.renditions_on();
        let at = self.segment_in(&from, ending.at, ending.version);
        self.splice.switched();
        self.go_on(Starts {
            version: ending.version,
            at,
            renditions: &renditions,
            streams_first: false,
        })
    }

    /// The input read all of a live stream its server listed as it opened:
    /// go on in the same version from the segment after, once its server
    /// lists it. Its playlist is read again as FFmpeg reads one: once it is
    /// as old as its last segment is long, then every half that till it
    /// lists more. Once the version's ends, it goes on for what the
    /// renditions it read list after, till their servers end theirs. `Eof`
    /// once all is read.
    fn live_on(&mut self) -> Result<(), ffmpeg::Error> {
        let reading = self.reading();
        let version = reading.version;
        let next = reading.lists[0].playlist.sequence_of(reading.reached[0]);
        let (renditions, read) = (reading.renditions_on(), reading.renditions_read());
        let url = self.ladder.versions[version].playlist.clone();
        let mut within = None;
        loop {
            let list = self.listed(&url, within)?;
            if list.reaches(next) {
                break;
            }
            if list.ended {
                let (mut more, mut coming) = (false, false);
                let urls = self.ladder.renditions.clone();
                let reading = (urls.iter().zip(&renditions)).zip(&read);
                for ((url, &number), _) in reading.filter(|(_, read)| **read) {
                    let rendition = self.listed(url, within)?;
                    more |= rendition.reaches(number);
                    coming |= !rendition.ended;
                }
                if more {
                    break;
                }
                if !coming {
                    return Err(ffmpeg::Error::Eof);
                }
            }
            // From the version's read, or from now for its renditions': the
            // version's that ended is read no more.
            let half = list.reload_after() / 2;
            let now = self.fetching.time.now();
            let read = (self.playlists.read_at(&url)).filter(|_| !list.ended);
            (self.fetching.wait)(read.unwrap_or(now) + half);
            if (self.fetching.stop)() {
                return Err(ffmpeg::Error::Exit);
            }
            within = Some(half);
        }
        self.splice.switched();
        self.go_on(Starts {
            version,
            at: next,
            renditions: &renditions,
            streams_first: false,
        })
    }

    /// The playlist at `url`, read again if older than `within`, as
    /// `Playlists::get` reads it: `Eof` if it won't read, as the stream
    /// then ends, and `Exit` if it stopped.
    fn listed(
        &mut self,
        url: &str,
        within: Option<Duration>,
    ) -> Result<Arc<MediaPlaylist>, ffmpeg::Error> {
        match self.playlists.get(&self.fetching, url, within) {
            Ok(list) => Ok(list),
            Err(_) if (self.fetching.stop)() => Err(ffmpeg::Error::Exit),
            Err(err) => {
                let name = &self.fetching.name;
                log::warn!("{name}: it ends, as its playlist won't read again: {err:#}");
                self.fetching.miss(format_args!("{err:#}"));
                Err(ffmpeg::Error::Eof)
            }
        }
    }

    /// Go where a seek to `target`, in `AV_TIME_BASE` units, can land with
    /// `seek`: in the input it reads, if that has it and goes on in the
    /// same version, else in the version opened again where the target is.
    fn seek(
        &mut self,
        target: i64,
        seek: impl FnOnce(&mut ServedInput<Serving>) -> Result<(), ffmpeg::Error>,
        reopened_lands: bool,
    ) -> Result<(), ffmpeg::Error> {
        self.input.server_mut().control.seeked();
        self.splice.seeked();
        let seconds = target as f64 / AV_TIME_BASE - self.origin;
        let reading = &mut self.input.server_mut().reading;
        let from = reading.lists.iter().all(|list| {
            let first = list.playlist.segments.get(list.first);
            first.is_some_and(|segment| segment.start <= seconds)
        });
        // A live stream's input has what its server listed as it opened.
        let list = &reading.lists[0].playlist;
        let last = list.segments.last();
        let to = list.ended || last.is_some_and(|last| seconds < last.start + last.duration);
        if reading.ending.is_none() && from && to {
            reading.streams_first = true;
            return seek(&mut self.input);
        }
        let version = reading.goes_on_in();
        let Self {
            ladder,
            playlists,
            fetching,
            ..
        } = self;
        let renditions = (ladder.renditions.iter())
            .map(|url| playlists.number_at(fetching, url, seconds))
            .collect::<Vec<_>>();
        let at = playlists.number_at(fetching, &ladder.versions[version].playlist, seconds);
        self.go_on(Starts {
            version,
            at,
            renditions: &renditions,
            streams_first: true,
        })?;
        if reopened_lands {
            // Opened at the segment the target is in, which starts on a
            // keyframe before it.
            return Ok(());
        }
        seek(&mut self.input)
    }

    /// Open the version it reads again three segments from the end of what
    /// its server lists now, and each rendition at the same number.
    fn reopen_live(&mut self) -> Result<()> {
        self.input.server_mut().control.seeked();
        self.splice.seeked();
        let version = self.reading().goes_on_in();
        let url = &self.ladder.versions[version].playlist;
        let list = (self.playlists).get(&self.fetching, url, Some(Duration::ZERO))?;
        let at = list.sequence_of(list.default_start());
        let renditions = vec![at; self.ladder.renditions.len()];
        Ok(self.go_on(Starts {
            version,
            at,
            renditions: &renditions,
            streams_first: true,
        })?)
    }
}

impl Feed for Versions {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        loop {
            let read = self.input.read_packet();
            match (read, self.reading().ending) {
                (Ok(packet), _) => {
                    if let Some(packet) = self.splice.handed(packet) {
                        return Ok(packet);
                    }
                }
                // Stopped, or reading on past what can't be read.
                (Err(err @ (ffmpeg::Error::Exit | ffmpeg::Error::InvalidData)), _) => {
                    return Err(err);
                }
                (Err(ffmpeg::Error::Other { errno }), _)
                    if errno == ffmpeg::util::error::EAGAIN =>
                {
                    return Err(ffmpeg::Error::Other { errno });
                }
                // What the input had, all handed on.
                (Err(_), Some(ending)) => self.switch(ending)?,
                (Err(ffmpeg::Error::Eof), None) => self.live_on()?,
                (Err(err), None) => return Err(err),
            }
        }
    }

    fn seek_before(&mut self, target: i64, by: Option<usize>) -> Result<(), ffmpeg::Error> {
        self.seek(target, |input| input.seek_before(target, by), true)
    }

    fn seek_after(&mut self, target: i64) -> Result<(), ffmpeg::Error> {
        self.seek(target, |input| input.seek(target, target..), false)
    }

    fn ends_before(&self, index: usize, seconds: f64) -> bool {
        ends_before(&self.input, index, seconds)
    }

    fn go_live(&mut self, first: Option<(usize, f64)>, name: &str) -> Landing {
        if self.reading().lists[0].playlist.ended {
            // A stream that ends has no live edge.
            return Landing::default();
        }
        if let Err(err) = self.reopen_live() {
            log::warn!(
                "{name}: it plays on from where it was, as it won't open where it is now: {err:#}"
            );
        }
        first.map_or_else(Landing::default, |first| {
            read_to(|| self.read(), first, true)
        })
    }
}

#[cfg(test)]
#[path = "tests/versions.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/versions_samples.rs"]
mod samples;
