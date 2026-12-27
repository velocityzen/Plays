//! The emulated Google Cast device: a Chromecast or a Google TV.
//!
//! The device is advertised over mDNS as the device that the user picked. Its
//! Default Media Receiver, the standard player app of Google Cast, plays what
//! senders load. A player fetches the media, only over HTTP and HTTPS, and the
//! device reports the playback state to the senders. The device also accepts
//! and shows the volume, the chosen subtitles and the information that a
//! sender gives about the media.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;

use airplay::receiver::Start;
use chromecast::receiver::{Config, Heard, Loaded, Owner, Playback, Receiver, Refused, Told};
use chromecast::{
    Capabilities, Fingerprint, HlsSegments, IdleReason, Media, PlayerState, TextTrack, Volume,
};
use network::clock::Clock;
use network::lock;
use network::mdns::{Advert, AdvertError, Advertised, Service};
use url::Url;

use crate::device::Kind;
use crate::fetch::Client;
use crate::kept::{CastIdentity, Settings};
use crate::loader::{self, Loader};
use crate::player::Player;
use crate::session::{Given, Item, Session, Shown};
use crate::speed::Network;

/// What a Chromecast and a Google TV say they do: pictures and sound, with
/// what else theirs say.
const CAPABILITIES: Capabilities = Capabilities(463_365);

/// Its volume till it's told another.
const VOLUME: Volume = Volume {
    level: 0.5,
    muted: false,
};

/// A stream's volume as it's loaded.
const FULL: Volume = Volume {
    level: 1.0,
    muted: false,
};

/// A Google Cast device on the network.
///
/// The device leaves the network when this value is dropped.
pub struct Chromecast {
    identity: CastIdentity,
    receiver: Arc<Receiver>,
    owner: Arc<Emulated>,
    advert: Option<Box<dyn Advertised>>,
}

impl Chromecast {
    /// Starts the device that `settings` describes, and accepts senders at
    /// `at`.
    ///
    /// Senders know the device by `identity`. The device writes what senders
    /// do to `session`, and fetches media through `network`. `rate` is the
    /// sample rate of the decoded sound, in Hz. `clock` gives the time for
    /// playback.
    ///
    /// The device is not advertised until [`Chromecast::announce`] is called.
    /// Returns an error if the device in `settings` is not a Google Cast
    /// device, or if the receiver cannot start.
    pub fn start(
        settings: &Settings,
        identity: CastIdentity,
        at: IpAddr,
        session: Arc<Shown<Session>>,
        network: Arc<Network>,
        rate: u32,
        clock: Clock,
    ) -> io::Result<Self> {
        if settings.device.kind() != Kind::Chromecast {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a Google Cast device",
            ));
        }
        let owner = Arc::new(Emulated {
            receiver: OnceLock::new(),
            session,
            network,
            rate,
            clock: clock.clone(),
            client: Client::default(),
            cast: Mutex::new(Cast {
                loaded: None,
                volume: VOLUME,
                over: false,
            }),
            connected: Mutex::default(),
            random: Mutex::new(fastrand::Rng::new()),
        });
        let config = Config {
            id: identity.id.clone(),
            model: settings.device.model().into(),
            capabilities: CAPABILITIES,
            certificate: identity.certificate.clone(),
            identity: None,
            address: SocketAddr::new(at, 0),
            clock,
        };
        let owned = Arc::new(Owned(Arc::clone(&owner)));
        let receiver = Arc::new(Receiver::start(config, owned)?);
        let _ = owner.receiver.set(Arc::downgrade(&receiver));
        Ok(Self {
            identity,
            receiver,
            owner,
            advert: None,
        })
    }

    /// Advertises the device over mDNS as `name`.
    ///
    /// If the device is already advertised, only its name changes.
    pub fn announce(&mut self, name: &str) -> Result<(), AdvertError> {
        self.announce_with(name, |host, service| {
            Ok(Box::new(Advert::start(host, service)?))
        })
    }

    /// As `announce`, its advert started by `start` where there's none.
    fn announce_with(
        &mut self,
        name: &str,
        start: impl FnOnce(&str, Service) -> Result<Box<dyn Advertised>, AdvertError>,
    ) -> Result<(), AdvertError> {
        let service = self.receiver.service(name);
        // It's its record that names it, its instance staying the same.
        if let Some(advert) = &mut self.advert {
            let txt: Vec<(&str, &str)> = service
                .txt
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            return advert.set_txt(&txt);
        }
        let id = self.id();
        let host = format!("playcast-{}.local.", id.get(..8).unwrap_or(id));
        self.advert = Some(start(&host, service)?);
        Ok(())
    }

    /// Returns the identity that senders know the device by.
    pub fn identity(&self) -> &CastIdentity {
        &self.identity
    }

    /// Returns the id of the device, which is 32 hexadecimal digits.
    pub fn id(&self) -> &str {
        self.receiver.id()
    }

    /// Returns the fingerprint of the certificate of the device.
    pub fn fingerprint(&self) -> Fingerprint {
        self.identity.certificate.fingerprint()
    }

    /// Returns the address that accepts senders.
    pub fn address(&self) -> SocketAddr {
        self.receiver.address()
    }
}

