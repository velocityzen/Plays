//! Pairs with a device that asks for a PIN or a password.
//!
//! A device shows a PIN when the pairing starts. If the user enters a wrong
//! PIN, the device shows a new one. If the user enters a wrong password, the
//! pairing asks for it again.
//!
//! Each step waits for the network, so it runs where a [`Spawner`] says. In
//! the app, this is a new thread. The sheet in `pairing_view` reads the
//! current [`Step`] regularly, and passes on what the user enters.

use std::sync::Arc;

use parking_lot::Mutex;

use super::Error;
use super::spawner::Spawner;
use super::target::{Asks, Pairing};
use ui::sentence::capitalized;

/// A function that starts a pairing, which makes the device show a PIN. It
/// waits for the network.
pub type StartPairing = Arc<dyn Fn() -> Result<Box<dyn Pairing>, Error> + Send + Sync>;

/// The state of a pairing.
#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    /// Plays asks the device to show a PIN, or connects to it for a password.
    Asking,
    /// The device shows a PIN or waits for its password, and the user must
    /// enter it.
    ///
    /// `wrong` is the reason that the last attempt failed. It is `None` for
    /// the first attempt.
    Showing {
        wrong: Option<String>,
    },
    /// Plays checks what the user entered with the device.
    Checking,
    Paired,
    /// The pairing failed for this reason, and cannot continue.
    Failed(String),
}

impl Step {
    /// Returns the text to show for this state, and whether it is a failure.
    ///
    /// `name` is the name of the device. `asks` says whether it needs a PIN or
    /// a password.
    pub fn message(&self, name: &str, asks: Asks) -> (String, bool) {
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

    /// Returns `true` if the pairing is done, whether it succeeded or failed.
    pub fn is_over(&self) -> bool {
        matches!(self, Step::Paired | Step::Failed(_))
    }
}

/// A pairing in progress with one device.
///
/// If you drop it, the pairing stops, and nothing checks the PIN that the
/// device shows.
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
    /// Starts to pair with the device that has this name.
    ///
    /// `start` starts the pairing, and runs again after each wrong PIN or
    /// password. `spawner` decides where the steps run.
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

    /// Returns the current state.
    pub fn step(&self) -> Step {
        self.going.lock().step.clone()
    }

    /// Checks a PIN or a password with the device.
    ///
    /// If it is wrong, the pairing starts again, and the device shows a new
    /// PIN. This does nothing unless the state is [`Step::Showing`].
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
