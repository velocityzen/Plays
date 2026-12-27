//! The player of a device.
//!
//! A player runs its loader on its own thread, by the time of a clock. Between
//! the turns of the loader, it takes commands, such as a seek. It reports each
//! change of the playback state. A second thread decodes the loaded data and
//! sends it to the screen of the player.

use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use network::clock::{self, Clock, Receiver, Sender};

use crate::buffer::Buffer;
use crate::decoder;
use crate::loader::{Loader, Next, Playback};
use crate::screen::Screen;
use crate::session::{Session, Shared, Shown};
use crate::speed::{Network, Set};

/// How often it shows what it does while nothing else changes: as a
/// fetch comes, and as it plays.
const SHOWN_EVERY: Duration = Duration::from_millis(250);
/// How often, playing, it has its screen let go of what's behind: well
/// before the pictures held run out, at 120 a second too.
const GOES_ON_EVERY: Duration = Duration::from_millis(100);

/// What it's told.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Command {
    Seek(f64),
    Rate(f64),
    Network(Set),
    /// Take a turn: the decoder wants what isn't fetched.
    Wake,
    Stop,
}

/// A command, and when it was given: it goes by that, however late the
/// player's thread takes it.
type Told = (Instant, Command);

/// A player of one item of media. It plays until this value is dropped.
pub struct Player {
    commands: Sender<Told>,
    clock: Clock,
    buffer: Arc<Buffer>,
    screen: Arc<Screen>,
}

impl Player {
    /// Starts to play the media of `loader`.
    ///
    /// The player fetches through `network` and uses the time of `clock`.
    /// `rate` is the sample rate of the decoded sound, in Hz. The player calls
    /// `show` on its thread with each new playback state. If `show` returns
    /// `false`, the player stops.
    ///
    /// # Panics
    ///
    /// Panics if a thread cannot start.
    pub fn start(
        loader: Loader,
        network: &Network,
        clock: Clock,
        rate: u32,
        show: impl FnMut(Playback) -> bool + Send + 'static,
    ) -> Self {
        let (commands, told) = clock::channel(&clock);
        let telling = commands.clone();
        let telling_at = clock.clone();
        network.subscribe(Box::new(move |set| {
            let told = (telling_at.now(), Command::Network(set));
            telling.send(told).is_ok()
        }));
        let buffer = loader.buffer();
        let screen = Screen::new(Arc::clone(&buffer));
        let (waking, waking_at) = (commands.clone(), clock.clone());
        buffer.on_change(Box::new(move || {
            let _ = waking.send((waking_at.now(), Command::Wake));
        }));
        decoder::start(Arc::clone(&buffer), Arc::clone(&screen), rate);
        let (shows, goes_by) = (Arc::clone(&screen), clock.clone());
        thread::Builder::new()
            .name("player".into())
            .spawn(move || run(loader, &shows, &goes_by, &told, show))
            .expect("a thread for the player");
        Self {
            commands,
            clock,
            buffer,
            screen,
        }
    }

    /// Starts a player whose state is shown in `session`.
    ///
    /// `players` is the number of this player in [`Session::players`]. The
    /// session shows this player only while no newer player exists. The other
    /// parameters are the same as for [`Player::start`]. The player calls
    /// `told` each time after it updated the session.
    pub fn start_in(
        session: &Arc<Shown<Session>>,
        players: u64,
        loader: Loader,
        network: &Network,
        clock: Clock,
        rate: u32,
        told: impl FnMut() + Send + 'static,
    ) -> Self {
        let show = shows(Arc::clone(session), players, told);
        let player = Self::start(loader, network, clock, rate, show);
        let screen = Shared(player.screen());
        session.change(|session| {
            if session.players == players {
                session.screen = Some(screen);
            }
        });
        player
    }

    /// Returns the screen that holds the decoded pictures and sound.
    pub fn screen(&self) -> Arc<Screen> {
        Arc::clone(&self.screen)
    }

