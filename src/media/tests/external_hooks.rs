//! A test's hooks into subtitle files: those it holds shut
//! (`Found::tracks`) or unread (`SubtitleFile::open`) till it lets them
//! be, as on a share far away; and the work of a search for them, carried
//! to each thread that opens one.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::Hooks;
use crate::testing::{Gate, Work};

pub static HELD: Mutex<Vec<(PathBuf, Arc<Gate>)>> = Mutex::new(Vec::new());
pub static HELD_UNREAD: Mutex<Vec<(PathBuf, Arc<Gate>)>> = Mutex::new(Vec::new());

/// A test's hooks.
pub(crate) struct Hooked;

impl Hooks for Hooked {
    /// Held shut, if the test holds it (`HELD`).
    fn opening(path: &Path) {
        held(&HELD, path);
    }

    /// Held unread, if the test holds it (`HELD_UNREAD`).
    fn reading(path: &Path) {
        held(&HELD_UNREAD, path);
    }

    /// The work of this thread, done on the thread that opens a file for
    /// it: held there by a gate it comes to.
    fn carried() -> impl FnOnce() + Send {
        let work = Work::current();
        move || {
            if let Some(work) = work {
                work.here();
            }
        }
    }
}

/// Wait at the gate a test holds `path` at in `gates`, if it does.
pub fn held(gates: &Mutex<Vec<(PathBuf, Arc<Gate>)>>, path: &Path) {
    let gate = (gates.lock().unwrap().iter())
        .find(|(held, _)| held == path)
        .map(|(_, gate)| gate.clone());
    if let Some(gate) = gate {
        gate.pass();
    }
}
