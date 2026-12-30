//! Casts music to the outputs of Roon Servers.
//!
//! This adapts the `roon` crate. A server appears as a device until the user
//! enables Plays in Roon. When the user selects the server, Plays asks for
//! access, and the user must enable Plays in the settings of Roon. After that,
//! each zone of the server appears as a device instead. A zone is one output,
//! or a group of outputs.
//!
//! A server downloads and decodes each song itself, so it gets the original
//! file. If it refuses the file, it gets a WAV. A server accepts only sound
//! with a known length. It also plays a song as soon as it gets it, so a song
//! that starts paused is sent only when the user resumes it.
//!
//! An output has only one volume, so the volume of the block scales it. It
//! never goes above the volume limit in Roon.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use ::roon::{
    Browser, Client, ClientEvent, Clock, Event, Extension, Found, Media, Output, Scale, Server,
    Standing, State as TrackState, Track, Zone,
};
use futures::executor::block_on;
use network::Devices;
use network::events::Receiver;
use parking_lot::Mutex;
use stream_server::{AudioCodec, Container, Profile};

use super::listed::Bell;
use super::loudness::Loudness;
use super::roon_servers::RoonServers;
use super::session::{Core, Remote};
use super::spawner::Spawner;
use super::target::{
    Device, Error, Load, Protocol, Session, Shows, State, Status, Subtitles, Target,
};
use crate::hooks::changed;
use crate::time::Seconds;

/// How long a server picked is waited for, to ask it to let Plays in.
const ASKED_WITHIN: Duration = Duration::from_secs(5);

/// Plays as Roon lists it, in its Settings, Extensions.
fn extension() -> Extension {
    Extension {
        id: "com.2dubs.plays".into(),
        name: "Plays".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        publisher: "Plays".into(),
    }
}

/// Every song goes as the file it is, bit for bit, as the server decodes
/// it itself. One it refuses goes as a WAV.
fn profile() -> Profile {
    Profile {
        sends_as_is: true,
        files: Vec::new(),
        hls: None,
        sound_stream: vec![Container::Wav],
        audio: vec![AudioCodec::Pcm],
        max_channels: 8,
        ..Profile::default()
    }
}

/// The servers found, and those connected to, by their ids: those Plays is
/// enabled in, and those asked to let it in.
#[derive(Default)]
struct Near {
    found: Devices<Server>,
    connected: HashMap<String, Connected>,
}

/// A client of a server, and how it stands with it by now.
#[derive(Clone)]
struct Connected {
    client: Client,
    standing: Arc<Mutex<Standing>>,
}

impl Connected {
    /// Its zones, where Plays is enabled.
    fn zones(&self) -> Vec<Zone> {
        match &*self.standing.lock() {
            Standing::Enabled(zones) => zones.clone(),
            Standing::Away | Standing::Asking => Vec::new(),
        }
    }

    fn is_away(&self) -> bool {
        matches!(*self.standing.lock(), Standing::Away)
    }

    fn is_enabled(&self) -> bool {
        matches!(*self.standing.lock(), Standing::Enabled(_))
    }
}

/// What Plays has to do with the servers near.
struct Clients {
    near: Mutex<Near>,
    servers: Arc<RoonServers>,
    clock: Clock,
    /// Rung as what they offer changes.
    bell: Bell,
}

impl Clients {
    fn new(servers: Arc<RoonServers>, clock: Clock, bell: Bell) -> Self {
        Self {
            near: Mutex::default(),
            servers,
            clock,
            bell,
        }
    }

    /// Connect to `server`, unless it's connected to where it is.
    fn connect(&self, server: &Server) -> Result<Client, Error> {
        // Read first, as the keychain may ask the user.
        let token = self.servers.token(&server.id);
        let mut near = self.near.lock();
        if let Some(Connected { client, .. }) = near.connected.get(&server.id)
            && client.server().address == server.address
        {
            return Ok(client.clone());
        }
        let (client, events) =
            Client::start_with_clock(server.clone(), extension(), token, self.clock.clone())
                .map_err(|err| Error::Failed(err.to_string()))?;
        let standing = Arc::new(Mutex::new(Standing::Away));
        self.follow(server, events, &standing)
            .map_err(|err| Error::Failed(err.to_string()))?;
        let connected = Connected {
            client: client.clone(),
            standing,
        };
        let before = near.connected.insert(server.id.clone(), connected);
        drop(near);
        let_go(before);
        Ok(client)
    }

