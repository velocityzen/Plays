//! PlayCast as an AirPlay device: the receiver, announced over mDNS as the
//! device picked, telling the window what senders do, and keeping who
//! paired with it. What it's told to play, a player fetches, and it says
//! what that does as an Apple TV says it, as late as the network says.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use airplay::receiver::{
    Config, Delivery, Heard, Identity, Owner, Paired, Received, Receiver, Start, Told, queue_info,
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
use crate::session::{Session, Shared, Shown};
use crate::speed::Network;

/// An AirPlay device, on the network till it's dropped.
pub struct AirPlay {
    receiver: Receiver,
    owner: Arc<Emulated>,
    announced: Option<Announced>,
}

impl AirPlay {
    /// Act as `settings` says, taking connections at `at`, as `identity`,
    /// which is kept in `folder` as senders pair. What senders do goes to
    /// `session`, and what it plays is fetched through `network`. Not
    /// announced till `announce`. A Plays is no AirPlay device, and isn't
    /// started as one.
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
        let owner = Arc::new(Emulated {
            device,
            folder,
            identity: Mutex::new(identity.clone()),
            session,
            network,
            rate,
            clock: Clock::system(),
            client: Client::default(),
            player: Mutex::default(),
            random: Mutex::new(fastrand::Rng::new()),
        });
        let config = Config {
            kind: device.receiver(sign_in),
            address: at,
            identity,
            secret,
            clock: Clock::system(),
        };
        let receiver = Receiver::start(config, Arc::clone(&owner) as Arc<dyn Owner>)?;
        Ok(Self {
            receiver,
            owner,
            announced: None,
        })
    }

    /// Announce it over mDNS as `name`, in place of how it was.
    pub fn announce(&mut self, name: &str) -> airplay::Result<()> {
        self.announced = None;
        let device = self.owner.device;
        let announced = self
            .receiver
            .announce(name, device.model(), device.features())?;
        self.announced = Some(announced);
        Ok(())
    }

    /// Its records, as `announce` announces them as `name`.
    #[cfg(test)]
    pub fn services(&self, name: &str) -> Vec<Service> {
        let device = self.owner.device;
        self.receiver
            .services(name, device.model(), device.features())
    }

    /// Where it takes connections.
    pub fn address(&self) -> SocketAddr {
        self.receiver.address()
    }

    /// Who it is, and who paired with it.
    pub fn identity(&self) -> Identity {
        self.owner.identity()
    }

    /// Forget the sender `id` paired, which must pair again.
    pub fn forget(&self, id: &str) {
        self.receiver.forget(id);
        self.owner
            .keep(|identity| identity.paired.retain(|paired| paired.id != id));
    }

    /// Ask for `password` from now on.
    pub fn change_password(&self, password: &str) {
        self.receiver.change_password(password);
    }

    /// The network what it plays is fetched through.
    #[cfg(test)]
    pub fn network(&self) -> &Arc<Network> {
        &self.owner.network
    }
}

impl Drop for AirPlay {
    fn drop(&mut self) {
        // Off mDNS first, so no sender finds it gone.
        self.announced = None;
        self.receiver.stop();
        self.owner.stop();
    }
}

/// The device as the receiver's owner: what it heard goes to the session,
/// who paired is kept, and what plays is played.
struct Emulated {
    device: AirPlayDevice,
    folder: Option<Folder>,
    identity: Mutex<Identity>,
    session: Arc<Shown<Session>>,
    network: Arc<Network>,
    /// The rate its sound is decoded at: its speaker's.
    rate: u32,
    clock: Clock,
    client: Client,
    /// What plays: the sender's id for it and its URL, and its player.
    player: Mutex<Option<(Option<String>, String, Player)>>,
    /// What picks how late each answer comes.
    random: Mutex<fastrand::Rng>,
}

impl Emulated {
    fn identity(&self) -> Identity {
        self.identity
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Change who it is with `change`, and keep it.
    fn keep(&self, change: impl FnOnce(&mut Identity)) {
        let identity = {
            let mut identity = self.identity.lock().unwrap_or_else(PoisonError::into_inner);
            change(&mut identity);
            identity.clone()
        };
        if let Some(folder) = &self.folder
            && let Err(err) = kept::keep_airplay_identity(folder, &identity)
        {
            log::warn!("could not keep who paired with PlayCast: {err}");
        }
    }

    /// What it's told, done: what plays is played, at the rate and from
    /// where it's told.
    fn act(&self, told: &Told) {
        let session = self.session.get();
        let playing = session
            .playing()
            .map(|item| (item.uuid.clone(), item.url.clone()));
        let mut player = lock(&self.player);
        let same = match (&*player, &playing) {
            (Some((uuid, url, _)), Some(playing)) => (uuid, url) == (&playing.0, &playing.1),
            (None, None) => true,
            _ => false,
        };
        match told {
            Told::Play { .. } => {}
            Told::Rate(rate) => {
                if let Some((_, _, player)) = &*player {
                    player.set_rate(*rate);
                }
                return;
            }
            Told::Seek { to, .. } if same => {
                if let Some((_, _, player)) = &*player {
                    player.seek(*to);
                }
                return;
            }
            _ if same => return,
            _ => {}
        }
        *player = None;
        let Some(item) = session.playing() else {
            drop(player);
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
        let show = shows(Arc::clone(&self.session), players);
        let started = Player::start(loader, &self.network, self.clock.clone(), self.rate, show);
        let screen = Shared(started.screen());
        self.session.change(|session| {
            if session.players == players {
                session.screen = Some(screen);
            }
        });
        *player = Some((item.uuid.clone(), item.url.clone(), started));
    }

    /// Play nothing.
    fn stop(&self) {
        *lock(&self.player) = None;
        self.session.change(|session| {
            session.players += 1;
            session.playback = None;
            session.screen = None;
        });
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

/// What player `players` shows of what it plays, in `session`: what it
/// does, while it's the last player started.
fn shows(session: Arc<Shown<Session>>, players: u64) -> impl FnMut(Playback) -> bool {
    move |playback| {
        session.change(|session| {
            let still = session.players == players;
            if still {
                session.playback = Some(playback);
            }
            still
        })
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
    fn heard(&self, heard: Heard) {
        match &heard {
            Heard::ShowPin(pin) => log::info!("shows the PIN {pin}"),
            Heard::Paired(paired) => {
                log::info!("paired with {}", paired.id);
                self.keep(|identity| {
                    identity.paired.retain(|kept| kept.id != paired.id);
                    identity.paired.push(paired.clone());
                });
            }
            Heard::Told(told) => log::info!("told {told:?}"),
            _ => {}
        }
        if is_shown(&heard) {
            self.session.change(|session| session.heard(&heard));
        }
        if let Heard::Told(told) = &heard {
            self.act(told);
        }
    }

    fn playback_info(&self) -> Result<Dictionary, u16> {
        Ok(self.playback())
    }

    fn command(&self, _command: Dictionary, told: Option<Told>) -> Option<Dictionary> {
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

    /// Each answer comes as late as the network says, by its clock.
    fn deliver(&self, _request: &Received) -> Delivery {
        let late = self.network.late().pick(&mut lock(&self.random));
        self.clock.sleep_until(self.clock.now() + late);
        Delivery::Whole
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

/// The senders `identity` paired, by id.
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
