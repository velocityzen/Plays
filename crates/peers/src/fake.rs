//! A receiver for tests, which runs in the same process.
//!
//! It answers each request like a real player, but plays nothing. It records
//! what it was told, and a test can wait for that. The function
//! [`paired_with`] pairs with it.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use network::clock::Clock;
use network::events::{self, Receiver as Heard};
use network::lock;
use network::sync::{Changing, Watched};

use crate::capabilities::Capabilities;
use crate::message::{Command, Event, Load, State, Status};
use crate::receiver::{ANSWER, Asked, Connection, Incoming, Receiver, Senders, Tells};
use crate::{Controller, Core, Keeper, Paired, Peer, identity, pair};

/// The state of the test receiver, and what it was told.
#[derive(Clone, PartialEq, Debug)]
pub struct Played {
    /// The PIN that the receiver shows now.
    pub pin: Option<String>,
    /// The name of the last sender that asked to pair.
    pub asked_by: Option<String>,
    /// The senders that paired, in order.
    pub paired: Vec<Controller>,
    /// The ids of the senders that asked to be removed, in order.
    pub forgotten: Vec<String>,
    /// The names of the senders that connected, in order.
    pub senders: Vec<String>,
    /// The number of senders that are connected now.
    pub connected: usize,
    /// The last media that a sender loaded.
    pub loaded: Option<Load>,
    /// The commands that the receiver got, in order, without
    /// [`Command::Status`].
    pub commands: Vec<Command>,
    /// The status that the receiver reports.
    pub status: Status,
}

impl Default for Played {
    fn default() -> Self {
        Self {
            pin: None,
            asked_by: None,
            paired: Vec::new(),
            forgotten: Vec::new(),
            senders: Vec::new(),
            connected: 0,
            loaded: None,
            commands: Vec::new(),
            status: Status {
                state: State::Paused,
                position: 0.0,
                duration: None,
                speed: 1.0,
            },
        }
    }
}

/// Paired senders, kept only while a test runs, with the oldest first.
#[derive(Default)]
pub struct Remembered(Mutex<Vec<Controller>>);

impl Remembered {
    /// Returns the paired senders.
    pub fn all(&self) -> Vec<Controller> {
        lock(&self.0).clone()
    }
}

impl Senders for Remembered {
    fn key(&self, id: &str) -> Option<[u8; 32]> {
        let paired = lock(&self.0);
        let sender = paired.iter().find(|sender| sender.id == id);
        sender.map(|sender| sender.key)
    }

    fn keep(&self, sender: &Controller, _: Option<&str>) {
        self.forget(&sender.id);
        lock(&self.0).push(sender.clone());
    }

    fn forget(&self, id: &str) -> bool {
        let mut paired = lock(&self.0);
        let before = paired.len();
        paired.retain(|sender| sender.id != id);
        paired.len() != before
    }
}

/// The state of the pairing of a [`Fake`].
#[derive(Default)]
pub struct Pairing(Mutex<Core>);

impl Keeper for Pairing {
    fn with<T>(&self, act: impl FnOnce(&mut Core) -> T) -> T {
        act(&mut lock(&self.0))
    }
}

impl Pairing {
    /// Calls `act` with the core like [`with`](Keeper::with), but returns
    /// `None` immediately if the core is held.
    pub fn try_with<T>(&self, act: impl FnOnce(&mut Core) -> T) -> Option<T> {
        self.0.try_lock().ok().map(|mut core| act(&mut core))
    }
}

/// A receiver for tests.
///
/// The receiver stops when this value is dropped.
pub struct Fake {
    receiver: Option<Receiver>,
    senders: Arc<Remembered>,
    pairing: Arc<Pairing>,
    clock: Clock,
    played: Arc<Watched<Played>>,
    tells: Arc<Mutex<Vec<Tells>>>,
    thread: Option<JoinHandle<()>>,
}

impl Fake {
    /// Starts a receiver on the loopback interface, without paired senders.
    ///
    /// # Panics
    ///
    /// Panics if the receiver cannot start.
    pub fn start() -> Self {
        Self::start_with_clock(Clock::system())
    }

    /// Starts a receiver in the same way as [`start`](Self::start), which
    /// measures time with `clock`.
    ///
    /// # Panics
    ///
    /// Panics if the receiver cannot start.
    pub fn start_with_clock(clock: Clock) -> Self {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let own = identity(rand::random());
        let senders = Arc::new(Remembered::default());
        let kept = Arc::clone(&senders) as Arc<dyn Senders>;
        let pairing = Arc::new(Pairing::default());
        let (receiver, incoming) =
            Receiver::start_timed(own, kept, Arc::clone(&pairing), at, ANSWER, clock.clone())
                .expect("a fake receiver");
        let played = Arc::new(Watched::new(Played::default()));
        let tells = Arc::new(Mutex::new(Vec::new()));
        let thread = thread::Builder::new()
            .name("fake plays".into())
            .spawn({
                let (played, tells) = (Arc::clone(&played), Arc::clone(&tells));
                move || hear(incoming, &played, &tells)
            })
            .expect("a thread for a fake receiver");
        Self {
            receiver: Some(receiver),
            senders,
            pairing,
            clock,
            played,
            tells,
            thread: Some(thread),
        }
    }

    /// Returns the receiver that this value controls.
    pub fn receiver(&self) -> &Receiver {
        self.receiver
            .as_ref()
            .expect("a receiver till it's dropped")
    }