    /// Keep `standing` as `events` say of `server`, and its token, till its
    /// client is let go of. The keychain may ask the user as that's kept, so
    /// it's done on a thread of its own.
    fn follow(
        &self,
        server: &Server,
        mut events: Receiver<ClientEvent>,
        standing: &Arc<Mutex<Standing>>,
    ) -> io::Result<()> {
        let (id, name) = (server.id.clone(), server.name.clone());
        let (servers, standing) = (Arc::clone(&self.servers), Arc::clone(standing));
        let bell = self.bell.clone();
        thread::Builder::new()
            .name("roon server".into())
            .spawn(move || {
                while let Some(event) = block_on(events.recv()) {
                    match event {
                        ClientEvent::Token(token) => servers.keep(&id, &name, &token),
                        ClientEvent::Standing(now) => {
                            *standing.lock() = now;
                            bell.ring();
                        }
                    }
                    changed();
                }
            })
            .map(drop)
    }

    /// Take a server as found, changed or gone.
    fn take(&self, found: Found) {
        self.near.lock().found.take(found.clone());
        match found {
            Found::Added(server) | Found::Changed(server) => {
                if self.servers.knows(&server.id)
                    && let Err(err) = self.connect(&server)
                {
                    log::warn!("roon: can't connect to {}: {err}", server.name);
                }
            }
            Found::Removed(server) => {
                // One that only didn't answer a search is there still.
                let mut near = self.near.lock();
                let gone = (near.connected.get(&server.id)).is_some_and(Connected::is_away);
                let gone = gone.then(|| near.connected.remove(&server.id)).flatten();
                drop(near);
                let_go(gone);
            }
        }
        // Not before it's connected to: one that lets Plays in would be
        // offered by itself for a moment, and then as its zones.
        self.bell.ring();
    }

    /// The clients of the servers that aren't forgotten; the others are let
    /// go of.
    fn known(&self) -> Vec<Connected> {
        let mut near = self.near.lock();
        let forgotten: Vec<Connected> = (near.connected)
            .extract_if(|id, connected| connected.is_enabled() && !self.servers.knows(id))
            .map(|(_, connected)| connected)
            .collect();
        let known = near.connected.values().cloned().collect();
        drop(near);
        let_go(forgotten);
        known
    }
}

/// Let go of `clients` away from the windows, as each waits for its thread
/// to end.
fn let_go(clients: impl IntoIterator<Item = Connected>) {
    let clients: Vec<Connected> = clients.into_iter().collect();
    if clients.is_empty() {
        return;
    }
    let spawned = Spawner::Threads.spawn("cast", "roon", move || drop(clients));
    if let Err(err) = spawned {
        log::warn!("roon: no thread to disconnect on: {err}");
    }
}

/// Finds Roon Servers, and connects to their outputs.
pub struct RoonTarget {
    /// Looking for servers until dropped.
    _browser: Browser,
    clients: Arc<Clients>,
}

impl RoonTarget {
    /// Starts to look for servers on all networks of this computer.
    ///
    /// Plays connects to the servers in `servers` as soon as they are found,
    /// with their stored tokens. `bell` rings each time that the servers or
    /// their zones change.
    pub fn start(servers: Arc<RoonServers>, bell: Bell) -> ::roon::Result<Self> {
        let (browser, found) = Browser::start()?;
        let clients = Clients::new(servers, Clock::system(), bell);
        Self::with(browser, found, clients)
    }

    fn with(
        browser: Browser,
        mut found: Receiver<Found>,
        clients: Clients,
    ) -> ::roon::Result<Self> {
        let clients = Arc::new(clients);
        let connecting = Arc::clone(&clients);
        // The keychain may ask the user for a server's token, so that's
        // done apart, as each is found, until the browser goes.
        thread::Builder::new()
            .name("roon servers".into())
            .spawn(move || {
                while let Some(found) = block_on(found.recv()) {
                    connecting.take(found);
                    changed();
                }
            })?;
        Ok(Self {
            _browser: browser,
            clients,
        })
    }

