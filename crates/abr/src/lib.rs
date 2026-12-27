//! Chooses which version of a stream to fetch next.
//!
//! A stream is often available in several versions, each with a different
//! bitrate. A player that picks a version with a high bitrate gets a better
//! picture, but it can run out of media if the network is too slow. This crate
//! makes that choice for each segment. This is known as adaptive bitrate
//! streaming.
//!
//! The rules and their default values are a port of [dash.js]. This crate has
//! no network access and no clock of its own. You report what you fetched and
//! when, and [`Abr`] tells you what to fetch next.
//!
//! # How a version is picked
//!
//! Several rules each propose a version, and the proposal with the lowest
//! bitrate wins. The [`Rule`] type lists them:
//!
//! - The throughput rule picks the highest bitrate that the measured download
//!   speed can carry.
//! - The BOLA rule picks by the amount of media that is already fetched. It
//!   replaces the throughput rule when enough is fetched. See the [`bola`]
//!   module.
//! - The insufficient buffer rule moves to a lower bitrate when playback is
//!   about to run out of media.
//! - The switch history rule avoids a version that playback had to leave too
//!   often. See the [`history`] module.
//!
//! A fetch can also be too slow to finish in time. [`Abr::abandon`] says when
//! to drop it and fetch the segment again in a version with a lower bitrate.
//!
//! # Examples
//!
//! ```
//! use std::time::{Duration, Instant};
//!
//! use abr::{Abr, Buffer, Fetch, Segment, Throughput};
//!
//! // Three versions, from the lowest bitrate to the highest.
//! let mut abr = Abr::new(&[500_000, 2_000_000, 6_000_000]).unwrap();
//! let mut throughput = Throughput::default();
//! let mut buffer = Buffer { ahead: 0.0, ended: false };
//! let start = Instant::now();
//!
//! // A segment of 4 seconds comes in two pieces, half a second apart.
//! let segment = Segment { version: abr.version(), number: 0, duration: 4.0 };
//! let mut fetch = Fetch::new(start, Some(1_000_000));
//! fetch.piece(start + Duration::from_millis(100), 100_000);
//! fetch.piece(start + Duration::from_millis(600), 900_000);
//! let end = start + Duration::from_millis(600);
//!
//! throughput.add(fetch.sample().unwrap());
//! abr.fetched(end, segment, &fetch, buffer);
//! buffer.ahead += segment.duration;
//!
//! // The network is fast, so the next segment has the highest bitrate.
//! let pick = abr.pick(end, buffer, 4.0, &throughput);
//! assert_eq!(pick.version, 2);
//! ```
//!
//! [dash.js]: https://github.com/Dash-Industry-Forum/dash.js

#![forbid(unsafe_code)]

pub mod bola;
mod fetch;
pub mod history;
pub mod throughput;

use std::collections::BTreeSet;
use std::fmt;
use std::time::{Duration, Instant};

pub use fetch::Fetch;
pub use throughput::{Sample, Throughput};

use bola::Bola;
use history::History;

/// The bitrate that limits the first version, in bits per second.
///
/// This is `initialBitrate` for video in dash.js.
pub const START: f64 = 1_000_000.0;
/// The amount of fetched media, in seconds, at which the BOLA rule replaces
/// the throughput rule.
///
/// This is `hybridSwitchBufferTime` in dash.js.
pub const BOLA_FROM: f64 = 12.0;
/// The amount of fetched media, in seconds, below which the throughput rule
/// replaces the BOLA rule again. It is half of [`BOLA_FROM`].
pub const BOLA_TO: f64 = BOLA_FROM / 2.0;
/// The amount of fetched media, in seconds, below which playback counts as out
/// of media. It does not apply when the stream is fetched to its end.
///
/// This is `stallThreshold` in dash.js.
pub const RAN_OUT: f64 = 0.3;
/// The amount of fetched media, in seconds, above which a slow fetch is not
/// dropped.
///
/// The BOLA rule also aims to keep this much media ahead at the highest
/// bitrate. It aims for more when there are more than 4 versions. This is
/// `bufferTimeDefault` in dash.js.
pub const STABLE: f64 = 18.0;
/// The part of the measured throughput that the insufficient buffer rule
/// relies on.
///
/// This is `insufficientBufferRule.throughputSafetyFactor` in dash.js.
pub const INSUFFICIENT_SAFETY: f64 = 0.7;
/// The number of segments that must arrive before the insufficient buffer rule
/// applies. The count starts again after a seek.
///
/// This is `insufficientBufferRule.segmentIgnoreCount` in dash.js.
pub const SETTLING: u32 = 2;
/// The longest time that a fetch can take, as a multiple of the duration of
/// its segment. A slower fetch is dropped.
///
/// This is `abandonDurationMultiplier` in dash.js.
pub const ABANDON_SLOWER: f64 = 1.8;
/// The time after the first piece of a segment before its speed is judged.
///
/// This is `minSegmentDownloadTimeThresholdInMs` in dash.js.
pub const ABANDON_AFTER: Duration = Duration::from_millis(500);
/// The number of pieces of a segment that must arrive before its speed is
/// judged.
///
/// This is `minThroughputSamplesThreshold` in dash.js.
pub const ABANDON_PIECES: usize = 6;
/// The time after a dropped fetch during which the bitrate can only go down.
///
/// This is `abandonLoadTimeout` in dash.js.
pub const HOLD: Duration = Duration::from_secs(10);

