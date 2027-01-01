//! The emulated Plays: a receiver that another Plays casts to.
//!
//! A sender pairs with it by the PIN that it shows. It is advertised over mDNS
//! with the capabilities that the user set in the window. A player fetches the
//! media, only over HTTP and HTTPS.
//!
//! A sender can also set the volume, the tracks, the subtitles and other
//! changes. The receiver accepts and shows them, but plays the media without
//! them.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread;
use std::time::Instant;

use airplay::receiver::Start;
use futures::StreamExt;
use futures::executor::block_on;
use network::clock::Clock;
use network::events::Receiver as Heard;
use network::lock;
use network::mdns::{Advert, AdvertError, Advertised, Service};
use peers::{
    Asked, Capabilities, Command, Connection, Controller, Core, Event, Incoming, Keeper, Load,
    Receiver, Senders, State, Status, Tells,
};
use url::Url;

use crate::fetch::Client;
use crate::kept::{self, Folder, PlaysIdentity};
use crate::loader::{self, Loader, Playback};
use crate::player::Player;
use crate::session::{Item, Session, Shared, Shown, Taken};
use crate::speed::Network;

/// The version of Plays that the receiver reports.
pub const VERSION: &str = concat!("PlayCast ", env!("CARGO_PKG_VERSION"));

/// The error text for a command about media, if nothing that this sender cast
/// is playing.
pub const NOTHING: &str = "nothing plays";

/// The error text for media that does not have an HTTP or HTTPS URL. PlayCast
/// fetches only over HTTP, as a streaming device does.
pub const ONLY_HTTP: &str = "PlayCast plays only HTTP and HTTPS URLs";

/// Why it refuses to play anything more: it's let go of.
const CLOSING: &str = "PlayCast is closing";

/// A receiving Plays on the network.
///
/// The receiver leaves the network when this value is dropped.
pub struct Plays {
    receiver: Receiver,
    owner: Arc<Emulated>,
    /// What it says it can do.
    capabilities: Capabilities,
    advert: Option<Box<dyn Advertised>>,
}

