//! How fast segments come, estimated from the fetches measured.

use std::time::Duration;

/// How long a fast estimate takes to move halfway to a new throughput,
/// in units of download time: dash.js's `throughputFastHalfLifeSeconds`.
pub const FAST_HALF_LIFE: f64 = 3.0;
/// The same for the slow estimate: `throughputSlowHalfLifeSeconds`.
pub const SLOW_HALF_LIFE: f64 = 8.0;
/// How much a sample weighs for each millisecond its download took:
/// `weightDownloadTimeMultiplicationFactor`. A download of 1 s weighs
/// 1.5 units of the half-lives.
pub const WEIGHT_PER_MS: f64 = 0.0015;
/// The share of the estimate the rules take as safe to fetch at:
/// `bandwidthSafetyFactor`.
pub const SAFETY: f64 = 0.9;

/// One fetch, measured: how fast it came, and how long it took.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sample {
    /// In bits a second.
    pub rate: f64,
    pub took: Duration,
}

/// The throughput, as dash.js estimates it: two exponentially weighted
/// moving averages of the samples, a fast one and a slow one, each weighed
/// by how long its download took. The lower of the two is the estimate,
/// so it falls as fast as the fast one and rises as slowly as the slow
/// one.
#[derive(Clone, Default, Debug)]
pub struct Throughput {
    fast: f64,
    slow: f64,
    /// All the samples' weight together.
    weight: f64,
}

impl Throughput {
    /// Take `sample` in. A rate that is not a number, or is below none, is
    /// left out.
    pub fn add(&mut self, sample: Sample) {
        if !(sample.rate.is_finite() && sample.rate >= 0.0) {
            return;
        }
        let weight = WEIGHT_PER_MS * sample.took.as_secs_f64() * 1000.0;
        let toward = |estimate: f64, half_life: f64| {
            let kept = 0.5_f64.powf(weight / half_life);
            (1.0 - kept) * sample.rate + kept * estimate
        };
        self.fast = toward(self.fast, FAST_HALF_LIFE);
        self.slow = toward(self.slow, SLOW_HALF_LIFE);
        self.weight += weight;
    }

    /// The estimate, in bits a second: none before a sample. Each average
    /// starts from none, so it is divided by the share of the weight its
    /// samples hold, as dash.js does.
    pub fn average(&self) -> Option<f64> {
        if self.weight <= 0.0 {
            return None;
        }
        let corrected = |estimate: f64, half_life: f64| {
            estimate / (1.0 - 0.5_f64.powf(self.weight / half_life))
        };
        let fast = corrected(self.fast, FAST_HALF_LIFE);
        let slow = corrected(self.slow, SLOW_HALF_LIFE);
        Some(fast.min(slow))
    }

    /// What the rules take as safe to fetch at: `SAFETY` of the estimate.
    pub fn safe(&self) -> Option<f64> {
        self.average().map(|average| average * SAFETY)
    }
}

#[cfg(test)]
#[path = "tests/throughput.rs"]
mod tests;
