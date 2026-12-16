//! The app's pool of hardware decoders (`decoders::pool`).

use std::sync::LazyLock;

use decoders::pool::{Admission, Policy, Pool};

/// Decoders kept for reuse, as starting one afresh takes 5 to 25 ms more,
/// and closed on a thread of their own, as a close holds its thread 2 to
/// 14 ms; the background given less room the more playback takes, so it
/// drops no frames of what plays.
pub const POLICY: Policy = Policy {
    admission: Admission::Adaptive,
    ..Policy::POOLED
};

static GLOBAL: LazyLock<Pool> = LazyLock::new(|| Pool::new(POLICY));

/// The app's pool.
pub fn global() -> &'static Pool {
    &GLOBAL
}

#[cfg(test)]
#[path = "tests/pool.rs"]
mod tests;