impl Plays {
    /// Starts a receiver that accepts senders at `at` and reports
    /// `capabilities`.
    ///
    /// Senders know the receiver by `identity`. Each time a sender pairs, the
    /// identity is saved in `folder`. If `folder` is `None`, the identity is
    /// not saved. The receiver writes what senders do to `session`, and
    /// fetches media through `network`. `rate` is the sample rate of the
    /// decoded sound, in Hz. `clock` gives the time for playback.
    ///
    /// The receiver is not advertised until [`Plays::announce`] is called.
    /// Returns an error if the address cannot be used, or if a thread cannot
    /// start.
    #[expect(
        clippy::too_many_arguments,
        reason = "what it is, and what it plays by"
    )]
    pub fn start(
        identity: PlaysIdentity,
        capabilities: Capabilities,
        at: IpAddr,
        folder: Option<Folder>,
        session: Arc<Shown<Session>>,
        network: Arc<Network>,
        rate: u32,
        clock: Clock,
    ) -> io::Result<Self> {
        let secret = identity.secret;
        let owner = Arc::new(Emulated {
            folder,
            identity: Mutex::new(identity),
            pairing: Mutex::default(),
            session,
            network,
            rate,
            clock,
            client: Client::default(),
            cast: Mutex::default(),
            connections: AtomicU64::new(0),
        });
        let (receiver, heard) = Receiver::start(
            peers::identity(secret),
            Arc::clone(&owner) as Arc<dyn Senders>,
            Arc::clone(&owner),
            SocketAddr::new(at, 0),
        )
        .map_err(|err| match err {
            peers::Error::Io(err) => err,
            err => io::Error::other(err.to_string()),
        })?;
        thread::Builder::new()
            .name("plays receiver".into())
            .spawn({
                let owner = Arc::clone(&owner);
                move || owner.hear(heard)
            })?;
        Ok(Self {
            receiver,
            owner,
            capabilities,
            advert: None,
        })
    }

    /// Advertises the receiver over mDNS as `name`.
    ///
    /// If the receiver is already advertised, only its name changes.
    pub fn announce(&mut self, name: &str) -> Result<(), AdvertError> {
        self.announce_with(name, |host, service| {
            Ok(Box::new(Advert::start(host, service)?))
        })
    }

    /// Advertises the receiver as [`Plays::announce`] does, but starts the
    /// advertisement with `start`.
    ///
    /// `start` gets the host name and the service. It is not called if the
    /// receiver is already advertised.
    pub fn announce_with(
        &mut self,
        name: &str,
        start: impl FnOnce(&str, Service) -> Result<Box<dyn Advertised>, AdvertError>,
    ) -> Result<(), AdvertError> {
        if let Some(advert) = &mut self.advert {
            return advert.rename(name);
        }
        let id = self.id();
        let host = format!("playcast-{}.local.", id.get(..8).unwrap_or(id));
        self.advert = Some(start(&host, self.service(name))?);
        Ok(())
    }

    /// Returns the mDNS service that advertises the receiver as `name`.
    pub fn service(&self, name: &str) -> Service {
        Service {
            kind: peers::SERVICE.to_owned(),
            instance: name.to_owned(),
            port: self.port(),
            txt: peers::advert(self.id(), VERSION, &self.capabilities),
        }
    }

    /// Changes the capabilities that the receiver reports.
    ///
    /// If the receiver is advertised, the advertisement changes too. Returns
    /// an error if this fails. The receiver then keeps the old capabilities.
    pub fn set_capabilities(&mut self, capabilities: Capabilities) -> Result<(), AdvertError> {
        if capabilities == self.capabilities {
            return Ok(());
        }
        if let Some(advert) = &mut self.advert {
            let txt = peers::advert(self.receiver.id(), VERSION, &capabilities);
            let txt: Vec<(&str, &str)> = txt
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            advert.set_txt(&txt)?;
        }
        self.capabilities = capabilities;
        Ok(())
    }

    /// Returns the id of the receiver, as in its advertisement.
    pub fn id(&self) -> &str {
        self.receiver.id()
    }

    /// Returns the port that accepts senders.
    pub fn port(&self) -> u16 {
        self.receiver.port()
    }

    /// Returns the identity of the receiver, with the senders that paired with
    /// it.
    pub fn identity(&self) -> PlaysIdentity {
        self.owner.identity()
    }

    /// Removes the pairing with the sender `id`.
    ///
    /// A connected sender is told about it. The sender must pair again.
    pub fn forget(&self, id: &str) {
        self.receiver.forget(id);
    }
}

impl Drop for Plays {
    fn drop(&mut self) {
        // Withdrawn first, so no sender finds it gone.
        self.advert = None;
        self.owner.stop();
    }
}

/// The sender `id` let go of: whether it was paired.
fn forget(identity: &mut PlaysIdentity, id: &str) -> bool {
    let before = identity.senders.len();
    identity.senders.retain(|(sender, _)| sender.id != id);
    identity.senders.len() != before
}

impl Senders for Emulated {
    fn key(&self, id: &str) -> Option<[u8; 32]> {
        let identity = lock(&self.identity);
        let paired = (identity.senders.iter()).find(|(sender, _)| sender.id == id);
        paired.map(|(sender, _)| sender.key)
    }

    /// In place of where it paired before.
    fn keep(&self, sender: &Controller, name: Option<&str>) {
        log::info!("paired with {}", sender.id);
        self.change(|identity| {
            forget(identity, &sender.id);
            let name = name.map(str::to_owned);
            identity.senders.push((sender.clone(), name));
        });
    }

    fn forget(&self, id: &str) -> bool {
        self.change(|identity| forget(identity, id))
    }
}

impl Keeper for Emulated {
    fn with<T>(&self, act: impl FnOnce(&mut Core) -> T) -> T {
        act(&mut lock(&self.pairing))
    }
}

/// The receiving Plays, as its threads share it: what it heard goes to
/// the session, who paired is kept, and what a sender cast is played.
struct Emulated {
    folder: Option<Folder>,
    identity: Mutex<PlaysIdentity>,
    /// Who pairs, and the PIN they type.
    pairing: Mutex<Core>,
    session: Arc<Shown<Session>>,
    network: Arc<Network>,
    /// The rate its sound is decoded at: its speaker's.
    rate: u32,
    clock: Clock,
    client: Client,
    cast: Mutex<Cast>,
    /// How many connections it took: each is known by its number.
    connections: AtomicU64,
}

