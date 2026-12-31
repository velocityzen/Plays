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
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use airplay::receiver::Start;
use dlna::receiver::{self, Answering, Config, Core, Heard, Keeper, Owner, Receiver, Told};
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
    /// Its announcement, which says it's gone once it's dropped.
    announced: Option<Box<dyn Any>>,
    receiver: Receiver<Kept>,
    kept: Arc<Kept>,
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
        let config = Config {
            udn,
            manufacturer: MANUFACTURER.into(),
            model: settings.device.model().into(),
            evented: true,
            address: SocketAddr::new(at, 0),
            clock: clock.clone(),
        };
        let kept = Arc::new_cyclic(|kept| {
            Kept(Mutex::new(Core::new(Emulated {
                kept: Weak::clone(kept),
                name: settings.name.clone(),
                device,
                session,
                network,
                rate,
                clock,
                client: Client::default(),
                cast: Cast::default(),
                subscribed: Vec::new(),
                random: fastrand::Rng::new(),
            })))
        });
        Ok(Self {
            announced: None,
            receiver: Receiver::start(config, Arc::clone(&kept))?,
            kept,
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
        start: impl FnOnce(&Receiver<Kept>) -> io::Result<Box<dyn Any>>,
    ) -> io::Result<()> {
        // Gone first: senders look again at who it is only as it comes.
        self.announced = None;
        self.kept.with(|core| name.clone_into(&mut core.owner.name));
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
        // What senders still ask of it plays nothing.
        self.kept.with(|core| core.owner.stop());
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
    fn deliver(&self, _answering: Answering<'_>) {
        let (clock, late) = self.with(|core| {
            let owner = &mut core.owner;
            (
                owner.clock.clone(),
                owner.network.late().pick(&mut owner.random),
            )
        });
        clock.sleep_until(clock.now() + late);
    }
}

/// The renderer: what senders ask goes to the session, and what one gives it
/// is played.
struct Emulated {
    /// What holds it, for its player to say what it does.
    kept: Weak<Kept>,
    /// What senders list it as now.
    name: String,
    device: DlnaDevice,
    session: Arc<Shown<Session>>,
    network: Arc<Network>,
    /// The rate its sound is decoded at: its speaker's.
    rate: u32,
    clock: Clock,
    client: Client,
    cast: Cast,
    /// Those subscribed to its events, oldest first: each subscription's
    /// id, and its sender's address.
    subscribed: Vec<(String, IpAddr)>,
    /// What picks how late each answer is.
    random: fastrand::Rng,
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

impl Default for Cast {
    fn default() -> Self {
        Self {
            given: None,
            next: None,
            stage: Stage::On,
            player: None,
            volume: VOLUME,
            muted: false,
        }
    }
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
    /// Have `given` to play once it's told to, in place of what plays, and
    /// nothing after it.
    fn set(&mut self, given: Option<Media>) -> Result<(), Fault> {
        if self.cast.stage == Stage::Over {
            return Err(Fault::TransitionNotAvailable);
        }
        self.cast.player = None;
        self.cast.given = given;
        self.cast.next = None;
        self.session.change(Session::stop);
        Ok(())
    }

    /// Go on to what's next, if what plays is at its end: with nothing
    /// next, it's stopped there.
    fn go_on(&mut self) {
        if self.cast.stage != Stage::On || !ended(&self.session.get(), self.clock.now()) {
            return;
        }
        let Some(next) = self.cast.next.take() else {
            self.cast.stage = Stage::Ended;
            return;
        };
        log::info!("goes on to {}", next.said);
        if let Err(fault) = self.set(Some(next)).and_then(|()| self.play()) {
            log::info!("could not go on: {fault:?}");
        }
    }

    /// Play on, or play what it was given from its start.
    fn play(&mut self) -> Result<(), Fault> {
        let given = (self.cast.given.clone()).ok_or(Fault::TransitionNotAvailable)?;
        if let Some(player) = self.playing() {
            player.set_rate(1.0);
            self.session.change(|session| session.rate = 1.0);
            return Ok(());
        }
        // What ended or failed, let go of.
        self.cast.player = None;
        self.cast.stage = Stage::On;
        let (volume, muted) = (self.cast.volume, self.cast.muted);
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
                volume,
                muted,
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
        let kept = Weak::clone(&self.kept);
        let told = move || {
            if let Some(kept) = kept.upgrade() {
                kept.with(tell);
            }
        };
        self.cast.player = Some(Player::start_in(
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
    fn playing(&self) -> Option<&Player> {
        let state = state(&self.session.get(), self.clock.now());
        (self.cast.player.as_ref()).filter(|_| state != TransportState::Stopped)
    }

    fn show_volume(&self) {
        self.session.change(|session| {
            if let Some(given) = &mut session.given {
                given.volume = self.cast.volume;
                given.muted = self.cast.muted;
            }
        });
    }

    /// Show who's subscribed.
    fn show_subscribed(&self) {
        self.session.change(|session| {
            session.connections = self.subscribed.len();
            session.sender = self.subscribed.last().map(|(_, at)| at.to_string());
        });
    }

    /// Play nothing, now or from now on.
    fn stop(&mut self) {
        self.cast = Cast {
            stage: Stage::Over,
            volume: self.cast.volume,
            muted: self.cast.muted,
            ..Cast::default()
        };
        self.session.change(Session::stop);
    }
}

/// Have those subscribed told what the device in `core` does now, gone on to
/// what's next, if what played is at its end.
fn tell(core: &mut Core<Emulated>) {
    core.owner.go_on();
    core.changed();
}

impl Owner for Emulated {
    fn told(&mut self, told: Told) -> Result<(), Fault> {
        log::info!("told {told:?}");
        match told {
            Told::Set { url, metadata } => self.set(Media::read(url, metadata)?),
            Told::Next { url, metadata } => {
                self.cast.next = Media::read(url, metadata)?;
                Ok(())
            }
            Told::Play => self.play(),
            Told::Pause => {
                let player = self.playing().ok_or(Fault::TransitionNotAvailable)?;
                player.set_rate(0.0);
                self.session.change(|session| session.rate = 0.0);
                Ok(())
            }
            Told::Stop => {
                if self.cast.given.is_none() {
                    return Err(Fault::TransitionNotAvailable);
                }
                self.cast.player = None;
                self.session.change(Session::stop);
                Ok(())
            }
            // Both go by the media's time, as it's one track.
            Told::Seek { to, .. } => {
                let player = self.playing().ok_or(Fault::TransitionNotAvailable)?;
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
                self.cast.volume = volume;
                self.show_volume();
                Ok(())
            }
            Told::Muted(muted) => {
                self.cast.muted = muted;
                self.show_volume();
                Ok(())
            }
        }
    }

    fn name(&self) -> String {
        self.name.clone()
    }

    fn playback(&self) -> receiver::Playback {
        said(&self.cast, &self.session.get(), self.clock.now())
    }

    fn sink(&self) -> String {
        self.device.plays()
    }

    fn heard(&mut self, heard: Heard) {
        match heard {
            // What it's told to do, `told` says; what it's asked comes every
            // second.
            Heard::Asked(_) | Heard::Renewed { .. } => {}
            Heard::Subscribed { sid, at, .. } => {
                log::info!("{at} subscribed");
                self.subscribed.push((sid, at));
                self.show_subscribed();
            }
            Heard::Gone { sid, .. } => {
                log::info!("{sid} is over");
                self.subscribed.retain(|(it, _)| *it != sid);
                self.show_subscribed();
            }
        }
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