/// The media that is fetched but not yet played.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Buffer {
    /// The amount of media, in seconds.
    pub ahead: f64,
    /// Whether the stream is fetched to its end.
    pub ended: bool,
}

impl Buffer {
    fn ran_out(self) -> bool {
        self.ahead < RAN_OUT && !self.ended
    }
}

/// A segment of the stream, in one of its versions.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Segment {
    /// The index of the version, in the list that [`Abr::new`] was given.
    pub version: usize,
    /// The number of the segment. Later segments have higher numbers, and a
    /// segment has the same number in every version.
    pub number: u64,
    /// The duration in seconds.
    pub duration: f64,
}

/// The answer of [`Abr::pick`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pick {
    /// The index of the version to fetch the next segment in.
    pub version: usize,
    /// The time to wait before the fetch starts.
    pub wait: Duration,
    /// The rule that picked the version. It is `None` when no rule applied and
    /// the version did not change.
    pub by: Option<Rule>,
}

/// A rule that proposes a version.
///
/// The [front page](crate#how-a-version-is-picked) describes how the rules
/// work together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    /// Picks by the measured download speed.
    Throughput,
    /// Picks by the amount of media that is already fetched.
    Bola,
    /// Lowers the bitrate when playback is about to run out of media.
    InsufficientBuffer,
    /// Avoids a version that playback had to leave too often.
    SwitchHistory,
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Throughput => "the throughput",
            Self::Bola => "BOLA",
            Self::InsufficientBuffer => "what is ahead",
            Self::SwitchHistory => "the switch history",
        })
    }
}

/// Decides which version of a stream to fetch.
///
/// Call [`pick`](Self::pick) before each segment and
/// [`fetched`](Self::fetched) after it. Call [`abandon`](Self::abandon) while
/// a segment arrives, and [`seeked`](Self::seeked) after a seek.
#[derive(Clone, Debug)]
pub struct Abr {
    bitrates: Vec<f64>,
    version: usize,
    /// BOLA, from its first pick, as dash.js makes it.
    bola: Option<Bola>,
    bola_picks: bool,
    ran_out: bool,
    /// Segments the insufficient buffer rule still waits for.
    settling: u32,
    history: History,
    /// The segments dropped, by their number.
    dropped: BTreeSet<u64>,
    /// Till when it moves only down, after a fetch was dropped.
    held_till: Option<Instant>,
}

impl Abr {
    /// Creates a decision maker for versions with these `bitrates`, in bits
    /// per second.
    ///
    /// The bitrates must be in order, with the lowest first. The first version
    /// is the highest one that is within [`START`].
    ///
    /// Returns `None` if the list is empty, if it is not in order, or if a
    /// bitrate is zero.
    pub fn new(bitrates: &[u64]) -> Option<Self> {
        if bitrates.is_empty()
            || bitrates.contains(&0)
            || bitrates.windows(2).any(|pair| pair[1] < pair[0])
        {
            return None;
        }
        let bitrates: Vec<f64> = bitrates.iter().map(|&b| b as f64).collect();
        Some(Self {
            version: within(&bitrates, START),
            bitrates,
            bola: None,
            bola_picks: false,
            ran_out: false,
            settling: SETTLING,
            history: History::default(),
            dropped: BTreeSet::new(),
            held_till: None,
        })
    }

    /// Creates a decision maker that starts at `version`.
    ///
    /// Returns `None` in the same cases as [`Abr::new`], and also if there is
    /// no such version.
    pub fn starting_at(bitrates: &[u64], version: usize) -> Option<Self> {
        let abr = Self::new(bitrates)?;
        (version < abr.bitrates.len()).then_some(Self { version, ..abr })
    }

    /// Returns the index of the current version.
    pub fn version(&self) -> usize {
        self.version
    }

