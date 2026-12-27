//! The emulated DLNA renderer: a TV or a set-top box.
//!
//! A renderer is a DLNA device that plays media. It is announced over SSDP,
//! the discovery protocol of DLNA, as the device that the user picked. It
//! claims to play the same formats as that device.
//!
//! A sender first gives the media, and then tells the renderer to play it. A
//! player fetches the media only after the second step.
//!
//! The renderer reports its state in the same way as a TV. The state is
//! "transitioning" until the media plays, and while the player waits for more
//! data. It is "stopped" at the end. If the media cannot be played, it is
//! "stopped" with an error.
//!
//! The renderer also accepts and shows the volume and the information that a
//! sender gives about the media.

use std::any::Any;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;

use airplay::receiver::Start;
use dlna::receiver::{self, Answering, Config, Heard, Owner, Receiver, Told};
use dlna::{Described, Fault, TransportState};
use network::clock::Clock;
use network::lock;
use url::Url;

use crate::device::{DlnaDevice, Kind};
use crate::fetch::Client;
use crate::kept::Settings;
use crate::loader::{self, Loader};
use crate::player::Player;
use crate::session::{Given, Item, Session, Shown};
use crate::speed::Network;

/// Who makes it, as it says.
const MANUFACTURER: &str = "PlayCast";

/// How loud it is till it's told, of 100.
const VOLUME: u32 = 50;

/// A DLNA renderer on the network.
///
/// The renderer leaves the network when this value is dropped.
pub struct Dlna {
    receiver: Arc<Receiver>,
    owner: Arc<Emulated>,
    /// Its announcement, which says it's gone once it's dropped.
    announced: Option<Box<dyn Any>>,
}

impl Dlna {
    /// Starts the renderer that `settings` describes, and accepts senders at
    /// `at`.
    ///
    /// Senders know the renderer by `udn`, its unique device name. The
    /// renderer writes what senders do to `session`, and fetches media through
    /// `network`. `rate` is the sample rate of the decoded sound, in Hz.
    /// `clock` gives the time for playback.
    ///
    /// The renderer is not announced until [`Dlna::announce`] is called.
    /// Returns an error if the device in `settings` is not a DLNA renderer, or
    /// if the receiver cannot start.
    pub fn start(
        settings: &Settings,
        udn: String,
        at: IpAddr,
        session: Arc<Shown<Session>>,
        network: Arc<Network>,
        rate: u32,
        clock: Clock,
    ) -> io::Result<Self> {
        let Kind::Dlna(device) = settings.device.kind() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a DLNA renderer",
            ));
        };
        let owner = Arc::new(Emulated {
            device,
            receiver: OnceLock::new(),
            session,
            network,
            rate,
            clock: clock.clone(),
            client: Client::default(),
            cast: Mutex::new(Cast {
                given: None,
                next: None,
                stage: Stage::On,
                player: None,
                volume: VOLUME,
                muted: false,
            }),
            subscribed: Mutex::default(),
            random: Mutex::new(fastrand::Rng::new()),
        });
        let config = Config {
            udn,
            name: settings.name.clone(),
            manufacturer: MANUFACTURER.into(),
            model: settings.device.model().into(),
            evented: true,
            address: SocketAddr::new(at, 0),
            clock,
        };
        let owned = Arc::new(Owned(Arc::clone(&owner)));
        let receiver = Arc::new(Receiver::start(config, owned)?);
        let _ = owner.receiver.set(Arc::downgrade(&receiver));
        Ok(Self {
            receiver,
            owner,
            announced: None,
        })
    }

    /// Announces the renderer over SSDP as `name`. This replaces the previous
    /// announcement.
    pub fn announce(&mut self, name: &str) -> io::Result<()> {
        self.announce_with(name, |receiver| Ok(Box::new(receiver.announce()?)))
    }

    /// As `announce`, its announcement started by `start`.
    fn announce_with(
        &mut self,
        name: &str,
        start: impl FnOnce(&Receiver) -> io::Result<Box<dyn Any>>,
    ) -> io::Result<()> {
        // Gone first: senders look again at who it is only as it comes.
        self.announced = None;
        self.receiver.rename(name);
        self.announced = Some(start(&self.receiver)?);
        Ok(())
    }

    /// Returns the UDN (unique device name) that senders know the renderer by.
    pub fn udn(&self) -> &str {
        self.receiver.udn()
    }

    /// Returns the address that accepts senders.
    pub fn address(&self) -> SocketAddr {
        self.receiver.address()
    }
}

