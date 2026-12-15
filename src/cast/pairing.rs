//! Pairing with a TV or speaker that asks for the PIN it shows, as an
//! AirPlay receiver does the first time, or for its password. It shows a
//! PIN once pairing starts; a wrong one has it show another. A wrong
//! password has it asked for again. Each step waits on the network, so
//! each goes where a `Spawner` says, a thread of its own in the app, and
//! says how pairing goes (`Step`); the sheet (`pairing_view`) looks at it
//! as it goes, and hands it the PINs or passwords typed.

use std::sync::Arc;

use parking_lot::Mutex;

use super::Error;
use super::spawner::Spawner;
use super::target::{Asks, Pairing};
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
    /// What pairing with what's called `name`, which `asks` for a PIN or
    /// its password, says now, and whether it's a failure.
    pub fn says(&self, name: &str, asks: Asks) -> (String, bool) {
        match (self, asks) {
            (Step::Asking, Asks::Pin) => (format!("Asking {name} for a PIN…"), false),
            (Step::Asking, Asks::Password) => (format!("Connecting to {name}…"), false),
            (Step::Showing { wrong: None }, Asks::Pin) => {
                (format!("Enter the PIN {name} shows."), false)
            }
            (Step::Showing { wrong: None }, Asks::Password) => {
                (format!("Enter the password for {name}."), false)
            }
            (Step::Showing { wrong: Some(why) }, Asks::Pin) => (
                format!("{}. Enter the new PIN {name} shows.", capitalized(why)),
                true,
            ),
            (Step::Showing { wrong: Some(why) }, Asks::Password) => (
                format!("{}. Enter the password for {name}.", capitalized(why)),
                true,
            ),
            (Step::Checking | Step::Paired, Asks::Pin) => (format!("Pairing with {name}…"), false),
            (Step::Checking | Step::Paired, Asks::Password) => {
                (format!("Checking the password with {name}…"), false)
            }
            (Step::Failed(why), _) => (format!("Can't pair with {name}: {why}"), true),
        }
    }

    /// It's done, paired or not.
    pub fn is_over(&self) -> bool {
        matches!(self, Step::Paired | Step::Failed(_))
    }
}

/// Pairing going on, its steps where its `Spawner` says. It stops once
/// this is let go of, with the PIN the device shows unchecked.
pub struct Pairer {
    name: String,
    start: StartPairing,
    spawner: Spawner,
    going: Arc<Mutex<Going>>,
}

/// How pairing goes, and the pairing whose PIN is to be typed, while the
/// device shows one.
struct Going {
    step: Step,
    showing: Option<Box<dyn Pairing>>,
}

impl Pairer {
    /// Pair with what's called `name`, starting with `start`, each step
    /// where `spawner` says.
    pub fn start(name: &str, start: StartPairing, spawner: Spawner) -> Self {
        let pairer = Self {
            name: name.to_owned(),
            start,
            spawner,
            going: Arc::new(Mutex::new(Going {
                step: Step::Asking,
                showing: None,
            })),
        };
        pairer.ask(None);
        pairer
    }

    /// How it goes now.
    pub fn step(&self) -> Step {
        self.going.lock().step.clone()
    }

    /// Check `pin` with the device, while it shows one: once it's wrong,
    /// the device is asked to show another.
    pub fn check(&self, pin: String) {
        let showing = {
            let mut going = self.going.lock();
            if !matches!(going.step, Step::Showing { .. }) {
                return;
            }
            going.step = Step::Checking;
            going.showing.take()
        };
        let Some(pairing) = showing else {
            return;
        };
        let (start, going) = (Arc::clone(&self.start), Arc::clone(&self.going));
        let name = self.name.clone();
        self.spawn(move || {
            let wrong = match pairing.finish(&pin) {
                Ok(()) => return said(&going, Step::Paired),
                Err(err @ Error::Gone) => return said(&going, Step::Failed(err.to_string())),
                Err(err) => err.to_string(),
            };
            log::info!("pairing with {name}: {wrong}");
            said(&going, Step::Asking);
            show(&*start, &going, Some(wrong));
        });
    }

    /// Have the device show a PIN, `wrong` saying why the last didn't
    /// pair.
    fn ask(&self, wrong: Option<String>) {
        let (start, going) = (Arc::clone(&self.start), Arc::clone(&self.going));
        self.spawn(move || show(&*start, &going, wrong));
    }

    /// Do a step where the spawner says; failed where it can't be done.
    fn spawn(&self, step: impl FnOnce() + Send + 'static) {
        if let Err(err) = self.spawner.spawn("pair with", &self.name, step) {
            said(&self.going, Step::Failed(err.to_string()));
        }
    }
}

/// Start pairing, with `start`, and say that the device shows a PIN, or
/// can't be paired with: `wrong` says why the last PIN didn't pair.
fn show(
    start: &(dyn Fn() -> Result<Box<dyn Pairing>, Error> + Send + Sync),
    going: &Mutex<Going>,
    wrong: Option<String>,
) {
    match start() {
        Ok(pairing) => {
            going.lock().showing = Some(pairing);
            said(going, Step::Showing { wrong });
        }
        Err(err) => said(going, Step::Failed(err.to_string())),
    }
}

/// Pairing goes as `step` says now.
fn said(going: &Mutex<Going>, step: Step) {
    going.lock().step = step;
    #[cfg(test)]
    crate::testing::changed();
}

#[cfg(test)]
#[path = "tests/pairing.rs"]
mod tests;