impl Drop for Chromecast {
    fn drop(&mut self) {
        // Withdrawn first, so no sender finds it gone.
        self.advert = None;
        self.receiver.stop();
        self.owner.stop();
    }
}

/// The device, as its threads share it: what senders ask goes to the
/// session, and what one loads is played.
struct Emulated {
    /// Whose senders are told what it does.
    receiver: OnceLock<Weak<Receiver>>,
    session: Arc<Shown<Session>>,
    network: Arc<Network>,
    /// The rate its sound is decoded at: its speaker's.
    rate: u32,
    clock: Clock,
    client: Client,
    cast: Mutex<Cast>,
    /// The senders connected, the last to come last, by number, and where
    /// each is.
    connected: Mutex<Vec<(u64, IpAddr)>>,
    /// What picks how late each answer is.
    random: Mutex<fastrand::Rng>,
}

/// What it was given, and its own volume.
struct Cast {
    loaded: Option<Playing>,
    volume: Volume,
    /// Whether it's let go of, and plays nothing more.
    over: bool,
}

/// What was loaded, and what plays it.
struct Playing {
    tracks: Vec<TextTrack>,
    player: Player,
}

impl Emulated {
    /// Have senders told what it does now.
    fn changed(&self) {
        if let Some(receiver) = self.receiver.get().and_then(Weak::upgrade) {
            receiver.changed();
        }
    }

    /// Have it go on to what a sender queued, if what plays is at its end.
    /// Called with nothing of its own locked.
    fn go_on(&self) {
        let state = said(&self.session.get(), self.clock.now()).state;
        if state == PlayerState::Idle(Some(IdleReason::Finished))
            && let Some(receiver) = self.receiver.get().and_then(Weak::upgrade)
        {
            receiver.go_on();
        }
    }

    /// Play `loaded` in place of what plays.
    fn load(self: &Arc<Self>, cast: &mut Cast, loaded: Loaded) -> Result<(), Refused> {
        let media = loaded.media;
        let url = Url::parse(&media.url)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"))
            .ok_or(Refused)?;
        if cast.over {
            return Err(Refused);
        }
        let rate = if loaded.autoplay { 1.0 } else { 0.0 };
        let players = self.session.change(|session| {
            session.stop();
            session.queue = vec![Item {
                uuid: None,
                url: media.url.clone(),
                position: Start::Seconds(loaded.start),
            }];
            session.rate = rate;
            session.rated = true;
            session.given = Some(given(&media, &loaded.active_tracks, cast.volume));
            session.players
        });
        let loader = Loader::new(
            self.client.clone(),
            url,
            loader::Start::Seconds(loaded.start),
            rate,
            media.duration,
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
        let player = Player::start_in(
            &self.session,
            players,
            loader,
            &self.network,
            self.clock.clone(),
            self.rate,
            told,
        );
        cast.loaded = Some(Playing {
            tracks: media.text_tracks,
            player,
        });
        Ok(())
    }

    /// What plays, unless it's over, at its end or as it couldn't.
    fn playing<'a>(&self, cast: &'a Cast) -> Result<&'a Player, Refused> {
        let state = said(&self.session.get(), self.clock.now()).state;
        match (&cast.loaded, state) {
            (None, _) | (_, PlayerState::Idle(_)) => Err(Refused),
            (Some(playing), _) => Ok(&playing.player),
        }
    }

    /// Do what it's `told` with `cast`, what it was given.
    fn act(self: &Arc<Self>, cast: &mut Cast, told: Told) -> Result<(), Refused> {
        let rate = match told {
            Told::Load(loaded) => return self.load(cast, *loaded),
            Told::Play => 1.0,
            Told::Pause => 0.0,
            Told::Seek(to) => {
                self.playing(cast)?.seek(to);
                self.session.change(|session| {
                    if let Some(item) = session.queue.first_mut() {
                        item.position = Start::Seconds(to);
                    }
                });
                return Ok(());
            }
            Told::Stop => {
                cast.loaded = None;
                self.session.change(Session::stop);
                return Ok(());
            }
            // Taken and shown: PlayCast shows no subtitles beside HLS.
            Told::Tracks { active, .. } => {
                let tracks = &cast.loaded.as_ref().ok_or(Refused)?.tracks;
                let said = subtitles(tracks, &active);
                self.given(|given| given.subtitles = said);
                return Ok(());
            }
            // As are both volumes: PlayCast plays at its own.
            Told::StreamVolume(volume) => {
                self.given(|given| given.stream = Some(loudness(volume)));
                return Ok(());
            }
            Told::Volume(volume) => {
                cast.volume = volume;
                self.given(|given| (given.volume, given.muted) = loudness(volume));
                return Ok(());
            }
        };
        self.playing(cast)?.set_rate(rate);
        self.session.change(|session| session.rate = rate);
        Ok(())
    }

    /// Change what's shown of what a sender said with `change`.
    fn given(&self, change: impl FnOnce(&mut Given)) {
        self.session.change(|session| {
            if let Some(given) = &mut session.given {
                change(given);
            }
        });
    }

    /// Change who's connected with `change`, and show who is.
    fn connections(&self, change: impl FnOnce(&mut Vec<(u64, IpAddr)>)) {
        let mut connected = lock(&self.connected);
        change(&mut connected);
        self.session.change(|session| {
            session.connections = connected.len();
            session.sender = connected.last().map(|(_, at)| at.to_string());
        });
    }

    /// Play nothing, now or from now on.
    fn stop(&self) {
        let mut cast = lock(&self.cast);
        cast.over = true;
        cast.loaded = None;
        self.session.change(Session::stop);
    }
}

