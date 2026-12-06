//! The ids windows and blocks keep while they're open, a block's from
//! window to window as it moves, each never another's: what the API, the
//! command line and Lua name them by.

use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};

/// A window's or a block's id: given once, and never to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id(u32);

/// The count of ids given, from which the next is made.
static GIVEN: AtomicU32 = AtomicU32::new(0);

impl Id {
    /// One not given before.
    pub fn next() -> Self {
        Self(spread(GIVEN.fetch_add(1, Ordering::Relaxed) + 1))
    }

    /// The id `n`, for tests that name one.
    #[cfg(test)]
    pub const fn of(n: u32) -> Self {
        Self(n)
    }
}

/// `n` spread over every u32, one to one, so ids counted one after
/// another end differently and a few of their last digits name one.
/// (MurmurHash3's finalizer: each step can be undone.)
const fn spread(mut n: u32) -> u32 {
    n ^= n >> 16;
    n = n.wrapping_mul(0x85eb_ca6b);
    n ^= n >> 13;
    n = n.wrapping_mul(0xc2b2_ae35);
    n ^ (n >> 16)
}

/// Eight hex digits, such as `3fa9c2d1`.
impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:08x}", self.0)
    }
}

#[cfg(test)]
#[path = "tests/id.rs"]
mod tests;
