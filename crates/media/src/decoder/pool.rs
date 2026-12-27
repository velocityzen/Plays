//! The hardware decoders that all players of the app share.

use std::sync::LazyLock;

use decoders::pool::{Admission, Policy, Pool};

/// The rules of the pool.
///
/// - Decoders are kept for a while and used again, because a new decoder takes
///   5 to 25 ms longer to start.
/// - Decoders are closed on a separate thread, because this blocks the thread
///   for 2 to 14 ms.
/// - Background work gets less of the hardware while playback needs more, so
///   that playback does not drop frames.
pub const POLICY: Policy = Policy {
    admission: Admission::Adaptive,
    ..Policy::POOLED
};

static GLOBAL: LazyLock<Pool> = LazyLock::new(|| Pool::new(POLICY));

/// Returns the pool of the app.
pub fn global() -> &'static Pool {
    &GLOBAL
}

#[cfg(test)]
#[path = "tests/pool.rs"]
mod tests;