/// The device as its receiver has it do things: shared, as the player's
/// thread tells it what plays.
struct Owned(Arc<Emulated>);

impl Owner for Owned {
    fn told(&self, told: Told) -> Result<(), Refused> {
        log::info!("told {told:?}");
        self.0.act(&mut lock(&self.0.cast), told)
    }

    fn playback(&self) -> Playback {
        said(&self.0.session.get(), self.0.clock.now())
    }

    fn volume(&self) -> Volume {
        lock(&self.0.cast).volume
    }

    fn heard(&self, heard: Heard) {
        match heard {
            // What it's told to do, `told` says; what it's asked comes all
            // the time.
            Heard::Message(_) => {}
            Heard::Launched(app) => log::info!("launched the media receiver, {}", app.session),
            Heard::Closed => log::info!("the media receiver closed"),
            Heard::Connected { id, at } => {
                log::info!("{at} connected");
                self.0.connections(|connected| connected.push((id, at)));
            }
            Heard::Gone { id } => {
                self.0
                    .connections(|connected| connected.retain(|(it, _)| *it != id));
            }
        }
    }

    /// Each answer comes as late as the network says, by its clock.
    fn deliver(&self) {
        let late = self.0.network.late().pick(&mut lock(&self.0.random));
        self.0.clock.sleep_until(self.0.clock.now() + late);
    }
}

/// What it does at `now`, as `session` shows it. How long it lasts is as
/// its player finds.
fn said(session: &Session, now: Instant) -> Playback {
    let playback = session.playback.as_ref();
    let told = match session.playing().map(|item| item.position) {
        Some(Start::Seconds(seconds)) => seconds,
        _ => 0.0,
    };
    let state = match playback {
        _ if session.playing().is_none() => PlayerState::Idle(None),
        Some(playback) if playback.failed.is_some() => PlayerState::Idle(Some(IdleReason::Error)),
        Some(playback) if playback.ended(now) => PlayerState::Idle(Some(IdleReason::Finished)),
        _ if session.rate == 0.0 => PlayerState::Paused,
        Some(playback) if !playback.playhead.waiting => PlayerState::Playing,
        _ => PlayerState::Buffering,
    };
    Playback {
        state,
        position: playback.map_or(told, |playback| playback.position(now)),
        duration: playback.and_then(|playback| playback.duration),
    }
}

/// What a sender said of `media`, its tracks `active` shown, at `volume`.
fn given(media: &Media, active: &[u32], volume: Volume) -> Given {
    let song = media.song.clone().unwrap_or_default();
    let segments = media.hls_segments.map(|segments| match segments {
        HlsSegments::Ts => "MPEG-TS",
        HlsSegments::Fmp4 => "fMP4",
    });
    let kind = [Some(media.content_type.as_str()), segments]
        .into_iter()
        .flatten()
        .filter(|said| !said.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let (volume, muted) = loudness(volume);
    Given {
        kind: (!kind.is_empty()).then_some(kind),
        title: media.title.clone(),
        artist: song.artist,
        album: song.album,
        cover: media.cover.as_ref().map(|cover| cover.url.clone()),
        subtitles: subtitles(&media.text_tracks, active),
        volume,
        muted,
        stream: Some(loudness(FULL)),
    }
}

/// The text tracks a sender gave, as they're said: each where it is, and
/// whether it's shown.
fn subtitles(tracks: &[TextTrack], active: &[u32]) -> Option<String> {
    let said: Vec<String> = tracks
        .iter()
        .map(|track| match active.contains(&track.id) {
            true => track.url.clone(),
            false => format!("{}, off", track.url),
        })
        .collect();
    (!said.is_empty()).then(|| said.join("; "))
}

/// A volume of 0 to 1 as one of 0 to 100, and whether it's muted.
fn loudness(volume: Volume) -> (u32, bool) {
    ((volume.level * 100.0).round() as u32, volume.muted)
}

#[cfg(test)]
#[path = "tests/chromecast.rs"]
mod tests;
