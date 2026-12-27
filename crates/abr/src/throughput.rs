//! The estimate of the download speed.

use std::time::Duration;

/// The half-life of the fast average, in units of sample weight. After this
/// much weight, the average is halfway to a new speed.
///
/// This is `throughputFastHalfLifeSeconds` in dash.js.
pub const FAST_HALF_LIFE: f64 = 3.0;
/// The half-life of the slow average, in units of sample weight.
///
/// This is `throughputSlowHalfLifeSeconds` in dash.js.
pub const SLOW_HALF_LIFE: f64 = 8.0;
/// The weight of a sample for each millisecond that its download took. A
/// download of 1 second has a weight of 1.5.
///
/// This is `weightDownloadTimeMultiplicationFactor` in dash.js.
pub const WEIGHT_PER_MS: f64 = 0.0015;
/// The part of the estimate that the rules treat as safe to use.
///
/// This is `bandwidthSafetyFactor` in dash.js.
pub const SAFETY: f64 = 0.9;

/// The measured speed of one fetch.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sample {
    /// The speed in bits per second.
    pub rate: f64,
    /// The time that the speed was measured over.
    pub took: Duration,
}

/// An estimate of the download speed, based on all samples so far.
///
/// The estimate uses two moving averages, one fast and one slow, and takes the
/// lower of the two. It therefore falls quickly when the network slows down,
/// and rises slowly when the network recovers. A sample counts more when its
/// download took longer. The dash.js library estimates in the same way.
#[derive(Clone, Default, Debug)]
pub struct Throughput {
    fast: f64,
    slow: f64,
    /// All the samples' weight together.
    weight: f64,
}

impl Throughput {
    /// Adds a sample to the estimate. A sample with a negative or non-finite
    /// rate is ignored.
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

    /// Returns the estimated speed in bits per second, or `None` if there are
    /// no samples.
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

    /// Returns the speed that is safe to use, which is the estimate multiplied
    /// by [`SAFETY`].
    pub fn safe(&self) -> Option<f64> {
        self.average().map(|average| average * SAFETY)
    }
}

#[cfg(test)]
#[path = "tests/throughput.rs"]
mod tests;