    /// Have the server `id` ask the user to enable Plays, which can't play
    /// there yet.
    fn ask_to_enable(&self, id: &str) -> Error {
        let Some(server) = self.clients.near.lock().found.get(id).cloned() else {
            return Error::Gone;
        };
        let asked = (self.clients.connect(&server)).and_then(|client| {
            client
                .wait_until_connected(ASKED_WITHIN)
                .map_err(|err| match err {
                    ::roon::Error::Unreachable => Error::Gone,
                    err => Error::Failed(err.to_string()),
                })
        });
        match asked {
            Ok(()) => Error::NotEnabled,
            Err(err) => err,
        }
    }
}

impl Target for RoonTarget {
    fn kind(&self) -> Protocol {
        Protocol::Roon
    }

    fn devices(&self) -> Vec<Device> {
        let device = |id: String, name: String, server: &Server| Device {
            kind: Protocol::Roon,
            id,
            name,
            shows: Shows::Music,
            address: server.address,
        };
        let clients = self.clients.known();
        // One that Plays isn't enabled in, to be asked. One that's away and
        // let it in before is offered as its zones once it's back.
        let is_to_be_asked = |server: &&Server| {
            let of = |connected: &&Connected| connected.client.server().id == server.id;
            match clients.iter().find(of) {
                None => true,
                Some(connected) if connected.is_away() => !self.clients.servers.knows(&server.id),
                Some(connected) => !connected.is_enabled(),
            }
        };
        let mut devices: Vec<Device> = (self.clients.near.lock().found.iter())
            .filter(is_to_be_asked)
            .map(|server| device(server.id.clone(), server.name.clone(), server))
            .collect();
        for connected in &clients {
            let zones = connected.zones().into_iter();
            let server = connected.client.server();
            devices.extend(zones.map(|zone| device(zone.id, zone.name, server)));
        }
        devices
    }

    fn connect(&self, device: &Device) -> Result<Box<dyn Session>, Error> {
        let mut clients = self.clients.known().into_iter();
        let has_it = |zone: &Zone| zone.id == device.id;
        let Some(connected) = clients.find(|connected| connected.zones().iter().any(has_it)) else {
            return Err(self.ask_to_enable(&device.id));
        };
        let session = connected
            .client
            .start_session(&device.id)
            .map_err(|err| match err {
                ::roon::Error::Unreachable => Error::Gone,
                err => Error::Failed(err.to_string()),
            })?;
        Ok(Box::new(RoonSession {
            core: Core::new(session),
            song: None,
            given: Given::Yet { from: 0.0 },
            next: None,
            went_on: false,
            refused: false,
            block: 1.0,
            loudness: HashMap::new(),
        }))
    }
}

impl Remote for ::roon::Session {
    type Error = ::roon::Error;

    fn ended(event: &Event) -> Option<Error> {
        match event {
            Event::Ended(::roon::Ended::Gone) => Some(Error::Gone),
            Event::Ended(::roon::Ended::Stopped) => Some(Error::Stopped),
            Event::Status(_) => None,
        }
    }

    fn failed(err: ::roon::Error) -> Option<Error> {
        match err {
            ::roon::Error::Ended => None,
            err => Some(Error::Failed(err.to_string())),
        }
    }

    fn end(self) {
        self.stop();
    }
}

/// A song for a server to play.
#[derive(Clone)]
struct Song {
    media: Media,
    /// How long it is, in seconds.
    duration: Option<f64>,
    /// The file as it is, not a WAV made of it.
    file: bool,
}

impl Song {
    fn of(load: &Load) -> Self {
        Self {
            media: Media {
                url: load.url.clone(),
                title: load.tags.title.clone().unwrap_or_default(),
                artist: load.tags.artist_or_album_artist().map(str::to_owned),
                album: load.tags.album.clone(),
                cover: load.cover.as_ref().map(|cover| cover.url.clone()),
            },
            duration: load.duration,
            file: load.file,
        }
    }
}

/// Whether the server has the song.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Given {
    /// Not yet: it waits here, paused, to be played from there.
    Yet { from: f64 },
    /// It does, to play.
    ToPlay,
    /// It does, and is to pause it once it plays, as it can't before.
    ToPause,
}

/// What the server is to go on to.
struct Next {
    song: Song,
    /// Once it has it: it's given it once it plays what's before, as that
    /// is given in place of all it had.
    track: Option<Track>,
}

