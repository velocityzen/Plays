//! A receiving Plays on this computer that plays as it's told, for tests
//! here and in the app: a `Receiver` whose threads answer each sender as
//! a player would, keeping what they were told, which a test waits on.
//! And pairing with it, as one types the PIN it shows.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use network::clock::Clock;
use network::events::{self, Receiver as Heard};
use network::lock;
use network::sync::{Changing, Watched};

use crate::capabilities::Capabilities;
use crate::message::{Command, Event, Load, State, Status};
use crate::receiver::{Asked, Connection, Incoming, Receiver, Tells};
use crate::{Controller, Paired, Peer, identity, pair};

/// What a fake receiver was told, and what it's doing.
#[derive(Clone, PartialEq, Debug)]
pub struct Played {
    /// The PIN it shows, while it does.
    pub pin: Option<String>,
    /// The name of the sender that last asked to pair, as it said it.
    pub asked_by: Option<String>,
    /// The senders that paired, in order.
    pub paired: Vec<Controller>,
    /// The ids of the senders that asked to be forgotten, and were, in
    /// order.
    pub forgotten: Vec<String>,
    /// The names of the senders that connected, in order.
    pub senders: Vec<String>,
    /// How many are connected now.
    pub connected: usize,
    /// What it was told to play, last.
    pub loaded: Option<Load>,
    /// What it was told, in order, but `status`.
    pub commands: Vec<Command>,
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

/// A receiving Plays on this computer, for tests.
pub struct Fake {
    receiver: Option<Receiver>,
    played: Arc<Watched<Played>>,
    tells: Arc<Mutex<Vec<Tells>>>,
    thread: Option<JoinHandle<()>>,
}

impl Fake {
    /// Listening on this computer's loopback, paired with no one.
    pub fn start() -> Self {
        Self::start_by(Clock::system())
    }

    /// As `start`, timing its senders by `clock`.
    pub fn start_by(clock: Clock) -> Self {
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let own = identity(rand::random());
        let (receiver, incoming) =
            Receiver::start_by(own, Vec::new(), at, clock).expect("a fake receiver");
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
            played,
            tells,
            thread: Some(thread),
        }
    }

    pub fn receiver(&self) -> &Receiver {
        self.receiver
            .as_ref()
            .expect("a receiver till it's dropped")
    }

    pub fn addresses(&self) -> Vec<SocketAddr> {
        vec![SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            self.receiver().port(),
        ))]
    }

    /// As it's found, called `name`, with `capabilities`.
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

    /// What it was told, now.
    pub fn played(&self) -> Changing<'_, Played> {
        self.played.lock()
    }

    /// What it was told, once `ready` holds of it.
    pub fn wait_until(&self, ready: impl FnMut(&Played) -> bool) -> Changing<'_, Played> {
        self.played.wait_until(ready)
    }

    /// The PIN it shows, once it does.
    pub fn pin(&self) -> String {
        let played = self.wait_until(|played| played.pin.is_some());
        played.pin.clone().unwrap_or_default()
    }

    /// Tell every sender connected `event`.
    pub fn tell(&self, event: &Event) {
        for tells in lock(&self.tells).iter() {
            tells.tell(event);
        }
    }

    /// Have it play on to `position` with the `state` given, as a player
    /// does.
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

/// Pair with `fake` as one types the PIN it shows, once the fake has
/// heard of it: its receiver tells it on a thread of its own.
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
