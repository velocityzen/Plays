//! The emulated network, with its speed limit and its delays.
//!
//! All fetched bytes pass a limit that the user sets with a slider. While the
//! network is cut, no bytes pass. Answers to senders can also be late, like
//! those of a slow device. Each answer then has a random delay, up to the
//! maximum that the user sets with a second slider.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use network::lock;
use serde::{Deserialize, Serialize};

/// The lowest speed of the slider, in bits per second.
pub const MIN_SPEED: f64 = 500_000.0;
/// The highest speed limit of the slider, in bits per second. The end of the
/// slider means no limit.
pub const MAX_SPEED: f64 = 500_000_000.0;

/// The speed of the network.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Speed {
    /// A limit, in bits per second.
    Limited(f64),
    /// No limit.
    Unlimited,
}

impl Speed {
    /// Returns the speed at the slider position `share`, from 0 to 1.
    ///
    /// 0 is [`MIN_SPEED`] and 1 is no limit. The scale is logarithmic.
    pub fn at(share: f64) -> Self {
        if share >= 1.0 {
            return Self::Unlimited;
        }
        let share = share.max(0.0);
        Self::Limited(MIN_SPEED * (MAX_SPEED / MIN_SPEED).powf(share))
    }

    /// Returns the slider position of this speed, from 0 to 1.
    pub fn share(self) -> f64 {
        match self {
            Self::Limited(bits) => {
                ((bits / MIN_SPEED).ln() / (MAX_SPEED / MIN_SPEED).ln()).clamp(0.0, 1.0)
            }
            Self::Unlimited => 1.0,
        }
    }

    /// Returns the text that the slider shows.
    pub fn name(self) -> String {
        match self {
            Self::Limited(bits) => rate(bits),
            Self::Unlimited => "Unlimited".into(),
        }
    }
}

/// Returns `bits` per second as text, in Mbit/s, or in kbit/s below 1 Mbit/s.
pub fn rate(bits: f64) -> String {
    if bits >= 1e6 {
        format!("{:.1} Mbit/s", bits / 1e6)
    } else {
        format!("{:.0} kbit/s", bits / 1e3)
    }
}

/// The largest delay that the slider can set.
pub const MAX_DELAY: Duration = Duration::from_secs(2);

/// The delay of the answers to senders.
///
/// Each answer has a random delay from 0 to a maximum. The value is this
/// maximum in milliseconds.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Late(u32);

impl Late {
    /// Returns the delay at the slider position `share`, from 0 to 1.
    ///
    /// 0 is no delay and 1 is [`MAX_DELAY`]. The maximum changes in steps of 10
    /// milliseconds.
    pub fn at(share: f64) -> Self {
        let steps = MAX_DELAY.as_millis() as f64 / 10.0;
        Self((share.clamp(0.0, 1.0) * steps).round() as u32 * 10)
    }

    /// Returns the slider position of this delay, from 0 to 1.
    pub fn share(self) -> f64 {
        (f64::from(self.0) / MAX_DELAY.as_millis() as f64).clamp(0.0, 1.0)
    }

    /// Returns the maximum delay.
    #[cfg(test)]
    pub fn max(self) -> Duration {
        Duration::from_millis(self.0.into())
    }

    /// Returns the text that the slider shows.
    pub fn name(self) -> String {
        match self.0 {
            0 => "At once".into(),
            ms => format!("Up to {ms} ms"),
        }
    }

    /// Returns the delay for one answer, which `random` picks between 0 and
    /// the maximum. All delays are equally likely.
    pub fn pick(self, random: &mut fastrand::Rng) -> Duration {
        Duration::from_millis(random.u64(0..=u64::from(self.0)))
    }
}

/// The state of the emulated network.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Set {
    /// The speed of the network.
    pub speed: Speed,
    /// Whether the network is cut, so that no bytes pass.
    pub cut: bool,
}

/// The speed limit for the fetches of one loader.
///
/// It counts the bytes that were received but have not passed the limit yet.
#[derive(Clone, Debug)]
pub struct Limit {
    set: Set,
    owed: f64,
    at: Instant,
}

impl Limit {
    /// Creates a limit for the network state `set`, starting at `now`.
    pub fn new(set: Set, now: Instant) -> Self {
        Self {
            set,
            owed: 0.0,
            at: now,
        }
    }

    /// Adds `bytes` that were received at `now`. They then pass at the current
    /// speed.
    pub fn take(&mut self, now: Instant, bytes: usize) {
        self.settle(now);
        self.owed += bytes as f64;
    }

    /// Returns the time when all received bytes have passed the limit, or
    /// `None` while the network is cut.
    pub fn passed_at(&self) -> Option<Instant> {
        if self.set.cut {
            return None;
        }
        match self.set.speed {
            Speed::Unlimited => Some(self.at),
            Speed::Limited(bits) => Some(self.at + Duration::from_secs_f64(self.owed * 8.0 / bits)),
        }
    }

    /// Changes the network state from `now` on. The bytes that have not passed
    /// yet use the new speed.
    pub fn set(&mut self, now: Instant, set: Set) {
        self.settle(now);
        self.set = set;
    }

    /// What passed till `now`, at the speed set.
    fn settle(&mut self, now: Instant) {
        if now > self.at && !self.set.cut {
            let passed = match self.set.speed {
                Speed::Unlimited => self.owed,
                Speed::Limited(bits) => (now - self.at).as_secs_f64() * bits / 8.0,
            };
            self.owed = (self.owed - passed).max(0.0);
        }
        self.at = self.at.max(now);
    }
}

/// The emulated network that all players share.
///
/// It tells the players when its speed or its connection changes.
pub struct Network {
    state: Mutex<State>,
}

struct State {
    set: Set,
    late: Late,
    told: Vec<Told>,
}

/// A callback that gets the network state. It returns `false` when it needs no
/// more calls.
pub type Told = Box<dyn Fn(Set) -> bool + Send>;

impl Network {
    /// Creates a connected network with the speed `speed` and no delay.
    pub fn new(speed: Speed) -> Self {
        Self {
            state: Mutex::new(State {
                set: Set { speed, cut: false },
                late: Late::default(),
                told: Vec::new(),
            }),
        }
    }

    /// Returns the current state.
    pub fn get(&self) -> Set {
        lock(&self.state).set
    }

    /// Sets the speed.
    pub fn set_speed(&self, speed: Speed) {
        self.change(|set| set.speed = speed);
    }

    /// Cuts the network, or connects it again.
    pub fn set_cut(&self, cut: bool) {
        self.change(|set| set.cut = cut);
    }

    /// Returns the delay of the answers to senders.
    pub fn late(&self) -> Late {
        lock(&self.state).late
    }

    /// Sets the delay of the answers to senders.
    pub fn set_late(&self, late: Late) {
        lock(&self.state).late = late;
    }

    /// Calls `to` with the current state now, and again after each change.
    ///
    /// The calls stop when `to` returns `false`. The network is locked during
    /// a call, so `to` must not use this [`Network`].
    pub fn subscribe(&self, to: Told) {
        let mut state = lock(&self.state);
        if to(state.set) {
            state.told.push(to);
        }
    }

    fn change(&self, change: impl FnOnce(&mut Set)) {
        let mut state = lock(&self.state);
        change(&mut state.set);
        let set = state.set;
        state.told.retain(|to| to(set));
    }
}

#[cfg(test)]
#[path = "tests/speed.rs"]
mod tests;
