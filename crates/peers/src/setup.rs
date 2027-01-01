//! The pairing of a receiver, which the application holds.
//!
//! A sender that is not paired asks for a PIN. [`Core`] creates the PIN,
//! checks what the sender sends, and limits the wrong PINs. It has no threads
//! and no lock. Each method returns what happened, and the caller acts on it.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use pairing::tlv8::{Tag, Tlv};
use pairing::{Identity, Outcome, PinSetup};

use crate::error::Result;
use crate::message::{MAX_NAME, shown};
use crate::receiver::Incoming;

/// The number of wrong PINs in a row after which the receiver accepts no more
/// pairings. The count starts again with a new [`Core`].
///
/// A PIN has 4 digits, so someone who guesses succeeds with a probability of
/// at most 1 in 1,000.
pub const MAX_WRONG_PINS: u32 = 10;

/// How many PINs an address may ask for and leave, before it waits for the
/// next: as someone who closes the wrong window does.
pub(crate) const LEFT_FREE: u32 = 2;
/// How long it waits then, and everyone after the user cancels a pairing:
/// twice as long after each one more, up to `MAX_WAIT`.
pub(crate) const AFTER_LEFT: Duration = Duration::from_secs(10);
pub(crate) const AFTER_CANCEL: Duration = Duration::from_secs(30);
const MAX_WAIT: Duration = Duration::from_secs(3600);

/// The error codes of pairing messages refusing.
pub(crate) const AUTHENTICATION: u8 = 2;
const BACKOFF: u8 = 3;
const MAX_TRIES: u8 = 5;
const BUSY: u8 = 7;

/// The pairing of a [`Receiver`](crate::Receiver): the PIN that shows now, the
/// sender that types it, the wrong PINs, and who must wait for the next PIN.
///
/// Hold it behind a lock of your own, and implement [`Keeper`] so that the
/// threads of the receiver can reach it. One sender pairs at a time.
#[derive(Default)]
pub struct Core {
    /// The PIN shown, and how far pairing by it is.
    pins: PinSetup,
    /// The pair-setup that has the PIN.
    asking: Option<Asking>,
    /// The wrong PINs since a pairing was last done (`MAX_WRONG_PINS`).
    wrong: u32,
    /// What those that came to nothing have the next wait for.
    waits: Waits,
}

/// Holds the [`Core`] of a receiver behind a lock.
///
/// The threads of the receiver reach the core only through this trait.
pub trait Keeper: Send + Sync + 'static {
    /// Locks the core, calls `act` with it, and returns the result of `act`.
    fn with<T>(&self, act: impl FnOnce(&mut Core) -> T) -> T;
}

/// A sender pairing: its connection, by number, where that's from, and the
/// name it says; and whether the user cancelled it.
struct Asking {
    number: u64,
    from: IpAddr,
    name: Option<String>,
    cancelled: bool,
}

/// The pairings that came to nothing since one was last done: those the
/// user cancelled, and, by address, those whose sender left with the PIN
/// shown. Each window that shows one is in the way of what's played here,
/// so another isn't shown at once.
#[derive(Default)]
struct Waits {
    cancelled: u32,
    /// Till when no one is shown a PIN, once the user cancelled one.
    everyone: Option<Instant>,
    left: HashMap<IpAddr, (u32, Instant)>,
}

impl Waits {
    /// The user cancelled the pairing of the sender at `from`.
    fn cancelled(&mut self, from: IpAddr, now: Instant) {
        self.left(from, now);
        if self.everyone.is_some_and(|until| until + MAX_WAIT <= now) {
            self.cancelled = 0;
        }
        self.everyone = Some(now + longer(AFTER_CANCEL, self.cancelled));
        self.cancelled = self.cancelled.saturating_add(1);
    }

    /// The sender at `from` went, or took too long, with its PIN shown.
    fn left(&mut self, from: IpAddr, now: Instant) {
        self.left.retain(|_, (_, until)| *until + MAX_WAIT > now);
        let (times, until) = self.left.entry(from).or_insert((0, now));
        *times = times.saturating_add(1);
        *until = match times.checked_sub(LEFT_FREE + 1) {
            Some(before) => now + longer(AFTER_LEFT, before),
            None => now,
        };
    }

    /// Whether the sender at `from` is to wait for a PIN.
    fn hold(&self, from: IpAddr, now: Instant) -> bool {
        self.everyone.is_some_and(|until| now < until)
            || self.left.get(&from).is_some_and(|(_, until)| now < *until)
    }
}

/// `first`, doubled `times` over, up to `MAX_WAIT`.
fn longer(first: Duration, times: u32) -> Duration {
    first
        .saturating_mul(1u32.checked_shl(times).unwrap_or(u32::MAX))
        .min(MAX_WAIT)
}

/// The name that pair-setup's M1 `tlv` says, as it's shown; none where
/// it says none, or one that shows as nothing.
fn said_name(tlv: &Tlv) -> Option<String> {
    let said = tlv.get(Tag::Name)?;
    Some(shown(&String::from_utf8_lossy(said), MAX_NAME)).filter(|name| !name.is_empty())
}