    /// Seeks to the position `to`, in seconds.
    pub fn seek(&self, to: f64) {
        self.tell(Command::Seek(to));
    }

    /// Sets the playback rate. 1 is normal speed, and 0 is a pause.
    pub fn set_rate(&self, rate: f64) {
        self.tell(Command::Rate(rate));
    }

    fn tell(&self, command: Command) {
        let _ = self.commands.send((self.clock.now(), command));
    }
}

impl Drop for Player {
    /// It stops, its decoder too, though the network still tells it what
    /// it's set to.
    fn drop(&mut self) {
        self.buffer.stop();
        self.tell(Command::Stop);
    }
}

fn run(
    mut loader: Loader,
    screen: &Screen,
    clock: &Clock,
    commands: &Receiver<Told>,
    mut show: impl FnMut(Playback) -> bool,
) {
    let mut shown: Option<(Playback, Instant)> = None;
    // What it was told as it waited.
    let mut waited: Option<Told> = None;
    loop {
        // Read before it looks at what it was told: what was told by then
        // is done before it plays on to then.
        let now = clock.now();
        loop {
            let (at, command) = match waited.take().map_or_else(|| commands.try_recv(), Ok) {
                Ok(told) => told,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            };
            match command {
                Command::Seek(to) => loader.seek(at, to),
                Command::Rate(rate) => loader.set_rate(at, rate),
                Command::Network(set) => loader.set_network(at, set),
                // Nothing it tells the sender changes.
                Command::Wake => continue,
                Command::Stop => return,
            }
            // Shown at once: it's what a sender waits to see.
            shown = None;
        }
        let next = loader.turn(now);
        let playback = loader.playback();
        let moving = playback.moving();
        screen.go_on(now, moving);
        let next = match next {
            Next::At(at) if moving.rate() > 0.0 => Next::At(at.min(now + GOES_ON_EVERY)),
            next => next,
        };
        if worth_showing(shown.as_ref(), &playback, now) {
            if !show(playback.clone()) {
                return;
            }
            shown = Some((playback, now));
        }
        waited = match next {
            Next::Now => None,
            Next::At(at) => match commands.recv_within_from(now, at.saturating_duration_since(now))
            {
                Ok(told) => Some(told),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            Next::Told => match commands.recv_within(Duration::MAX) {
                Ok(told) => Some(told),
                Err(_) => return,
            },
        };
    }
}

/// What player `players` shows of what it plays in `session`, while it's
/// the last player started: `told` once it's shown.
fn shows(
    session: Arc<Shown<Session>>,
    players: u64,
    mut told: impl FnMut() + Send + 'static,
) -> impl FnMut(Playback) -> bool + Send + 'static {
    move |playback| {
        let failed = playback.failed.as_ref().map(ToString::to_string);
        let still = session.change(|session| {
            let still = session.players == players;
            if still {
                session.playback = Some(playback);
            }
            still
        });
        if still {
            if let Some(why) = failed {
                log::info!("could not play it: {why}");
            }
            told();
        }
        still
    }
}

/// Whether `playback` is worth showing, after what was `shown`: what's
/// new but the bytes coming, its end reached, or a while on.
fn worth_showing(shown: Option<&(Playback, Instant)>, playback: &Playback, now: Instant) -> bool {
    let Some((shown, at)) = shown else {
        return true;
    };
    let same_but_bytes = shown.fetches == playback.fetches
        && shown.failed == playback.failed
        && shown.version == playback.version
        && shown.playhead.waiting == playback.playhead.waiting
        && shown.playhead.rate == playback.playhead.rate
        && shown.ended(*at) == playback.ended(now)
        && shown.fetching.as_ref().map(|(name, _)| name)
            == playback.fetching.as_ref().map(|(name, _)| name);
    !same_but_bytes || now.saturating_duration_since(*at) >= SHOWN_EVERY
}

#[cfg(test)]
#[path = "tests/player.rs"]
mod tests;
