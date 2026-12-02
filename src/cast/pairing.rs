//! Pairing with a TV or speaker that asks for the PIN it shows, as an
//! AirPlay receiver does the first time. It shows a PIN once pairing
//! starts; a wrong one has it show another. Each step waits on the
//! network, so pairing goes on on a thread of its own, which says how it
//! goes (`Step`) and takes the PINs typed; the sheet (`pairing_view`)
//! looks at it as it goes.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use parking_lot::Mutex;

use super::Error;
use super::target::Pairing;
use crate::ui::sentence::capitalized;

/// Starts pairing, having the device show a PIN; waits on the network.
pub type StartPairing = Arc<dyn Fn() -> Result<Box<dyn Pairing>, Error> + Send + Sync>;

/// How pairing goes.
#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    /// Asking the TV to show a PIN.
    Asking,
    /// It shows one, to be typed; `wrong` is why the last didn't pair.
    Showing {
        wrong: Option<String>,
    },
    /// Checking the PIN typed with the TV.
    Checking,
    Paired,
    /// It can't be paired with, for this reason.
    Failed(String),
}

impl Step {
    /// What pairing with what's called `name` says now, and whether it's
    /// a failure.
    pub fn says(&self, name: &str) -> (String, bool) {
        match self {
            Step::Asking => (format!("Asking {name} for a PIN…"), false),
            Step::Showing { wrong: None } => (format!("Enter the PIN {name} shows."), false),
            Step::Showing { wrong: Some(why) } => (
                format!("{}. Enter the new PIN {name} shows.", capitalized(why)),
                true,
            ),
            Step::Checking | Step::Paired => (format!("Pairing with {name}…"), false),
            Step::Failed(why) => (format!("Can't pair with {name}: {why}"), true),
        }
    }

    /// It's done, paired or not.
    pub fn is_over(&self) -> bool {
        matches!(self, Step::Paired | Step::Failed(_))
    }
}

/// Pairing going on, on its thread, which stops once this is let go of.
pub struct Pairer {
    /// What the thread last said.
    going: Arc<Mutex<Step>>,
    /// The PINs typed, to the thread.
    pins: Sender<String>,
}

impl Pairer {
    /// Pair with what's called `name`, starting with `start`.
    pub fn start(name: &str, start: StartPairing) -> Self {
        let (pins, typed) = mpsc::channel();
        let going = Arc::new(Mutex::new(Step::Asking));
        let spawned = {
            let name = name.to_owned();
            let going = Arc::clone(&going);
            thread::Builder::new()
                .name(super::thread_name("pair with", &name))
                .spawn(move || pair(&*start, &name, &typed, &going))
        };
        if let Err(err) = spawned {
            *going.lock() = Step::Failed(err.to_string());
        }
        Self { going, pins }
    }

    /// How it goes now.
    pub fn step(&self) -> Step {
        self.going.lock().clone()
    }

    /// Check `pin` with the device, while it shows one.
    pub fn check(&self, pin: String) {
        let mut going = self.going.lock();
        if !matches!(*going, Step::Showing { .. }) {
            return;
        }
        *going = Step::Checking;
        let _ = self.pins.send(pin);
    }
}

/// Pair on the pairing thread with what's called `name`: have it show a
/// PIN (`start`), and check what's typed with it, until one pairs, it
/// can't be reached, or the `Pairer` is let go of.
fn pair(
    start: &(dyn Fn() -> Result<Box<dyn Pairing>, Error> + Send + Sync),
    name: &str,
    typed: &Receiver<String>,
    going: &Mutex<Step>,
) {
    let mut wrong = None;
    loop {
        let pairing = match start() {
            Ok(pairing) => pairing,
            Err(err) => {
                *going.lock() = Step::Failed(err.to_string());
                return;
            }
        };
        *going.lock() = Step::Showing {
            wrong: wrong.take(),
        };
        let Ok(pin) = typed.recv() else {
            return;
        };
        match pairing.finish(&pin) {
            Ok(()) => {
                *going.lock() = Step::Paired;
                return;
            }
            Err(err @ Error::Gone) => {
                *going.lock() = Step::Failed(err.to_string());
                return;
            }
            Err(err) => {
                log::info!("pairing with {name}: {err}");
                wrong = Some(err.to_string());
                *going.lock() = Step::Asking;
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/pairing.rs"]
mod tests;