/// What plays.
#[derive(Default)]
struct Cast {
    playing: Option<Playing>,
    /// The number of the connection that cast last, whose sender the
    /// session shows till it goes: though what it cast failed, and plays
    /// no more.
    by: Option<u64>,
    /// Whether it's let go of, and plays nothing more.
    over: bool,
}

/// What a sender cast, playing.
struct Playing {
    /// The number of the connection it was cast on.
    connection: u64,
    tells: Tells,
    player: Player,
    /// Which player it is, as the session counts them.
    players: u64,
    /// Whether the sender was told it played to the end, since it last
    /// played on.
    told_ended: bool,
}

/// A sender connected: its connection's number, who it is as it's shown,
/// and what tells it what happens.
struct Connected {
    number: u64,
    shown: String,
    tells: Tells,
}

impl Emulated {
    fn identity(&self) -> PlaysIdentity {
        self.identity
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Change who it is with `change`, and keep it: kept as it's changed,
    /// so who it is, as it's read, is what's kept.
    fn change<T>(&self, change: impl FnOnce(&mut PlaysIdentity) -> T) -> T {
        let mut identity = self.identity.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = change(&mut identity);
        if let Some(folder) = &self.folder
            && let Err(err) = kept::keep_plays_identity(folder, &identity)
        {
            log::warn!("could not keep who paired with PlayCast: {err}");
        }
        changed
    }

    /// Take in what the receiver hears, till it stops.
    fn hear(self: Arc<Self>, mut heard: Heard<Incoming>) {
        while let Some(incoming) = block_on(heard.next()) {
            match incoming {
                Incoming::Pin { pin, from } => {
                    let from = from.unwrap_or_else(|| "a Plays".into());
                    log::info!("shows the PIN {pin} to {from}");
                    self.session.change(|session| {
                        session.pin = Some(pin);
                        session.pairing = Some(from);
                    });
                }
                Incoming::PinDone => self.session.change(|session| {
                    session.pin = None;
                    session.pairing = None;
                }),
                // The window lists who paired again.
                Incoming::Paired { .. } => self.session.change(|_| ()),
                Incoming::Connected(connection) => {
                    let owner = Arc::clone(&self);
                    let serving = thread::Builder::new()
                        .name("plays connection".into())
                        .spawn(move || owner.serve(connection));
                    if let Err(err) = serving {
                        log::warn!("could not take a sender: {err}");
                    }
                }
                Incoming::Forgot { sender } => {
                    log::info!("forgot {sender}, as it asked");
                    self.session.change(|_| ());
                }
            }
        }
    }

    /// Answer what `connection`'s sender asks, till it goes.
    fn serve(self: Arc<Self>, connection: Connection) {
        let Connection {
            sender,
            name,
            version,
            mut commands,
            tells,
        } = connection;
        log::info!("{name} ({version}) connected");
        let renamed =
            self.identity().senders.iter().any(|(paired, said)| {
                paired.id == sender && said.as_deref() != Some(name.as_str())
            });
        if renamed {
            self.change(|identity| {
                for (paired, said) in &mut identity.senders {
                    if paired.id == sender {
                        *said = Some(name.clone());
                    }
                }
            });
        }
        let from = Connected {
            number: self.connections.fetch_add(1, Ordering::Relaxed) + 1,
            shown: format!("{name} ({version})"),
            tells,
        };
        self.session.change(|session| session.connections += 1);
        while let Some(asked) = block_on(commands.next()) {
            self.answer(&from, asked);
        }
        log::info!("{name} went");
        self.gone(&from);
    }

    /// Answer what's `asked`, what plays held till it's answered: what's
    /// told of what plays comes after the answer.
    fn answer(self: &Arc<Self>, from: &Connected, asked: Asked) {
        log::info!("{} asked {:?}", from.shown, asked.command);
        let number = from.number;
        let mut cast = lock(&self.cast);
        let cast = &mut *cast;
        let answered = match asked.command.clone() {
            Command::Status => return asked.status(self.status(cast, number)),
            Command::Load(load) => self.load(cast, from, &load),
            Command::Play => self.with_cast(cast, number, |playing, session| {
                playing.player.set_rate(1.0);
                playing.told_ended = false;
                session.rate = 1.0;
            }),
            Command::Pause => self.with_cast(cast, number, |playing, session| {
                playing.player.set_rate(0.0);
                session.rate = 0.0;
            }),
            Command::Seek { time } => self.with_cast(cast, number, |playing, session| {
                playing.player.seek(time);
                playing.told_ended = false;
                if let Some(item) = session.queue.first_mut() {
                    item.position = Start::Seconds(time);
                }
            }),
            // Taken and shown: PlayCast plays at its own speed.
            Command::Speed { speed } => self.take(cast, number, |taken| taken.speed = speed),
            // It pauses, as told, and the step is shown: PlayCast shows
            // frames only as it plays.
            Command::Step { forward } => self.with_cast(cast, number, |playing, session| {
                playing.player.set_rate(0.0);
                session.rate = 0.0;
                if let Some(taken) = &mut session.taken {
                    let steps = match forward {
                        true => &mut taken.stepped.0,
                        false => &mut taken.stepped.1,
                    };
                    *steps = steps.saturating_add(1);
                }
            }),
            Command::Volume { volume, muted } => self.take(cast, number, |taken| {
                taken.volume = volume;
                taken.muted = muted;
            }),
            Command::Tracks { video, audio } => self.take(cast, number, |taken| {
                taken.video = video;
                taken.audio = audio;
            }),
            Command::Subtitles { subtitles } => {
                self.take(cast, number, |taken| taken.subtitles = subtitles)
            }
            Command::Changes(changes) => self.take(cast, number, |taken| taken.changes = changes),
            Command::Stop => {
                self.stop_cast(cast, number);
                Ok(())
            }
        };
        match answered {
            Ok(()) => asked.done(),
            Err(why) => {
                log::info!("refused {}: {why}", from.shown);
                asked.refuse(why);
            }
        }
    }

    /// Play `load` in place of what plays: the sender that cast that, if
    /// another, is told it's replaced.
    fn load(
        self: &Arc<Self>,
        cast: &mut Cast,
        from: &Connected,
        load: &Load,
    ) -> Result<(), String> {
        let url = Url::parse(&load.url)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"))
            .ok_or(ONLY_HTTP)?;
        let client = match &load.certificate {
            Some(certificate) => {
                Client::with_certificate(certificate).map_err(|err| err.to_string())?
            }
            None => self.client.clone(),
        };
        if cast.over {
            return Err(CLOSING.into());
        }
        if let Some(before) = cast.playing.take()
            && before.connection != from.number
        {
            before.tells.tell(&Event::Replaced);
        }
        let rate = if load.autoplay { 1.0 } else { 0.0 };
        let players = self.session.change(|session| {
            session.players += 1;
            session.playback = None;
            session.screen = None;
            session.queue = vec![Item {
                uuid: None,
                url: load.url.clone(),
                position: Start::Seconds(load.start),
            }];
            session.rate = rate;
            session.rated = true;
            session.sender = Some(from.shown.clone());
            session.taken = Some(Taken::of(load));
            session.players
        });
        let loader = Loader::new(
            client,
            url,
            loader::Start::Seconds(load.start),
            rate,
            None,
            self.network.get(),
            self.clock.now(),
        );
        let show = shows(Arc::downgrade(self), players);
        let player = Player::start(loader, &self.network, self.clock.clone(), self.rate, show);
        let screen = Shared(player.screen());
        self.session.change(|session| {
            if session.players == players {
                session.screen = Some(screen);
            }
        });
        cast.by = Some(from.number);
        cast.playing = Some(Playing {
            connection: from.number,
            tells: from.tells.clone(),
            player,
            players,
            told_ended: false,
        });
        Ok(())
    }

    /// Do `what` to what plays, and to the session, where the sender on
    /// connection `number` cast it.
    fn with_cast(
        &self,
        cast: &mut Cast,
        number: u64,
        what: impl FnOnce(&mut Playing, &mut Session),
    ) -> Result<(), String> {
        let playing = cast
            .playing
            .as_mut()
            .filter(|playing| playing.connection == number)
            .ok_or(NOTHING)?;
        self.session.change(|session| what(playing, session));
        Ok(())
    }

    /// Take what the sender on connection `number` asks of how what it
    /// cast plays, as `what` changes it.
    fn take(
        &self,
        cast: &mut Cast,
        number: u64,
        what: impl FnOnce(&mut Taken),
    ) -> Result<(), String> {
        self.with_cast(cast, number, |_, session| {
            if let Some(taken) = &mut session.taken {
                what(taken);
            }
        })
    }

    /// What it does with what the sender on connection `number` cast, as
    /// `said` says it: with nothing that sender cast playing, it ended, at
    /// no position.
    fn status(&self, cast: &Cast, number: u64) -> Status {
        let cast_here = cast
            .playing
            .as_ref()
            .is_some_and(|playing| playing.connection == number);
        match cast_here {
            true => said(&self.session.get(), self.clock.now()),
            false => NOTHING_PLAYS,
        }
    }

    /// What player `players` showed: its sender is told once it played to
    /// the end, since it last played on; and if it failed, which ends the
    /// cast, though what it showed stays shown.
    fn shown(&self, players: u64, ended: bool, failed: Option<String>) {
        let mut cast = lock(&self.cast);
        let Some(playing) = cast
            .playing
            .as_mut()
            .filter(|playing| playing.players == players)
        else {
            return;
        };
        if let Some(why) = failed {
            log::info!("could not play it: {why}");
            playing.tells.tell(&Event::Failed(why));
            cast.playing = None;
            return;
        }
        if ended && !playing.told_ended {
            playing.told_ended = true;
            playing.tells.tell(&Event::Ended);
        }
    }

    /// The sender on `from` went: what it cast pauses, and it's shown no
    /// more.
    fn gone(&self, from: &Connected) {
        let mut cast = lock(&self.cast);
        let shown = cast.by == Some(from.number);
        let held = cast
            .playing
            .as_mut()
            .filter(|playing| playing.connection == from.number);
        self.session.change(|session| {
            session.connections = session.connections.saturating_sub(1);
            if shown {
                session.sender = None;
            }
            if let Some(playing) = held {
                playing.player.set_rate(0.0);
                session.rate = 0.0;
            }
        });
    }

    /// Stop what the sender on connection `number` cast, if that plays.
    fn stop_cast(&self, cast: &mut Cast, number: u64) {
        if cast
            .playing
            .as_ref()
            .is_some_and(|playing| playing.connection == number)
        {
            cast.playing = None;
            self.session.change(Session::stop);
        }
    }

    /// Play nothing, now or from now on.
    fn stop(&self) {
        let mut cast = lock(&self.cast);
        cast.over = true;
        cast.playing = None;
        self.session.change(Session::stop);
    }
}

/// The status that a receiver reports while nothing plays.
pub const NOTHING_PLAYS: Status = Status {
    state: State::Ended,
    position: 0.0,
    duration: None,
    speed: 1.0,
};

/// What plays in `session` at `now`, as Plays says it: played to the end;
/// opening, where it's not yet shown; paused, as it was told; waiting for
/// more of it; or playing. Where it is, how long it lasts once that's
/// known, and at its own speed, whatever it was asked.
fn said(session: &Session, now: Instant) -> Status {
    let Some(playback) = &session.playback else {
        let position = match session.playing().map(|item| item.position) {
            Some(Start::Seconds(seconds)) => seconds,
            _ => 0.0,
        };
        return Status {
            state: State::Buffering,
            position,
            duration: None,
            speed: 1.0,
        };
    };
    let state = if playback.ended(now) {
        State::Ended
    } else if session.rate == 0.0 {
        State::Paused
    } else if playback.playhead.waiting {
        State::Buffering
    } else {
        State::Playing
    };
    Status {
        state,
        position: playback.position(now),
        duration: playback.duration,
        speed: 1.0,
    }
}

/// What player `players` shows of what it plays in `owner`'s session,
/// while it's the last player started, and what that tells its sender:
/// told first, so what's shown was told.
fn shows(owner: Weak<Emulated>, players: u64) -> impl FnMut(Playback) -> bool + Send + 'static {
    move |playback| {
        let Some(owner) = owner.upgrade() else {
            return false;
        };
        let ended = playback.ended(owner.clock.now());
        let failed = playback.failed.as_ref().map(ToString::to_string);
        owner.shown(players, ended, failed);
        owner.session.change(|session| {
            let still = session.players == players;
            if still {
                session.playback = Some(playback);
            }
            still
        })
    }
}

#[cfg(test)]
#[path = "tests/plays.rs"]
mod tests;