struct RoonSession {
    core: Core<::roon::Session>,
    song: Option<Song>,
    given: Given,
    next: Option<Next>,
    /// Whether it went on to what was next, not yet said.
    went_on: bool,
    /// Whether it refused the song as the file it is, and is yet to be
    /// given it as a WAV.
    refused: bool,
    /// The block's volume.
    block: f32,
    /// Each output's volume, by its id, as the block's scales it.
    loudness: HashMap<String, Loudness>,
}

impl RoonSession {
    /// Take in what the server said since last asked: whether it went on
    /// to what's next, and each output's volume. Where it is with the song
    /// now, if it was given one.
    fn hear(&mut self) -> Option<::roon::Status> {
        while self.core.heard().is_some() {}
        let remote = self.core.remote().ok()?;
        let status = remote.status();
        for (output, scale) in turned(remote.outputs()) {
            let (level, muted) = (scale.level(), output.volume.is_some_and(|v| v.muted));
            match self.loudness.entry(output.id.clone()) {
                Entry::Occupied(mut kept) => kept.get_mut().heard(level, muted),
                Entry::Vacant(new) => {
                    new.insert(Loudness::new(level, muted, self.block));
                }
            }
        }
        let track = status.map(|status| status.track);
        let plays = |next: &mut Next| next.track.is_some() && next.track == track;
        if let Some(next) = self.next.take_if(plays) {
            self.song = Some(next.song);
            self.given = Given::ToPlay;
            self.went_on = true;
        }
        status
    }

    /// Have the server play the song from `from`, in place of all it had.
    fn give(&mut self, from: f64) -> Result<(), Error> {
        let Some(song) = self.song.clone() else {
            return Ok(());
        };
        self.core.tell(|session| session.play(&song.media, from))?;
        self.given = Given::ToPlay;
        if let Some(next) = &mut self.next {
            next.track = None;
        }
        Ok(())
    }

    /// Give the server what's next, if it hasn't that.
    fn give_next(&mut self) -> Result<(), Error> {
        let Some(next) = self.next.as_mut().filter(|next| next.track.is_none()) else {
            return Ok(());
        };
        let media = &next.song.media;
        next.track = self.core.tell(|session| session.set_next(Some(media)))?;
        Ok(())
    }

    /// Why the song it refused, `from` seconds in, isn't played: as the
    /// file it is, it's to be given it as a WAV.
    fn refuse(&mut self, from: f64) -> Error {
        self.refused = self.song.as_ref().is_some_and(|song| song.file);
        if !self.refused {
            return Error::Unplayable;
        }
        log::info!("roon: it can't play the file as it is: a WAV of it instead");
        Error::FileRefused {
            from,
            playing: self.given != Given::ToPause,
        }
    }

    fn mute(&mut self, muted: bool) -> Result<(), Error> {
        for output in self.core.remote()?.outputs().to_vec() {
            if let Some(loudness) = self.loudness.get_mut(&output.id)
                && loudness.mute(muted)
            {
                (self.core).tell(|session| session.set_muted(&output.id, muted))?;
            }
        }
        Ok(())
    }
}

/// The `outputs` whose volume Roon can set, each with where it is.
fn turned(outputs: &[Output]) -> impl Iterator<Item = (&Output, Scale)> {
    (outputs.iter()).filter_map(|output| Some((output, output.volume?.scale?)))
}

impl Session for RoonSession {
    fn profile(&self) -> Profile {
        Profile {
            sends_as_is: !self.refused,
            ..profile()
        }
    }

    fn shows_cover(&self) -> bool {
        true
    }

    fn load(&mut self, load: &Load) -> Result<(), Error> {
        self.block = load.volume;
        self.hear();
        // Only ever muted by it, as the volume is left as it is.
        if load.muted {
            self.mute(true)?;
        }
        self.song = Some(Song::of(load));
        // The next one goes as the file it is again.
        self.refused = false;
        if load.autoplay {
            self.give(load.start)?;
        } else {
            // What it played before, if anything.
            self.core.tell(|session| session.pause())?;
            self.given = Given::Yet { from: load.start };
        }
        // Where it went on just before, that's over too.
        self.went_on = false;
        Ok(())
    }