    /// Picks the version for the next segment.
    ///
    /// The segment lasts `duration` seconds. Pass the current time as `now`,
    /// the media that is fetched as `buffer`, and the measured download speed
    /// as `throughput`.
    pub fn pick(
        &mut self,
        now: Instant,
        buffer: Buffer,
        duration: f64,
        throughput: &Throughput,
    ) -> Pick {
        self.watch(buffer);
        let held = self.held_till.is_some_and(|till| now < till);
        let mut wait = Duration::ZERO;
        let first = if self.bola_picks {
            let version = self.version;
            let bitrates = &self.bitrates;
            let bola = self
                .bola
                .get_or_insert_with(|| Bola::new(bitrates, version));
            bola.pick(now, buffer.ahead, throughput.safe())
                .map(|(version, bola_wait)| {
                    wait = bola_wait;
                    (version, Rule::Bola)
                })
        } else {
            throughput
                .safe()
                .filter(|_| !held && !buffer.ran_out())
                .map(|safe| (within(&self.bitrates, safe), Rule::Throughput))
        };
        let picks = [
            first,
            self.insufficient(buffer, duration, throughput)
                .map(|version| (version, Rule::InsufficientBuffer)),
            self.history
                .pick(self.bitrates.len())
                .map(|version| (version, Rule::SwitchHistory)),
        ];
        let lightest = picks.into_iter().flatten().reduce(|lightest, pick| {
            if self.bitrates[pick.0] < self.bitrates[lightest.0] {
                pick
            } else {
                lightest
            }
        });
        let Some((version, rule)) = lightest else {
            return Pick {
                version: self.version,
                wait,
                by: None,
            };
        };
        self.history.push(self.version, version);
        if version != self.version && (!held || version < self.version) {
            self.version = version;
            if let Some(bola) = &mut self.bola {
                bola.switched(version);
            }
        }
        Pick {
            version: self.version,
            wait,
            by: (self.version == version).then_some(rule),
        }
    }

    /// The insufficient buffer rule's pick.
    fn insufficient(
        &self,
        buffer: Buffer,
        duration: f64,
        throughput: &Throughput,
    ) -> Option<usize> {
        if self.settling > 0 || duration.is_nan() || duration <= 0.0 {
            return None;
        }
        if buffer.ran_out() {
            return Some(0);
        }
        let bitrate = throughput.average()? * INSUFFICIENT_SAFETY * buffer.ahead / duration;
        (bitrate > 0.0).then(|| within(&self.bitrates, bitrate))
    }

    /// Reports that `segment` arrived completely.
    ///
    /// Pass the time of arrival as `now`, and the media that was fetched
    /// before this segment as `buffer`. A segment of an unknown version is
    /// ignored.
    pub fn fetched(&mut self, now: Instant, segment: Segment, fetch: &Fetch, buffer: Buffer) {
        if segment.version >= self.bitrates.len() {
            return;
        }
        self.watch(buffer);
        self.settling = self.settling.saturating_sub(1);
        if let Some(bola) = &mut self.bola {
            bola.fetched(segment, fetch.asked(), now, buffer.ahead);
        }
    }

    /// Decides whether to drop a segment that is still arriving.
    ///
    /// Returns the version to fetch the segment in instead, or `None` to let
    /// the fetch continue. A segment is dropped at most once. After that, the
    /// bitrate can only go down for the time of [`HOLD`].
    pub fn abandon(
        &mut self,
        now: Instant,
        segment: Segment,
        fetch: &Fetch,
        buffer: Buffer,
    ) -> Option<usize> {
        if segment.version >= self.bitrates.len() {
            return None;
        }
        self.watch(buffer);
        if self.dropped.contains(&segment.number) || buffer.ahead > STABLE {
            return None;
        }
        let (first, size) = (fetch.first()?, fetch.size()?);
        if fetch.pieces() < ABANDON_PIECES
            || now.saturating_duration_since(first) <= ABANDON_AFTER
            || fetch.bytes() >= size
        {
            return None;
        }
        let rate = fetch.sample()?.rate;
        let takes = size as f64 * 8.0 / rate;
        if takes < segment.duration * ABANDON_SLOWER {
            return None;
        }
        let version = within(&self.bitrates, rate);
        let left = (size - fetch.bytes()) as f64;
        let whole = size as f64 * self.bitrates[version] / self.bitrates[segment.version];
        if left <= whole {
            return None;
        }
        self.dropped.insert(segment.number);
        self.held_till = Some(now + HOLD);
        self.history.clear();
        self.version = version;
        if let Some(bola) = &mut self.bola {
            bola.dropped(version, buffer.ahead);
        }
        Some(version)
    }

    /// Reports that the user moved to another position in the stream.
    ///
    /// The BOLA rule starts again from the measured throughput. The
    /// insufficient buffer rule waits for [`SETTLING`] segments again.
    pub fn seeked(&mut self) {
        self.settling = SETTLING;
        if let Some(bola) = &mut self.bola {
            bola.seeked();
        }
    }

    /// Hand over between the throughput rule and BOLA by what is ahead,
    /// and tell BOLA once what was ahead ran out.
    fn watch(&mut self, buffer: Buffer) {
        self.bola_picks = buffer.ahead >= if self.bola_picks { BOLA_TO } else { BOLA_FROM };
        let ran_out = buffer.ran_out();
        if ran_out
            && !self.ran_out
            && let Some(bola) = &mut self.bola
        {
            bola.ran_out();
        }
        self.ran_out = ran_out;
    }
}

/// The heaviest of versions of `bitrates`, lightest first, within
/// `bitrate`: the lightest when none is.
fn within(bitrates: &[f64], bitrate: f64) -> usize {
    bitrates.iter().rposition(|&b| b <= bitrate).unwrap_or(0)
}

#[cfg(test)]
#[path = "tests/abr.rs"]
mod tests;
