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

/// The bitrate the first version is picked by, in bits a second: dash.js's
/// `initialBitrate` for video.
pub const START: f64 = 1_000_000.0;
/// What is ahead, in seconds, at which BOLA takes over from the throughput
/// rule: `hybridSwitchBufferTime`.
pub const BOLA_FROM: f64 = 12.0;
/// What is ahead, in seconds, below which the throughput rule takes back
/// over from BOLA: half of `BOLA_FROM`.
pub const BOLA_TO: f64 = BOLA_FROM / 2.0;
/// What is ahead, in seconds, below which it ran out, unless it is fetched
/// to the end: `stallThreshold`.
pub const RAN_OUT: f64 = 0.3;
/// What is ahead, in seconds, past which a fetch is not dropped, and which
/// BOLA keeps ahead at the heaviest version, or more with more than 4
/// versions: `bufferTimeDefault`.
pub const STABLE: f64 = 18.0;
/// The share of the throughput the insufficient buffer rule takes as
/// coming: `insufficientBufferRule.throughputSafetyFactor`.
pub const INSUFFICIENT_SAFETY: f64 = 0.7;
/// How many segments the insufficient buffer rule waits for, as it starts
/// and after a seek: `insufficientBufferRule.segmentIgnoreCount`.
pub const SETTLING: u32 = 2;
/// How many times as long as it plays a segment may take to come before it
/// is dropped: `abandonDurationMultiplier`.
pub const ABANDON_SLOWER: f64 = 1.8;
/// How long after its first piece a segment's speed is judged:
/// `minSegmentDownloadTimeThresholdInMs`.
pub const ABANDON_AFTER: Duration = Duration::from_millis(500);
/// How many pieces of a segment its speed is judged by:
/// `minThroughputSamplesThreshold`.
pub const ABANDON_PIECES: usize = 6;
/// How long after a fetch was dropped it moves only down:
/// `abandonLoadTimeout`.
pub const HOLD: Duration = Duration::from_secs(10);

/// What is fetched ahead of where it plays.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Buffer {
    /// In seconds.
    pub ahead: f64,
    /// Whether it is fetched to the end of the stream.
    pub ended: bool,
}

impl Buffer {
    fn ran_out(self) -> bool {
        self.ahead < RAN_OUT && !self.ended
    }
}

/// A segment of the stream.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Segment {
    /// The version it is of.
    pub version: usize,
    /// Its number: a later segment has a higher one, and the same segment
    /// has the same in every version.
    pub number: u64,
    /// How long it plays, in seconds.
    pub duration: f64,
}

/// What [`Abr::pick`] says.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pick {
    pub version: usize,
    /// How long to wait before fetching it.
    pub wait: Duration,
    /// The rule that picked it: none when it stays as no rule picked.
    pub by: Option<Rule>,
}

/// A rule that picks a version.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    Throughput,
    Bola,
    InsufficientBuffer,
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

/// Which version of a stream to fetch, as it goes.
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
    /// For versions of `bitrates`, in bits a second, lightest first: none
    /// for no versions, a bitrate of none, or versions out of order.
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

    /// As [`Abr::new`], starting at `version` instead of within
    /// [`START`]: none also for a version it does not have.
    pub fn starting_at(bitrates: &[u64], version: usize) -> Option<Self> {
        let abr = Self::new(bitrates)?;
        (version < abr.bitrates.len()).then_some(Self { version, ..abr })
    }

    /// The version it fetches now.
    pub fn version(&self) -> usize {
        self.version
    }

    /// The version to fetch the next segment in, which lasts `duration`
    /// seconds, at `now`, with `buffer` ahead and `throughput` measured.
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

    /// `segment` came at `now`, as `fetch` says, with `buffer` ahead
    /// before it. A segment of a version it does not have is left out.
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

    /// Whether to drop `segment`, which comes as `fetch` says, at `now`,
    /// with `buffer` ahead: the version to fetch it in instead.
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

    /// It seeked: BOLA starts again by the throughput, and the
    /// insufficient buffer rule waits for segments again.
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