impl Core {
    /// Creates a core without a pairing in progress.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the PIN that a sender must type now, or `None` if no PIN shows.
    pub fn pin(&self) -> Option<&str> {
        self.pins.pin()
    }

    /// Returns the number of wrong PINs since the last sender paired. At
    /// [`MAX_WRONG_PINS`], no sender can pair anymore.
    pub fn wrong_pins(&self) -> u32 {
        self.wrong
    }

    /// Returns `true` if the connection with this `number` pairs now.
    pub fn is_pairing(&self, number: u64) -> bool {
        self.holder() == Some(number)
    }

    /// The connection of the pairing that has the PIN, if one has.
    fn holder(&self) -> Option<u64> {
        self.asking.as_ref().map(|asking| asking.number)
    }

    /// Handles the pairing `message` from the connection with this `number`,
    /// which comes from the address `from`, at the time `now`. Returns the
    /// answer to send, and what happened.
    ///
    /// The first message makes a PIN to show ([`Incoming::Pin`]). The core
    /// refuses it while another connection pairs, after [`MAX_WRONG_PINS`]
    /// wrong PINs in a row, and for some time after a pairing that came to
    /// nothing. Only the connection that got the PIN can go on.
    ///
    /// For [`Incoming::Paired`], store the sender before you send the answer.
    /// The sender can connect as soon as it has the answer.
    ///
    /// # Errors
    ///
    /// Returns an error if the message cannot be read.
    pub fn setup(
        &mut self,
        identity: &Identity,
        (number, from): (u64, IpAddr),
        message: &[u8],
        now: Instant,
    ) -> Result<(Vec<u8>, Option<Incoming>)> {
        let tlv = Tlv::decode(message)?;
        let step = tlv.state();
        let next = step.unwrap_or_default().saturating_add(1);
        if (self.asking.as_ref()).is_some_and(|asking| asking.number == number && asking.cancelled)
        {
            return Ok((refuse(next, AUTHENTICATION), None));
        }
        let mut happened = None;
        match (step, self.holder()) {
            (Some(1), Some(holder)) if holder != number => return Ok((refuse(2, BUSY), None)),
            (Some(1), Some(_)) => {}
            (Some(1), None) if self.wrong >= MAX_WRONG_PINS => {
                return Ok((refuse(2, MAX_TRIES), None));
            }
            (Some(1), None) if self.waits.hold(from, now) => {
                log::info!("{from} is shown no PIN yet, as pairings came to nothing");
                return Ok((refuse(2, BACKOFF), None));
            }
            (Some(1), None) => {
                let pin = format!("{:04}", rand::random_range(0..10_000));
                self.pins.offer_pin(&pin);
                let name = said_name(&tlv);
                self.asking = Some(Asking {
                    number,
                    from,
                    name: name.clone(),
                    cancelled: false,
                });
                happened = Some(Incoming::Pin { pin, from: name });
            }
            (_, holder) if holder != Some(number) => {
                return Ok((refuse(next, AUTHENTICATION), None));
            }
            _ => {}
        }
        let (reply, outcome) = self.pins.setup(identity, message)?;
        if step == Some(3) {
            // Tried, right or wrong: the PIN is spent.
            happened = Some(Incoming::PinDone);
            if Tlv::decode(&reply)?.get(Tag::Error).is_some() {
                self.asking = None;
                self.wrong += 1;
            }
        }
        let asked = if step == Some(5) {
            self.asking.take()
        } else {
            None
        };
        if let Outcome::Paired(sender) = outcome {
            self.wrong = 0;
            self.waits = Waits::default();
            let name = asked.and_then(|asking| asking.name);
            happened = Some(Incoming::Paired { sender, name });
        }
        Ok((reply, happened))
    }

    /// Ends the pairing of the connection with this `number`, which ended at
    /// the time `now`.
    ///
    /// Returns [`Incoming::PinDone`] if its PIN still shows. Its address can
    /// then have to wait for the next PIN.
    pub fn release(&mut self, number: u64, now: Instant) -> Option<Incoming> {
        let asking = self.asking.take_if(|asking| asking.number == number)?;
        let shown = self.pins.has_pin();
        self.pins.withdraw_pin();
        if !shown {
            return None;
        }
        if !asking.cancelled {
            self.waits.left(asking.from, now);
        }
        Some(Incoming::PinDone)
    }

    /// Refuses the sender that pairs now, because the user does not want it.
    ///
    /// The core accepts nothing more from its connection, and shows no other
    /// PIN for some time after `now`. Returns the number of the connection, to
    /// close with [`Receiver::close`](crate::Receiver::close). Returns `None`
    /// if no pairing is in progress.
    pub fn refuse(&mut self, now: Instant) -> Option<u64> {
        let asking = (self.asking.as_mut()).filter(|asking| !asking.cancelled)?;
        asking.cancelled = true;
        self.waits.cancelled(asking.from, now);
        Some(asking.number)
    }
}

fn refuse(state: u8, code: u8) -> Vec<u8> {
    Tlv::new()
        .byte(Tag::State, state)
        .byte(Tag::Error, code)
        .encode()
}

#[cfg(test)]
#[path = "tests/setup_properties.rs"]
pub(crate) mod properties;
#[cfg(test)]
#[path = "tests/setup.rs"]
mod tests;