impl Drop for Dlna {
    fn drop(&mut self) {
        // Said gone first, so no sender finds it gone.
        self.announced = None;
        self.receiver.stop();
        self.owner.stop();
    }
}

/// The renderer, as its threads share it: what senders ask goes to the
/// session, and what one gives it is played.
struct Emulated {
    device: DlnaDevice,
    /// Whose events say what it does.
    receiver: OnceLock<Weak<Receiver>>,
    session: Arc<Shown<Session>>,
    network: Arc<Network>,
    /// The rate its sound is decoded at: its speaker's.
    rate: u32,
    clock: Clock,
    client: Client,
    cast: Mutex<Cast>,
    /// Those subscribed to its events, oldest first: each subscription's
    /// id, and its sender's address.
    subscribed: Mutex<Vec<(String, IpAddr)>>,
    /// What picks how late each answer is.
    random: Mutex<fastrand::Rng>,
}

/// What it was given, and what plays it.
struct Cast {
    given: Option<Media>,
    /// What it goes on to by itself once that ends.
    next: Option<Media>,
    stage: Stage,
    player: Option<Player>,
    /// 0 to 100.
    volume: u32,
    muted: bool,
}

/// Whether it plays what it's given.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    On,
    /// What it was given ended with nothing next: it's stopped till it's
    /// told to play, whatever it's given next.
    Ended,
    /// It's let go of, and plays nothing more.
    Over,
}

/// What it was given to play.
#[derive(Clone)]
struct Media {
    url: Url,
    /// As it was given, and the DIDL-Lite with it.
    said: String,
    metadata: String,
    described: Described,
}

impl Media {
    /// `url` as a sender gave it, with `metadata`: none where it's empty.
    fn read(url: String, metadata: String) -> Result<Option<Self>, Fault> {
        if url.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            url: Url::parse(&url)
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https"))
                .ok_or(Fault::ResourceNotFound)?,
            described: Described::read(&metadata),
            said: url,
            metadata,
        }))
    }
}

impl Emulated {
    /// Have those subscribed told what it does now: called with nothing of
    /// its own locked.
    fn changed(&self) {
        if let Some(receiver) = self.receiver.get().and_then(Weak::upgrade) {
            receiver.changed();
        }
    }

    /// Have `given` to play once it's told to, in place of what plays, and
    /// nothing after it.
    fn set(&self, cast: &mut Cast, given: Option<Media>) -> Result<(), Fault> {
        if cast.stage == Stage::Over {
            return Err(Fault::TransitionNotAvailable);
        }
        cast.player = None;
        cast.given = given;
        cast.next = None;
        self.session.change(Session::stop);
        Ok(())
    }

    /// Go on to what's next, if what plays is at its end: with nothing
    /// next, it's stopped there.
    fn go_on(self: &Arc<Self>) {
        let mut cast = lock(&self.cast);
        if cast.stage != Stage::On || !ended(&self.session.get(), self.clock.now()) {
            return;
        }
        let Some(next) = cast.next.take() else {
            cast.stage = Stage::Ended;
            return;
        };
        log::info!("goes on to {}", next.said);
        let went_on = self.set(&mut cast, Some(next));
        if let Err(fault) = went_on.and_then(|()| self.play(&mut cast)) {
            log::info!("could not go on: {fault:?}");
        }
    }

