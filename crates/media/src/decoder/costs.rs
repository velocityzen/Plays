//! Measures how long the work of a video decoder takes.
//!
//! It measures how long the decoder needs to show a frame again after it was
//! closed, and how long a frame stays inside the decoder.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::clock::Time;

/// How many of the packets decoded last it knows the cost of (`Spent`):
/// seconds of them.
const SPENT_KEPT: usize = 1024;
/// The most packets noted as in the decoder, their frames not out: more
/// are those left out, made into none.
const MAX_IN_FLIGHT: usize = 64;

pub(super) struct Costs {
    /// How long opening it took.
    pub(super) opened_in: Duration,
    /// What decoding on from the keyframe before each packet it decoded
    /// last took.
    spent: Spent,
    /// What decoding the packet it decodes took so far.
    decoding: Duration,
    /// The packets given to the decoder whose frames haven't come out, by
    /// their time, with when each was given: those left out among them
    /// that others refer to come out too.
    pub(super) in_flight: VecDeque<(f64, Instant)>,
    /// How long the last frame out took to come out after its packet went
    /// in.
    latency: Duration,
}

impl Costs {
    pub(super) fn new(opened_in: Duration) -> Self {
        Self {
            opened_in,
            spent: Spent::default(),
            decoding: Duration::ZERO,
            in_flight: VecDeque::new(),
            latency: Duration::ZERO,
        }
    }

    /// Opening it again and decoding on to the frame at `time`, or
    /// `within` of it, from the keyframe before it, as it last did.
    pub(super) fn wake(&self, time: f64, within: f64) -> Option<Duration> {
        Some(self.opened_in + self.spent.to(time, within)?)
    }

    /// Another packet is decoded from here on.
    pub(super) fn next_packet(&mut self) {
        self.decoding = Duration::ZERO;
    }

    /// Decoding the packet took this much more.
    pub(super) fn add(&mut self, took: Duration) {
        self.decoding += took;
    }

    /// The packet at `time` is decoded: a keyframe or not, `referred_to`
    /// by others or not.
    pub(super) fn decoded(&mut self, time: Option<f64>, key: bool, referred_to: bool) {
        self.spent.note(time, key, referred_to, self.decoding);
    }

    /// The packet at `time` went in at `given`.
    pub(super) fn went_in(&mut self, time: f64, given: Instant) {
        if self.in_flight.len() >= MAX_IN_FLIGHT {
            self.in_flight.pop_front();
        }
        self.in_flight.push_back((time, given));
    }

    /// The frame at `pts` came out, by the player's `time`, its packet
    /// within `half` a frame of it: those before it, left out, never will.
    pub(super) fn came_out(&mut self, pts: f64, half: f64, time: &Time) {
        if let Some(&(_, given)) =
            (self.in_flight.iter()).find(|&&(time, _)| (time - pts).abs() < half)
        {
            self.latency = time.cost_now().saturating_duration_since(given);
        }
        self.in_flight.retain(|&(time, _)| time >= pts + half);
    }

    /// After a seek: what's in it won't come out.
    pub(super) fn reset(&mut self) {
        self.in_flight.clear();
    }

    pub(super) fn latency(&self) -> Duration {
        self.latency
    }
}

/// What decoding took from the keyframe before each of the packets
/// decoded last, by their time: near enough what decoding from that
/// keyframe again to show one of their frames takes, as after a seek,
/// which decodes on the way those others refer to alone.
#[derive(Default)]
struct Spent {
    /// Since the last keyframe, of the packets referred to.
    since_key: Duration,
    /// Each packet's time, and what decoding on to it took since its
    /// keyframe, the last first.
    at: VecDeque<(f64, Duration)>,
}

impl Spent {
    /// Note a packet at `time` decoded in `took`: a keyframe or not,
    /// `referred_to` by others or not.
    fn note(&mut self, time: Option<f64>, key: bool, referred_to: bool, took: Duration) {
        if key {
            self.since_key = Duration::ZERO;
        }
        let to_it = self.since_key + took;
        if key || referred_to {
            self.since_key = to_it;
        }
        if let Some(time) = time {
            self.at.push_front((time, to_it));
            self.at.truncate(SPENT_KEPT);
        }
    }

    /// What decoding on to the frame at `time` took from its keyframe:
    /// to the packet nearest it, `within` of it; none where none is.
    fn to(&self, time: f64, within: f64) -> Option<Duration> {
        self.at
            .iter()
            .filter(|(at, _)| (at - time).abs() <= within)
            .min_by(|(a, _), (b, _)| (a - time).abs().total_cmp(&(b - time).abs()))
            .map(|&(_, spent)| spent)
    }
}

#[cfg(test)]
#[path = "tests/costs.rs"]
mod tests;
