//! The emulated AirPlay device.
//!
//! The device is announced over mDNS as the device that the user picked. It
//! accepts senders, shows the window what they do, and saves the senders that
//! paired with it. A player fetches the media that a sender gives it. The
//! device reports the playback state in the same form as an Apple TV, and
//! delays its answers as the emulated network says.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use airplay::receiver::{
    Config, Core, Delivery, Heard, Identity, Keeper, Owner, Paired, Received, Receiver, Start,
    Told, queue_info,
};
use network::clock::Clock;
use network::lock;
use network::mdns::Announced;
#[cfg(test)]
use network::mdns::Service;
use plist::{Dictionary, Value};
use url::Url;

use crate::device::{AirPlayDevice, SignIn};
use crate::fetch::{Client, Error};
use crate::kept::{self, Folder, Settings};
use crate::loader::{self, AHEAD, Failed, Loader, Playback};
use crate::player::Player;
use crate::session::{Session, Shown};
use crate::speed::Network;

/// An AirPlay device on the network.
///
/// The device leaves the network when this value is dropped.
pub struct AirPlay {
    device: AirPlayDevice,
    announced: Option<Announced>,
    receiver: Receiver<Kept>,
    kept: Arc<Kept>,
}

impl AirPlay {
    /// Starts the device that `settings` describes, and accepts connections at
    /// `at`.
    ///
    /// Senders know the device by `identity`. Each time a sender pairs, the
    /// identity is saved in `folder`. If `folder` is `None`, the identity is
    /// not saved. The device writes what senders do to `session`, and fetches
    /// media through `network`. `rate` is the sample rate of the decoded
    /// sound, in Hz.
    ///
    /// The device is not announced until [`AirPlay::announce`] is called.
    /// Returns an error if the device in `settings` is not an AirPlay device,
    /// or if the receiver cannot start.
    pub fn start(
        settings: &Settings,
        identity: Identity,
        at: IpAddr,
        folder: Option<Folder>,
        session: Arc<Shown<Session>>,
        network: Arc<Network>,
        rate: u32,
    ) -> io::Result<Self> {
        let device = settings.device.airplay().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "a Plays isn't an AirPlay device",
            )
        })?;
        let sign_in = settings.sign_in;
        let secret = match sign_in {
            SignIn::Password => settings.password.clone(),
            // A new PIN each time a sender pairs, as a TV shows.
            SignIn::Pin | SignIn::Open => String::new(),
        };
        let owner = Emulated {
            device,
            folder,
            session,
            network,
            rate,
            clock: Clock::system(),
            client: Client::default(),
            player: None,
            over: false,
            random: fastrand::Rng::new(),
        };
        let core = Core::new(device.receiver(sign_in), identity, &secret, owner);
        let kept = Arc::new(Kept(Mutex::new(core)));
        let config = Config {
            address: at,
            clock: Clock::system(),
        };
        Ok(Self {
            device,
            announced: None,
            receiver: Receiver::start(config, Arc::clone(&kept))?,
            kept,
        })
    }

    /// Announces the device over mDNS as `name`. This replaces the previous
    /// announcement.
    pub fn announce(&mut self, name: &str) -> airplay::Result<()> {
        self.announced = None;
        let device = self.device;
        let announced = self
            .receiver
            .announce(name, device.model(), device.features())?;
        self.announced = Some(announced);
        Ok(())
    }

    /// Returns the mDNS services that [`AirPlay::announce`] announces for
    /// `name`.
    #[cfg(test)]
    pub fn services(&self, name: &str) -> Vec<Service> {
        let device = self.device;
        self.receiver
            .services(name, device.model(), device.features())
    }

    /// Returns the address that accepts connections.
    pub fn address(&self) -> SocketAddr {
        self.receiver.address()
    }

    /// Returns the identity of the device, with the senders that paired with
    /// it.
    pub fn identity(&self) -> Identity {
        self.kept.with(|core| core.identity())
    }

    /// Removes the pairing with the sender `id`. The sender must pair again.
    pub fn forget(&self, id: &str) {
        self.kept.with(|core| core.forget(id));
    }

    /// Changes the password that senders must give from now on.
    pub fn change_password(&self, password: &str) {
        self.kept.with(|core| core.change_password(password));
    }

    /// Returns the emulated network that the device fetches media through.
    #[cfg(test)]
    pub fn network(&self) -> Arc<Network> {
        self.kept.with(|core| Arc::clone(&core.owner.network))
    }
}