    /// Play on, or play what it was given from its start.
    fn play(self: &Arc<Self>, cast: &mut Cast) -> Result<(), Fault> {
        let given = cast.given.clone().ok_or(Fault::TransitionNotAvailable)?;
        if let Some(player) = self.playing(cast) {
            player.set_rate(1.0);
            self.session.change(|session| session.rate = 1.0);
            return Ok(());
        }
        // What ended or failed, let go of.
        cast.player = None;
        cast.stage = Stage::On;
        let players = self.session.change(|session| {
            session.stop();
            session.queue = vec![Item {
                uuid: None,
                url: given.said,
                position: Start::Seconds(0.0),
            }];
            session.rate = 1.0;
            session.rated = true;
            session.given = Some(Given {
                kind: None,
                title: given.described.title,
                artist: given.described.artist,
                album: given.described.album,
                cover: given.described.cover,
                subtitles: given.described.subtitles,
                volume: cast.volume,
                muted: cast.muted,
                stream: None,
            });
            session.players
        });
        let loader = Loader::new(
            self.client.clone(),
            given.url,
            loader::Start::Seconds(0.0),
            1.0,
            given.described.duration,
            self.network.get(),
            self.clock.now(),
        );
        let owner = Arc::downgrade(self);
        let told = move || {
            if let Some(owner) = owner.upgrade() {
                owner.go_on();
                owner.changed();
            }
        };
        cast.player = Some(Player::start_in(
            &self.session,
            players,
            loader,
            &self.network,
            self.clock.clone(),
            self.rate,
            told,
        ));
        Ok(())
    }

    /// What plays, unless it's stopped, as at its end.
    fn playing<'a>(&self, cast: &'a Cast) -> Option<&'a Player> {
        let state = state(&self.session.get(), self.clock.now());
        cast.player
            .as_ref()
            .filter(|_| state != TransportState::Stopped)
    }

    /// Do what it's `told` with `cast`, what it was given.
    fn act(self: &Arc<Self>, cast: &mut Cast, told: Told) -> Result<(), Fault> {
        match told {
            Told::Set { url, metadata } => self.set(cast, Media::read(url, metadata)?),
            Told::Next { url, metadata } => {
                cast.next = Media::read(url, metadata)?;
                Ok(())
            }
            Told::Play => self.play(cast),
            Told::Pause => {
                let player = self.playing(cast).ok_or(Fault::TransitionNotAvailable)?;
                player.set_rate(0.0);
                self.session.change(|session| session.rate = 0.0);
                Ok(())
            }
            Told::Stop => {
                if cast.given.is_none() {
                    return Err(Fault::TransitionNotAvailable);
                }
                cast.player = None;
                self.session.change(Session::stop);
                Ok(())
            }
            // Both go by the media's time, as it's one track.
            Told::Seek { to, .. } => {
                let player = self.playing(cast).ok_or(Fault::TransitionNotAvailable)?;
                player.seek(to);
                self.session.change(|session| {
                    if let Some(item) = session.queue.first_mut() {
                        item.position = Start::Seconds(to);
                    }
                });
                Ok(())
            }
            // Taken and shown: PlayCast plays at its own volume.
            Told::Volume(volume) => {
                cast.volume = volume;
                self.show_volume(cast);
                Ok(())
            }
            Told::Muted(muted) => {
                cast.muted = muted;
                self.show_volume(cast);
                Ok(())
            }
        }
    }

    fn show_volume(&self, cast: &Cast) {
        self.session.change(|session| {
            if let Some(given) = &mut session.given {
                given.volume = cast.volume;
                given.muted = cast.muted;
            }
        });
    }

    /// Change who's subscribed with `change`, and show who is.
    fn subscribers(&self, change: impl FnOnce(&mut Vec<(String, IpAddr)>)) {
        let mut subscribed = lock(&self.subscribed);
        change(&mut subscribed);
        self.session.change(|session| {
            session.connections = subscribed.len();
            session.sender = subscribed.last().map(|(_, at)| at.to_string());
        });
    }

    /// Play nothing, now or from now on.
    fn stop(&self) {
        let mut cast = lock(&self.cast);
        cast.stage = Stage::Over;
        cast.player = None;
        cast.given = None;
        cast.next = None;
        self.session.change(Session::stop);
    }
}

