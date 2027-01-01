//! The pairing of this Plays with a sender: the PIN that shows, who types it,
//! and the wrong PINs.

use parking_lot::Mutex;
use peers::{Core, Keeper};

/// The state of the pairing, which the UI and the threads of the receiver
/// reach. It starts again each time receiving is turned on.
#[derive(Default)]
pub struct Pairing(Mutex<Core>);

impl Keeper for Pairing {
    fn with<T>(&self, act: impl FnOnce(&mut Core) -> T) -> T {
        act(&mut self.0.lock())
    }
}