    fn play(&mut self) -> Result<(), Error> {
        let status = self.hear();
        if let Given::Yet { from } = self.given {
            return self.give(from);
        }
        self.given = Given::ToPlay;
        match status.map(|status| status.state) {
            Some(TrackState::Ended) => self.give(0.0),
            Some(TrackState::Paused) => self.core.tell(|session| session.resume()).map(drop),
            _ => Ok(()),
        }
    }

    fn pause(&mut self) -> Result<(), Error> {
        let status = self.hear();
        if self.given == Given::ToPlay
            && status.is_some_and(|status| status.state == TrackState::Loading)
        {
            self.given = Given::ToPause;
        }
        self.core.tell(|session| session.pause()).map(drop)
    }

    fn seek(&mut self, Seconds(time): Seconds) -> Result<(), Error> {
        let status = self.hear();
        let given = self.given;
        match status.map(|status| status.state) {
            _ if matches!(given, Given::Yet { .. }) => self.given = Given::Yet { from: time },
            Some(TrackState::Playing | TrackState::Paused)
                if self.core.tell(|session| session.seek(time))? => {}
            Some(TrackState::Loading) => {
                self.give(time)?;
                self.given = given;
            }
            // Played to the end: it's given it again to play it from there.
            _ => self.given = Given::Yet { from: time },
        }
        Ok(())
    }

    fn set_volume(&mut self, volume: f32, muted: bool) -> Result<(), Error> {
        self.hear();
        self.mute(muted)?;
        self.block = volume;
        let outputs = self.core.remote()?.outputs().to_vec();
        for (output, scale) in turned(&outputs) {
            let to = |level: f32| Scale {
                value: scale.value_at(level),
                ..scale
            };
            if let Some(loudness) = self.loudness.get_mut(&output.id)
                && let Some(level) = loudness.set(volume, |level| to(level).level())
            {
                let value = to(level).value;
                (self.core).tell(|session| session.set_volume(&output.id, value))?;
            }
        }
        Ok(())
    }

    /// It's given no video to show them with.
    fn set_subtitles(&mut self, _subtitles: Option<&Subtitles>) -> Result<(), Error> {
        Ok(())
    }

    fn takes_next(&self) -> bool {
        true
    }

    fn set_next(&mut self, next: Option<&Load>) -> Result<(), Error> {
        self.hear();
        let next = next.map(|load| Next {
            song: Song::of(load),
            track: None,
        });
        let before = std::mem::replace(&mut self.next, next);
        if before.is_some_and(|before| before.track.is_some()) {
            self.core.tell(|session| session.set_next(None))?;
        }
        Ok(())
    }

    fn take_went_on(&mut self) -> bool {
        self.hear();
        std::mem::take(&mut self.went_on)
    }

    fn stop(&mut self) -> Result<(), Error> {
        self.core.stop();
        Ok(())
    }

    fn status(&mut self) -> Result<Status, Error> {
        let status = self.hear();
        if let Some(over) = self.core.over() {
            return Err(over);
        }
        let duration = self.song.as_ref().and_then(|song| song.duration);
        let paused = |from: f64| Status {
            state: State::Paused,
            position: Seconds(from),
            at: None,
            duration: duration.map(Seconds),
            loaded: None,
            speed: 1.0,
        };
        let status = match (self.given, status) {
            (Given::Yet { from }, _) => return Ok(paused(from)),
            (_, None) => return Ok(paused(0.0)),
            (_, Some(status)) => status,
        };
        if status.state == TrackState::Playing {
            if self.given == Given::ToPause {
                self.core.tell(|session| session.pause())?;
                self.given = Given::ToPlay;
            }
            self.give_next()?;
        }
        let duration = status.length.or(duration);
        let state = match status.state {
            TrackState::Failed => return Err(self.refuse(status.position)),
            TrackState::Playing if status.at.is_some() => State::Playing,
            // Getting going, or yet to say from where.
            TrackState::Loading | TrackState::Playing => State::Buffering,
            TrackState::Paused => State::Paused,
            TrackState::Ended => State::Ended,
        };
        Ok(Status {
            state,
            position: Seconds(status.position),
            at: status.at,
            duration: duration.map(Seconds),
            loaded: None,
            speed: 1.0,
        })
    }
}

#[cfg(test)]
#[path = "tests/roon_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/roon.rs"]
mod tests;