impl Drop for AirPlay {
    fn drop(&mut self) {
        // Off mDNS first, so no sender finds it gone.
        self.announced = None;
        // What senders still ask of it plays nothing.
        self.kept.with(|core| core.owner.end());
    }
}

/// The receiver's state, with the emulated device in it.
struct Kept(Mutex<Core<Emulated>>);

impl Keeper for Kept {
    type Owner = Emulated;

    fn with<T>(&self, act: impl FnOnce(&mut Core<Emulated>) -> T) -> T {
        act(&mut lock(&self.0))
    }

    /// Each answer comes as late as the network says, by its clock.
    fn deliver(&self, _request: &Received) -> Delivery {
        let (clock, late) = self.with(|core| {
            let owner = &mut core.owner;
            (
                owner.clock.clone(),
                owner.network.late().pick(&mut owner.random),
            )
        });
        clock.sleep_until(clock.now() + late);
        Delivery::Whole
    }
}

/// The device: what it heard goes to the session, who paired is kept in its
/// folder, and what plays is played.
struct Emulated {
    device: AirPlayDevice,
    folder: Option<Folder>,
    session: Arc<Shown<Session>>,
    network: Arc<Network>,
    /// The rate its sound is decoded at: its speaker's.
    rate: u32,
    clock: Clock,
    client: Client,
    /// What plays: the sender's id for it and its URL, and its player.
    player: Option<(Option<String>, String, Player)>,
    /// Whether it's let go of, and nothing more is played or shown.
    over: bool,
    /// What picks how late each answer comes.
    random: fastrand::Rng,
}

impl Emulated {
    /// What it's told, done: what plays is played, at the rate and from
    /// where it's told.
    fn act(&mut self, told: &Told) {
        let session = self.session.get();
        let playing = session
            .playing()
            .map(|item| (item.uuid.clone(), item.url.clone()));
        let same = match (&self.player, &playing) {
            (Some((uuid, url, _)), Some(playing)) => (uuid, url) == (&playing.0, &playing.1),
            (None, None) => true,
            _ => false,
        };
        match told {
            Told::Play { .. } => {}
            Told::Rate(rate) => {
                if let Some((_, _, player)) = &self.player {
                    player.set_rate(*rate);
                }
                return;
            }
            Told::Seek { to, .. } if same => {
                if let Some((_, _, player)) = &self.player {
                    player.seek(*to);
                }
                return;
            }
            _ if same => return,
            _ => {}
        }
        self.player = None;
        let Some(item) = session.playing() else {
            self.stop();
            return;
        };
        let players = self.session.change(|session| {
            session.players += 1;
            session.playback = None;
            session.screen = None;
            session.players
        });
        let Ok(url) = Url::parse(&item.url) else {
            log::warn!("told to play what's not a URL: {}", item.url);
            return;
        };
        let start = match item.position {
            Start::Seconds(seconds) => loader::Start::Seconds(seconds),
            Start::Share(share) => loader::Start::Share(share),
        };
        let now = self.clock.now();
        let set = self.network.get();
        let loader = Loader::new(
            self.client.clone(),
            url,
            start,
            session.rate,
            None,
            set,
            now,
        );
        let started = Player::start_in(
            &self.session,
            players,
            loader,
            &self.network,
            self.clock.clone(),
            self.rate,
            || {},
        );
        self.player = Some((item.uuid.clone(), item.url.clone(), started));
    }

    /// Play nothing.
    fn stop(&mut self) {
        self.player = None;
        self.session.change(|session| {
            session.players += 1;
            session.playback = None;
            session.screen = None;
        });
    }

    /// Play nothing, whatever it hears from now on.
    fn end(&mut self) {
        self.stop();
        self.over = true;
    }

    /// What it says it does with what plays, as `/playback-info` says it:
    /// nothing at all with nothing to play.
    fn playback(&self) -> Dictionary {
        let session = self.session.get();
        let Some(item) = session.playing() else {
            return Dictionary::new();
        };
        let mut playback = Dictionary::new();
        match &session.playback {
            Some(played) => said(&mut playback, played, self.clock.now()),
            None => {
                playback.insert("rate".into(), session.rate.into());
                playback.insert("readyToPlay".into(), false.into());
                playback.insert("playbackBufferEmpty".into(), true.into());
                if let Start::Seconds(position) = item.position {
                    playback.insert("position".into(), position.into());
                }
            }
        }
        playback
    }
}

