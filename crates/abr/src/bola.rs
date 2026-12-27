//! The BOLA rule, which picks a version by the amount of media that is already
//! fetched.
//!
//! BOLA stands for Buffer Occupancy based Lyapunov Algorithm. It gives each
//! version a utility, which is the logarithm of its bitrate. For each version,
//! it subtracts a cost for the media that is already fetched, then divides by
//! the size of the segment. The version with the highest result wins, so the
//! bitrate goes up as more media is fetched.
//!
//! Spiteri, Urgaonkar and Sitaraman describe the algorithm in [BOLA:
//! Near-Optimal Bitrate Adaptation for Online Videos][paper].
//!
//! # The placeholder
//!
//! The rule sometimes has less media ahead than it expects, for a reason that
//! is not a slow network. This happens after a deliberate wait, or when a
//! segment is fetched again. To avoid a drop in bitrate, the rule adds that
//! time to a placeholder, which counts as fetched media. The placeholder
//! becomes smaller when it is larger than the picked version needs.
//!
//! [paper]: https://arxiv.org/abs/1601.06748

use std::time::{Duration, Instant};

use crate::{STABLE, Segment, within};

/// The amount of fetched media, in seconds, at which the rule picks the lowest
/// bitrate and never waits.
///
/// This is `MINIMUM_BUFFER_S` in dash.js.
pub const MIN_BUFFER: f64 = 10.0;
/// The extra media that the rule keeps ahead for each version, in seconds.
///
/// This is `MINIMUM_BUFFER_PER_BITRATE_LEVEL_S` in dash.js.
pub const PER_VERSION: f64 = 2.0;
/// The part of the placeholder that remains after each segment.
///
/// This is `PLACEHOLDER_BUFFER_DECAY` in dash.js.
pub const DECAY: f64 = 0.99;

/// BOLA's parameters for a set of versions.
#[derive(Clone, Debug)]
struct Parameters {
    bitrates: Vec<f64>,
    /// Each version's utility: the log of its bitrate, the lightest's 1.
    utilities: Vec<f64>,
    /// How much what is ahead counts against utility.
    vp: f64,
    /// The utility the lightest version gets above none.
    gp: f64,
}

impl Parameters {
    /// For versions of `bitrates`, lightest first: none when none is
    /// worth more than the lightest, as with one version.
    fn new(bitrates: &[f64]) -> Option<Self> {
        let lightest = bitrates.first()?.ln();
        let utilities: Vec<f64> = bitrates.iter().map(|b| b.ln() - lightest + 1.0).collect();
        let highest =
            utilities.iter().enumerate().fold(
                0,
                |best, (at, &u)| if u > utilities[best] { at } else { best },
            );
        if highest == 0 {
            return None;
        }
        let target = STABLE.max(MIN_BUFFER + PER_VERSION * bitrates.len() as f64);
        let gp = (utilities[highest] - 1.0) / (target / MIN_BUFFER - 1.0);
        Some(Self {
            bitrates: bitrates.to_vec(),
            utilities,
            vp: MIN_BUFFER / gp,
            gp,
        })
    }

    /// The version BOLA picks with `ahead` seconds ahead: the most
    /// utility, less the cost of what is ahead, for each bit. Of two as
    /// good, the heavier.
    fn by_ahead(&self, ahead: f64) -> usize {
        let score = |at: usize| {
            (self.vp * (self.utilities[at] - 1.0 + self.gp) - ahead) / self.bitrates[at]
        };
        (1..self.bitrates.len()).fold(
            0,
            |best, at| {
                if score(at) >= score(best) { at } else { best }
            },
        )
    }

    /// The most BOLA keeps ahead at `version`, as dash.js reckons it,
    /// past which it waits.
    fn most_ahead(&self, version: usize) -> f64 {
        self.vp * (self.utilities[version] + self.gp)
    }

    /// The least BOLA wants ahead at `version`, as dash.js reckons it:
    /// what the placeholder makes up to, as it starts at `version`, and
    /// no more than after a fetch was dropped for it.
    fn least_ahead(&self, version: usize) -> f64 {
        let (bitrate, utility) = (self.bitrates[version], self.utilities[version]);
        (0..version)
            .filter(|&below| self.utilities[below] < utility)
            .map(|below| {
                let (b, u) = (self.bitrates[below], self.utilities[below]);
                self.vp * (self.gp + (bitrate * u - b * utility) / (bitrate - b))
            })
            .fold(0.0, f64::max)
    }
}

/// Whether BOLA picks by the throughput, as it starts and after a seek, or
/// by what is ahead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Startup,
    Steady,
}

/// BOLA as it goes.
#[derive(Clone, Debug)]
pub(crate) struct Bola {
    /// None when it never picks, with one version.
    parameters: Option<Parameters>,
    state: State,
    /// The version fetched now.
    version: usize,
    placeholder: f64,
    /// The furthest segment fetched, by its number.
    furthest: Option<u64>,
    /// How long the last segment fetched lasts.
    last_duration: Option<f64>,
    /// When the last segment came, till the next pick.
    last_came: Option<Instant>,
    last_pick: Option<Instant>,
}

