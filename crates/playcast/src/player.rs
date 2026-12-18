//! A device's player, on a thread of its own: it takes the loader's turns
//! at the clock's time, and what it's told between them, and shows what
//! it does as it changes.

use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use network::clock::{self, Clock, Receiver, Sender};

use crate::loader::{Loader, Next, Playback};
use crate::speed::{Network, Set};

/// How often it shows what it does while nothing else changes: as a
/// fetch comes, and as it plays.
const SHOWN_EVERY: Duration = Duration::from_millis(250);

/// What it's told.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Command {
    Seek(f64),
    Rate(f64),
    Network(Set),
    Stop,
}

/// A player, playing till it's dropped.
pub struct Player {
    commands: Sender<Command>,
}

impl Player {
    /// Play what `loader` loads, through `network`, at `clock`'s time:
    /// what it does is given to `show` as it changes, till `show` says
    /// it's no longer shown.
    pub fn start(
        loader: Loader,
        network: &Network,
        clock: Clock,
        show: impl FnMut(Playback) -> bool + Send + 'static,
    ) -> Self {
        let (commands, told) = clock::channel(&clock);
        let telling = commands.clone();
        network.tell(Box::new(move |set| {
            telling.send(Command::Network(set)).is_ok()
        }));
        thread::Builder::new()
            .name("player".into())
            .spawn(move || run(loader, &clock, &told, show))
            .expect("a thread for the player");
        Self { commands }
    }

    pub fn seek(&self, to: f64) {
        let _ = self.commands.send(Command::Seek(to));
    }

    pub fn set_rate(&self, rate: f64) {
        let _ = self.commands.send(Command::Rate(rate));
    }
}

impl Drop for Player {
    /// It stops, though the network still tells it what it's set to.
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}

fn run(
    mut loader: Loader,
    clock: &Clock,
    commands: &Receiver<Command>,
    mut show: impl FnMut(Playback) -> bool,
) {
    let mut shown: Option<(Playback, Instant)> = None;
    loop {
        let now = clock.now();
        let next = loader.turn(now);
        let playback = loader.playback();
        if worth_showing(shown.as_ref(), &playback, now) {
            if !show(playback.clone()) {
                return;
            }
            shown = Some((playback, now));
        }
        let mut command = match next {
            Next::Now => match commands.try_recv() {
                Ok(command) => Some(command),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            },
            Next::At(at) => match commands.recv_within_from(now, at.saturating_duration_since(now))
            {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            Next::Told => match commands.recv_within(Duration::MAX) {
                Ok(command) => Some(command),
                Err(_) => return,
            },
        };
        while let Some(told) = command {
            let now = clock.now();
            match told {
                Command::Seek(to) => loader.seek(now, to),
                Command::Rate(rate) => loader.set_rate(now, rate),
                Command::Network(set) => loader.set_network(now, set),
                Command::Stop => return,
            }
            // Shown at once: it's what a sender waits to see.
            shown = None;
            command = commands.try_recv().ok();
        }
    }
}

/// Whether `playback` is worth showing, after what was `shown`: what's
/// new but the bytes coming, or a while on.
fn worth_showing(shown: Option<&(Playback, Instant)>, playback: &Playback, now: Instant) -> bool {
    let Some((shown, at)) = shown else {
        return true;
    };
    let same_but_bytes = shown.fetches == playback.fetches
        && shown.failed == playback.failed
        && shown.version == playback.version
        && shown.playhead.waiting == playback.playhead.waiting
        && shown.playhead.rate == playback.playhead.rate
        && shown.fetching.as_ref().map(|(name, _)| name)
            == playback.fetching.as_ref().map(|(name, _)| name);
    !same_but_bytes || now.saturating_duration_since(*at) >= SHOWN_EVERY
}

#[cfg(test)]
#[path = "tests/player.rs"]
mod tests;