/// What `/playback-info` says of what's `played`, at `now`: where it is,
/// what's loaded, whether it waits for more, and why it failed. At its
/// end, it's paused there.
fn said(playback: &mut Dictionary, played: &Playback, now: Instant) {
    let mut put = |key: &str, value: Value| {
        playback.insert(key.into(), value);
    };
    let position = played.position(now);
    let ended = played.ended(now);
    let rate = if ended { 0.0 } else { played.playhead.rate };
    put("rate", rate.into());
    put("position", position.into());
    if let Some(duration) = played.duration {
        put("duration", duration.into());
        put("seekableTimeRanges", ranges(&[(0.0, duration)]));
    }
    put(
        "readyToPlay",
        (played.ready() && played.failed.is_none()).into(),
    );
    put("playbackBufferEmpty", played.empty(now).into());
    let full = played.to_end || played.ahead(now) >= AHEAD;
    put("playbackBufferFull", full.into());
    put(
        "playbackLikelyToKeepUp",
        played.likely_to_keep_up(now).into(),
    );
    put("loadedTimeRanges", ranges(played.loaded.all()));
    if let Some(failed) = &played.failed {
        put("error", error(failed));
    }
}

/// Time ranges, as an Apple TV says them: where each starts, and how long.
fn ranges(ranges: &[(f64, f64)]) -> Value {
    let said = ranges.iter().map(|&(start, end)| {
        let mut range = Dictionary::new();
        range.insert("start".into(), start.into());
        range.insert("duration".into(), (end - start).into());
        Value::Dictionary(range)
    });
    Value::Array(said.collect())
}

/// A failed fetch, as the player's error says it: its domain and code are
/// those of what failed the same way on Apple's platforms.
fn error(failed: &Failed) -> Value {
    let code: i64 = match failed.error {
        // NSURLErrorFileDoesNotExist.
        Error::Status(404) => -1100,
        // NSURLErrorBadServerResponse.
        Error::Status(_) => -1011,
        // NSURLErrorCannotConnectToHost.
        Error::Failed(_) => -1004,
        // NSURLErrorCannotParseResponse.
        Error::Unreadable(_) => -1017,
    };
    let mut error = Dictionary::new();
    error.insert("domain".into(), "NSURLErrorDomain".into());
    error.insert("code".into(), code.into());
    error.insert("localizedDescription".into(), failed.to_string().into());
    Value::Dictionary(error)
}

impl Owner for Emulated {
    fn heard(&mut self, heard: Heard) {
        if self.over {
            return;
        }
        match &heard {
            Heard::ShowPin(pin) => log::info!("shows the PIN {pin}"),
            Heard::Paired(paired) => log::info!("paired with {}", paired.id),
            Heard::Told(told) => log::info!("told {told:?}"),
            Heard::Replaced => log::info!("another sender took over"),
            _ => {}
        }
        if is_shown(&heard) {
            self.session.change(|session| session.heard(&heard));
        }
        match &heard {
            Heard::Told(told) => self.act(told),
            Heard::Replaced => self.stop(),
            _ => {}
        }
    }

    /// Kept as it changes, with the core held, so what's kept is what it is.
    fn store(&mut self, identity: &Identity) {
        if let Some(folder) = &self.folder
            && let Err(err) = kept::keep_airplay_identity(folder, identity)
        {
            log::warn!("could not keep who paired with PlayCast: {err}");
        }
    }

    fn playback_info(&mut self) -> Result<Dictionary, u16> {
        Ok(self.playback())
    }

    fn command(&mut self, _command: Dictionary, told: Option<Told>) -> Option<Dictionary> {
        match told? {
            Told::Asked => {
                let playback = self.playback();
                let session = self.session.get();
                let item = session.playing().and_then(|item| item.uuid.as_deref());
                Some(queue_info(item, &playback, true, session.rated))
            }
            told => {
                self.heard(Heard::Told(told));
                None
            }
        }
    }

    fn info(&self) -> Option<Dictionary> {
        self.device.info()
    }
}

/// Whether the window shows what `heard` changes: not sound, the clock,
/// and requests but a session's start, which come often.
fn is_shown(heard: &Heard) -> bool {
    match heard {
        Heard::Request(Received { method, .. }) => method == "SETUP",
        Heard::Sound { .. } | Heard::Sync(_) | Heard::Resent(_) | Heard::Clock { .. } => false,
        Heard::Unnamed(_) => false,
        Heard::EventAnswer { .. } | Heard::Volume(_) => false,
        _ => true,
    }
}

/// Returns the ids of the senders that paired with `identity`.
pub fn paired_ids(identity: &Identity) -> Vec<String> {
    identity
        .paired
        .iter()
        .map(|Paired { id, .. }| id.clone())
        .collect()
}

#[cfg(test)]
#[path = "tests/airplay.rs"]
mod tests;
