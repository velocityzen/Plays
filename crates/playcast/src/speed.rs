//! The network's speed, as the slider sets it, and the limit every fetch
//! goes through: bytes pass at that speed, and none while the network is
//! cut. And how late answers to senders come, as a device slow to answer
//! is: each a random time late, up to the most its slider sets.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use network::lock;
use serde::{Deserialize, Serialize};

/// The slowest the slider goes, in bits per second.
pub const SLOWEST: f64 = 500_000.0;
/// The fastest it limits to, in bits per second: past it, there's no
/// limit.
pub const FASTEST: f64 = 500_000_000.0;

/// How fast the network is.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Speed {
    /// This many bits a second.
    Limited(f64),
    Unlimited,
}

impl Speed {
    /// The speed at `share` of the slider, from the slowest at 0 to none
    /// at 1, on a log scale.
    pub fn at(share: f64) -> Self {
        if share >= 1.0 {
            return Self::Unlimited;
        }
        let share = share.max(0.0);
        Self::Limited(SLOWEST * (FASTEST / SLOWEST).powf(share))
    }

    /// Where it is on the slider.
    pub fn share(self) -> f64 {
        match self {
            Self::Limited(bits) => {
                ((bits / SLOWEST).ln() / (FASTEST / SLOWEST).ln()).clamp(0.0, 1.0)
            }
            Self::Unlimited => 1.0,
        }
    }

    /// As the slider says it.
    pub fn name(self) -> String {
        match self {
            Self::Limited(bits) => rate(bits),
            Self::Unlimited => "Unlimited".into(),
        }
    }
}

/// `bits` a second, said in Mbit/s, or kbit/s under one.
pub fn rate(bits: f64) -> String {
    if bits >= 1e6 {
        format!("{:.1} Mbit/s", bits / 1e6)
    } else {
        format!("{:.0} kbit/s", bits / 1e3)
    }
}

/// The latest the slider sets an answer to a sender to come.
pub const LATEST: Duration = Duration::from_secs(2);

/// How late each answer to a sender comes: a random time from none up to
/// the most, in milliseconds.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Late(u32);

impl Late {
    /// At `share` of the slider: from none at 0 to `LATEST` at 1, in
    /// steps of 10 ms.
    pub fn at(share: f64) -> Self {
        let steps = LATEST.as_millis() as f64 / 10.0;
        Self((share.clamp(0.0, 1.0) * steps).round() as u32 * 10)
    }

    /// Where it is on the slider.
    pub fn share(self) -> f64 {
        (f64::from(self.0) / LATEST.as_millis() as f64).clamp(0.0, 1.0)
    }

    /// The latest an answer comes.
    #[cfg(test)]
    pub fn most(self) -> Duration {
        Duration::from_millis(self.0.into())
    }

    /// As the slider says it.
    pub fn name(self) -> String {
        match self.0 {
            0 => "At once".into(),
            ms => format!("Up to {ms} ms"),
        }
    }

    /// How late one answer comes, as `random` picks: from none up to the
    /// most, each as likely.
    pub fn pick(self, random: &mut fastrand::Rng) -> Duration {
        Duration::from_millis(random.u64(0..=u64::from(self.0)))
    }
}

/// What the network is: its speed, and whether it's cut.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Set {
    pub speed: Speed,
    pub cut: bool,
}

/// One limit for what's fetched: what it's owed, the bytes taken that
/// haven't passed yet, as of when it last looked.
#[derive(Clone, Debug)]
pub struct Limit {
    set: Set,
    owed: f64,
    at: Instant,
}

impl Limit {
    pub fn new(set: Set, now: Instant) -> Self {
        Self {
            set,
            owed: 0.0,
            at: now,
        }
    }

    /// Take `bytes` that came at `now`, to pass at the speed set.
    pub fn take(&mut self, now: Instant, bytes: usize) {
        self.settle(now);
        self.owed += bytes as f64;
    }

    /// When what it took has passed: none while the network's cut.
    pub fn passed_at(&self) -> Option<Instant> {
        if self.set.cut {
            return None;
        }
        match self.set.speed {
            Speed::Unlimited => Some(self.at),
            Speed::Limited(bits) => Some(self.at + Duration::from_secs_f64(self.owed * 8.0 / bits)),
        }
    }

    /// Set the network as `set` from `now`: what's owed passes at its
    /// speed from then.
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

/// The network every fetch goes through: what it's set to, told to the
/// players fetching as it changes.
pub struct Network {
    state: Mutex<State>,
}

struct State {
    set: Set,
    late: Late,
    told: Vec<Told>,
}

/// What's told what the network is set to: whether it still listens.
pub type Told = Box<dyn Fn(Set) -> bool + Send>;

impl Network {
    pub fn new(speed: Speed) -> Self {
        Self {
            state: Mutex::new(State {
                set: Set { speed, cut: false },
                late: Late::default(),
                told: Vec::new(),
            }),
        }
    }

    pub fn get(&self) -> Set {
        lock(&self.state).set
    }

    /// Set its speed.
    pub fn set_speed(&self, speed: Speed) {
        self.change(|set| set.speed = speed);
    }

    /// Cut it, or connect it again.
    pub fn set_cut(&self, cut: bool) {
        self.change(|set| set.cut = cut);
    }

    /// How late answers to senders come.
    pub fn late(&self) -> Late {
        lock(&self.state).late
    }

    pub fn set_late(&self, late: Late) {
        lock(&self.state).late = late;
    }

    /// Tell `to` what it's set to, now and as it changes, while it
    /// listens.
    pub fn tell(&self, to: Told) {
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