impl Bola {
    /// BOLA for versions of `bitrates`, lightest first, fetching `version`.
    pub(crate) fn new(bitrates: &[f64], version: usize) -> Self {
        Self {
            parameters: Parameters::new(bitrates),
            state: State::Startup,
            version,
            placeholder: 0.0,
            furthest: None,
            last_duration: None,
            last_came: None,
            last_pick: None,
        }
    }

    /// Its pick at `now`, with `ahead` seconds ahead and `safe` the
    /// throughput safe to fetch at, and how long to wait before fetching:
    /// none with one version, or as it starts with no throughput yet.
    pub(crate) fn pick(
        &mut self,
        now: Instant,
        ahead: f64,
        safe: Option<f64>,
    ) -> Option<(usize, Duration)> {
        let parameters = self.parameters.as_ref()?;
        let for_throughput = within(&parameters.bitrates, safe.unwrap_or(0.0));
        if self.state == State::Startup {
            safe?;
            self.placeholder = (parameters.least_ahead(for_throughput) - ahead).max(0.0);
            self.version = for_throughput;
            if self.last_duration.is_some_and(|duration| ahead >= duration) {
                self.state = State::Steady;
            }
            return Some((for_throughput, Duration::ZERO));
        }
        self.grow_placeholder(now);
        let parameters = self.parameters.as_ref()?;
        let mut version = parameters.by_ahead(ahead + self.placeholder);
        // It moves up no further than the throughput keeps up with, and
        // never down for it, so it does not go back and forth.
        if version > self.version && version > for_throughput {
            version = for_throughput.max(self.version);
        }
        // It waits rather than fill up on a light version: first out of
        // the placeholder, then for real, unless at the heaviest.
        let mut wait = (ahead + self.placeholder - parameters.most_ahead(version)).max(0.0);
        if wait <= self.placeholder {
            self.placeholder -= wait;
            wait = 0.0;
        } else {
            wait -= self.placeholder;
            self.placeholder = 0.0;
            if version + 1 == parameters.bitrates.len() {
                wait = 0.0;
            }
        }
        self.version = version;
        Some((version, Duration::from_secs_f64(wait)))
    }

    /// The time since the last segment came, or since the last pick, is
    /// time BOLA waited: it counts as ahead.
    fn grow_placeholder(&mut self, now: Instant) {
        if let Some(since) = self.last_came.or(self.last_pick) {
            self.placeholder += now.saturating_duration_since(since).as_secs_f64();
        }
        self.last_pick = Some(now);
        self.last_came = None;
    }

    /// `segment`, asked for at `asked`, came at `came`, with `ahead`
    /// seconds ahead.
    pub(crate) fn fetched(&mut self, segment: Segment, asked: Instant, came: Instant, ahead: f64) {
        let Some(parameters) = &self.parameters else {
            return;
        };
        self.last_came = Some(came);
        let again = self
            .furthest
            .is_some_and(|furthest| segment.number <= furthest);
        if !again {
            self.furthest = Some(segment.number);
        }
        self.last_duration = Some(segment.duration);
        self.version = segment.version;
        // The placeholder no more than lets the version fetched be picked
        // as it was asked for.
        self.placeholder *= DECAY;
        let then = ahead + came.saturating_duration_since(asked).as_secs_f64();
        let most = (parameters.most_ahead(self.version) - then).max(0.0);
        self.placeholder = self.placeholder.min(most);
        // A segment fetched again added nothing ahead.
        if again {
            self.placeholder += segment.duration;
        }
    }

    /// What was ahead ran out: none counts as ahead that is not.
    pub(crate) fn ran_out(&mut self) {
        if self.state == State::Steady {
            self.placeholder = 0.0;
            self.last_pick = None;
            self.last_came = None;
        }
    }

    /// It seeked: it starts again by the throughput.
    pub(crate) fn seeked(&mut self) {
        if self.parameters.is_none() {
            return;
        }
        self.state = State::Startup;
        self.placeholder = 0.0;
        self.furthest = None;
        self.last_duration = None;
        self.last_came = None;
    }

    /// It fetches `version` now, picked by another rule.
    pub(crate) fn switched(&mut self, version: usize) {
        self.version = version;
    }

    /// A segment was dropped for `version`, with `ahead` seconds ahead:
    /// the placeholder is no more than BOLA needs to pick it.
    pub(crate) fn dropped(&mut self, version: usize, ahead: f64) {
        let Some(parameters) = &self.parameters else {
            return;
        };
        self.version = version;
        let wanted = if version > 0 {
            parameters.least_ahead(version)
        } else {
            MIN_BUFFER
        };
        self.placeholder = self.placeholder.min((wanted - ahead).max(0.0));
    }
}

#[cfg(test)]
#[path = "tests/bola.rs"]
mod tests;