/// The renderer as its receiver has it do things: shared, as the player's
/// thread tells it what plays.
struct Owned(Arc<Emulated>);

impl Owner for Owned {
    fn told(&self, told: Told) -> Result<(), Fault> {
        log::info!("told {told:?}");
        self.0.act(&mut lock(&self.0.cast), told)
    }

    fn playback(&self) -> receiver::Playback {
        let cast = lock(&self.0.cast);
        let session = self.0.session.get();
        said(&cast, &session, self.0.clock.now())
    }

    fn sink(&self) -> String {
        self.0.device.plays()
    }

    fn heard(&self, heard: Heard) {
        match heard {
            // What it's told to do, `told` says; what it's asked comes every
            // second.
            Heard::Asked(_) | Heard::Renewed { .. } => {}
            Heard::Subscribed { sid, at, .. } => {
                log::info!("{at} subscribed");
                self.0.subscribers(|subscribed| subscribed.push((sid, at)));
            }
            Heard::Gone { sid, .. } => {
                log::info!("{sid} is over");
                self.0
                    .subscribers(|subscribed| subscribed.retain(|(it, _)| *it != sid));
            }
        }
    }

    /// Each answer comes as late as the network says, by its clock.
    fn deliver(&self, _answering: Answering<'_>) {
        let late = self.0.network.late().pick(&mut lock(&self.0.random));
        self.0.clock.sleep_until(self.0.clock.now() + late);
    }
}

/// What `cast` does at `now`, as `session` shows it: nothing with nothing
/// given to it. How long it lasts is as its player finds, or till then as
/// its sender said.
fn said(cast: &Cast, session: &Session, now: Instant) -> receiver::Playback {
    let (next_url, next_metadata) = (cast.next.as_ref())
        .map(|next| (next.said.clone(), next.metadata.clone()))
        .unwrap_or_default();
    let Some(media) = &cast.given else {
        return receiver::Playback {
            url: String::new(),
            metadata: String::new(),
            track: None,
            next_url,
            next_metadata,
            state: TransportState::NoMedia,
            failed: false,
            position: 0.0,
            duration: 0.0,
            volume: cast.volume,
            muted: cast.muted,
        };
    };
    let playback = session.playback.as_ref();
    let told = match session.playing().map(|item| item.position) {
        Some(Start::Seconds(seconds)) => seconds,
        _ => 0.0,
    };
    receiver::Playback {
        url: media.said.clone(),
        metadata: media.metadata.clone(),
        track: None,
        next_url,
        next_metadata,
        // It goes on by itself.
        state: match cast.next.is_some() && cast.stage == Stage::On && ended(session, now) {
            true => TransportState::Transitioning,
            false => state(session, now),
        },
        failed: playback.is_some_and(|playback| playback.failed.is_some()),
        position: playback.map_or(told, |playback| playback.position(now)),
        duration: playback
            .and_then(|playback| playback.duration)
            .or(media.described.duration)
            .unwrap_or_default(),
        volume: cast.volume,
        muted: cast.muted,
    }
}

/// Whether what plays is at its end at `now`, having played.
fn ended(session: &Session, now: Instant) -> bool {
    session.playing().is_some()
        && (session.playback.as_ref())
            .is_some_and(|playback| playback.failed.is_none() && playback.ended(now))
}

/// What a renderer given something does at `now`, as `session` shows it.
fn state(session: &Session, now: Instant) -> TransportState {
    if session.playing().is_none() {
        return TransportState::Stopped;
    }
    match &session.playback {
        Some(playback) if playback.failed.is_some() || playback.ended(now) => {
            TransportState::Stopped
        }
        _ if session.rate == 0.0 => TransportState::Paused,
        Some(playback) if !playback.playhead.waiting => TransportState::Playing,
        _ => TransportState::Transitioning,
    }
}

#[cfg(test)]
#[path = "tests/dlna.rs"]
mod tests;