    /// Returns the senders that the receiver is paired with now, with the
    /// oldest first.
    pub fn paired(&self) -> Vec<Controller> {
        self.senders.all()
    }

    /// Returns the state of the pairing.
    pub fn pairing(&self) -> &Pairing {
        &self.pairing
    }

    /// Refuses the sender that pairs now, as the user does. Returns `false` if
    /// no pairing is in progress.
    pub fn refuse_pairing(&self) -> bool {
        let refused = self.pairing.with(|core| core.refuse(self.clock.now()));
        if let Some(number) = refused {
            self.receiver().close(number);
        }
        refused.is_some()
    }

    /// Returns the addresses of the receiver.
    pub fn addresses(&self) -> Vec<SocketAddr> {
        vec![SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            self.receiver().port(),
        ))]
    }

    /// Returns the receiver as a [`Browser`](crate::Browser) finds it, with
    /// this `name` and these `capabilities`.
    pub fn peer(&self, name: &str, capabilities: Capabilities) -> Peer {
        Peer {
            id: self.receiver().id().to_owned(),
            name: name.to_owned(),
            addresses: self.addresses(),
            version: "test".to_owned(),
            protocol: crate::PROTOCOL,
            capabilities,
        }
    }

    /// Locks and returns the current state.
    pub fn played(&self) -> Changing<'_, Played> {
        self.played.lock()
    }

    /// Waits until `ready` returns `true` for the state, then returns it
    /// locked. There is no time limit.
    pub fn wait_until(&self, ready: impl FnMut(&Played) -> bool) -> Changing<'_, Played> {
        self.played.wait_until(ready)
    }

    /// Waits until the receiver shows a PIN, and returns it.
    pub fn pin(&self) -> String {
        let played = self.wait_until(|played| played.pin.is_some());
        played.pin.clone().unwrap_or_default()
    }

    /// Sends `event` to all connected senders.
    pub fn tell(&self, event: &Event) {
        for tells in lock(&self.tells).iter() {
            tells.tell(event);
        }
    }

    /// Moves the playback to `position` with the state `state`, and reports it
    /// to the senders.
    pub fn play_to(&self, state: State, position: f64) {
        let mut played = self.played.lock();
        played.status.state = state;
        played.status.position = position;
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        // Its connections end with it, and then what it hears.
        drop(self.receiver.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Pairs with `fake`, and waits until it records the pairing.
///
/// # Panics
///
/// Panics if pairing fails.
pub fn paired_with(fake: &Fake) -> Paired {
    let pairing = pair(&fake.addresses(), "Plays").expect("a fake receiver pairs");
    let paired = pairing.finish(&fake.pin()).expect("its PIN pairs");
    let heard = |played: &Played| played.paired.iter().any(|sender| sender.id == paired.id);
    drop(fake.wait_until(heard));
    paired
}

fn hear(mut incoming: Heard<Incoming>, played: &Arc<Watched<Played>>, tells: &Mutex<Vec<Tells>>) {
    let mut serving = Vec::new();
    while let Some(heard) = events::wait(&mut incoming) {
        let commands = {
            let mut now = played.lock();
            match heard {
                Incoming::Pin { pin, from } => {
                    now.pin = Some(pin);
                    now.asked_by = from;
                    continue;
                }
                Incoming::PinDone => {
                    now.pin = None;
                    continue;
                }
                Incoming::Paired { sender, .. } => {
                    now.paired.push(sender);
                    continue;
                }
                Incoming::Forgot { sender } => {
                    now.forgotten.push(sender);
                    continue;
                }
                Incoming::Connected(connection) => {
                    let Connection {
                        name,
                        commands,
                        tells: told,
                        ..
                    } = connection;
                    // Before it's counted: once it is, a test tells it
                    // events.
                    lock(tells).push(told);
                    now.senders.push(name);
                    now.connected += 1;
                    commands
                }
            }
        };
        let played = Arc::clone(played);
        let thread = thread::Builder::new()
            .name("fake plays connection".into())
            .spawn(move || play(commands, &played));
        serving.extend(thread.ok());
    }
    for thread in serving {
        let _ = thread.join();
    }
}

/// Answer what a sender asks, as a player would, till it goes.
fn play(mut commands: Heard<Asked>, played: &Watched<Played>) {
    while let Some(asked) = events::wait(&mut commands) {
        let mut now = played.lock();
        match &asked.command {
            Command::Status => {
                asked.status(now.status);
                continue;
            }
            Command::Load(load) => {
                now.loaded = Some(load.as_ref().clone());
                now.status = Status {
                    state: if load.autoplay {
                        State::Playing
                    } else {
                        State::Paused
                    },
                    position: load.start,
                    duration: None,
                    speed: load.speed,
                };
            }
            Command::Play => now.status.state = State::Playing,
            Command::Pause => now.status.state = State::Paused,
            Command::Seek { time } => now.status.position = *time,
            Command::Speed { speed } => now.status.speed = *speed,
            Command::Step { .. } => now.status.state = State::Paused,
            Command::Volume { .. }
            | Command::Tracks { .. }
            | Command::Subtitles { .. }
            | Command::Changes(_)
            | Command::Stop => {}
        }
        now.commands.push(asked.command.clone());
        // Before the state is let go of: once it is, a test tells the
        // sender what comes of it, which comes after the answer.
        asked.done();
    }
    played.lock().connected -= 1;
}

#[cfg(test)]
#[path = "tests/fake.rs"]
mod tests;
