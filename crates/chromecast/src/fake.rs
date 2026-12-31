//! A Cast device for tests, which runs in the same process.
//!
//! It plays nothing, but records each message. A test can also end a cast in
//! all the ways that a real device does.

use std::net::{Ipv4Addr, SocketAddr};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Instant;

use network::clock::Clock;
use network::sync::{Changing, Watched};
use serde_json::{Value, json};

use crate::device::{Capabilities, Device, Record};
use crate::media::{PlayerState, Volume};
use crate::proto::{HEARTBEAT, PLATFORM, RECEIVER, kind};
pub use crate::receiver::{App, Received};
use crate::receiver::{
    Certificate, Config, Core, Heard, Identity, Keeper, Loaded, Owner, Playback, Receiver, Refused,
    Told,
};

/// The kind of device to imitate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A Chromecast that is connected to a TV.
    Tv,
    /// A speaker, which plays only sound.
    Speaker,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Self::Tv => "fa4e0000000000000000000000000001",
            Self::Speaker => "fa4e0000000000000000000000000002",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Tv => "Fake TV",
            Self::Speaker => "Fake Speaker",
        }
    }

    fn model(self) -> &'static str {
        match self {
            Self::Tv => "Chromecast",
            Self::Speaker => "Google Nest Mini",
        }
    }

    fn capabilities(self) -> Capabilities {
        Capabilities(match self {
            Self::Tv => 463_365,
            Self::Speaker => 199_172,
        })
    }
}

/// The media that the device plays, and its state.
#[derive(Clone, Debug)]
pub struct Playing {
    /// The number of the media session. It changes with each load.
    pub media_session: u64,
    /// The media object from the `LOAD` message.
    pub media: Value,
    /// The player state: `PLAYING`, `PAUSED` or `IDLE`.
    pub state: &'static str,
    /// The reason that the player is idle, if it is.
    pub idle_reason: Option<&'static str>,
    /// The position in seconds.
    pub position: f64,
    /// The ids of the text tracks that are shown.
    pub active_tracks: Vec<u32>,
    /// The style of the text tracks, if a sender set one.
    pub style: Option<Value>,
    /// The volume of the media, which is separate from the volume of the
    /// device.
    pub volume: f64,
    /// Whether the media is muted.
    pub muted: bool,
}

impl Playing {
    fn of(loaded: Loaded) -> Self {
        Self {
            media_session: loaded.media_session,
            state: if loaded.autoplay { "PLAYING" } else { "PAUSED" },
            idle_reason: None,
            position: loaded.start,
            active_tracks: loaded.active_tracks,
            style: loaded.said.get("textTrackStyle").cloned(),
            media: loaded.said,
            volume: 1.0,
            muted: false,
        }
    }
}

/// The state of the device, and the messages that it received.
pub struct State {
    /// The messages that the device received, in order.
    pub received: Vec<Received>,
    /// The application that runs on the device.
    pub app: Option<App>,
    /// The volume of the device, from 0.0 to 1.0.
    pub volume: f64,
    /// Whether the device is muted.
    pub muted: bool,
    /// The media that the device plays.
    pub playing: Option<Playing>,
    /// Whether the device refuses to load media.
    pub refuse_load: bool,
    /// Whether the device refuses to queue the next media.
    pub refuse_queue: bool,
    /// Whether the device does not answer, like a device that hangs.
    pub silent: bool,
    /// The number of status messages that the device sends before a launched
    /// application is ready. Those messages do not contain the transport of
    /// the application.
    pub starting: u32,
    /// The number of `PONG` messages that the device received.
    pub pongs: usize,
    /// The number of connections that are closed.
    pub ended: usize,
}

impl State {
    /// Returns the messages with this `namespace` and this type.
    pub fn received(&self, namespace: &str, of: &str) -> Vec<&Received> {
        self.received
            .iter()
            .filter(|message| message.namespace == namespace && kind(&message.payload) == of)
            .collect()
    }

    /// What it plays comes to its end.
    fn finish(&mut self) {
        if let Some(playing) = &mut self.playing {
            playing.state = "IDLE";
            playing.idle_reason = Some("FINISHED");
            playing.position = playing.media["duration"].as_f64().unwrap_or(0.0);
        }
    }
}

impl Owner for State {
    fn told(&mut self, told: Told) -> Result<(), Refused> {
        match told {
            Told::Load(_) if self.refuse_load => return Err(Refused),
            Told::Load(loaded) => self.playing = Some(Playing::of(*loaded)),
            Told::Stop => self.playing = None,
            Told::Volume(volume) => {
                self.volume = volume.level.into();
                self.muted = volume.muted;
            }
            told => {
                let playing = self.playing.as_mut().ok_or(Refused)?;
                match told {
                    Told::Play => playing.state = "PLAYING",
                    Told::Pause => playing.state = "PAUSED",
                    Told::Seek(to) => playing.position = to,
                    Told::Tracks { active, style } => {
                        playing.active_tracks = active;
                        playing.style = style.or(playing.style.take());
                    }
                    Told::StreamVolume(volume) => {
                        playing.volume = volume.level.into();
                        playing.muted = volume.muted;
                    }
                    Told::Load(_) | Told::Stop | Told::Volume(_) => {}
                }
            }
        }
        Ok(())
    }

    fn playback(&self) -> Playback {
        let (state, position) =
            self.playing
                .as_ref()
                .map_or((PlayerState::Idle(None), 0.0), |playing| {
                    let state = PlayerState::named(playing.state, playing.idle_reason);
                    (state, playing.position)
                });
        Playback {
            state,
            position,
            duration: None,
        }
    }

    fn volume(&self) -> Volume {
        Volume {
            level: self.volume as f32,
            muted: self.muted,
        }
    }

    fn heard(&mut self, heard: Heard) {
        match heard {
            Heard::Message(message) => {
                if message.namespace == HEARTBEAT
                    && kind(&message.payload) == "PONG"
                    && !self.silent
                {
                    self.pongs += 1;
                }
                self.received.push(message);
            }
            Heard::Launched(app) => self.app = Some(app),
            Heard::Closed => self.app = None,
            Heard::Gone { .. } => self.ended += 1,
            Heard::Connected { .. } => {}
        }
    }

    fn queues(&self) -> bool {
        !self.refuse_queue
    }

    fn answers(&self) -> bool {
        !self.silent
    }

    fn is_starting(&mut self) -> bool {
        let starting = self.starting > 0;
        self.starting = self.starting.saturating_sub(1);
        starting
    }
}

/// The receiver's core, which those waiting on its state look at again as
/// it changes.
struct Kept(Watched<Core<State>>);

impl Keeper for Kept {
    type Owner = State;

    fn with<T>(&self, act: impl FnOnce(&mut Core<State>) -> T) -> T {
        act(&mut self.0.lock())
    }
}

/// The locked state of a [`FakeDevice`].
pub struct Locked<'a>(Changing<'a, Core<State>>);

impl Deref for Locked<'_> {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0.owner
    }
}

impl DerefMut for Locked<'_> {
    fn deref_mut(&mut self) -> &mut State {
        &mut self.0.owner
    }
}

/// A Cast device for tests.
///
/// The device stops when this value is dropped.
pub struct FakeDevice {
    device: Device,
    kept: Arc<Kept>,
    /// On the network, till it goes away.
    receiver: Option<Receiver>,
}

impl FakeDevice {
    /// Starts a device that has only a certificate, and does not prove an
    /// identity.
    pub fn start(kind: Kind) -> Self {
        Self::with(kind, None)
    }

    /// Starts a device that proves its identity.
    ///
    /// The identity is always the same. The certificate is new each time, as
    /// on a real device after some days.
    ///
    /// # Panics
    ///
    /// Panics if the device cannot start.
    pub fn proven(kind: Kind) -> Self {
        let identity = Identity::new(include_bytes!("tests/identity.pk8"));
        Self::with(kind, Some(identity.expect("an identity for the fake")))
    }

    fn with(kind: Kind, identity: Option<Identity>) -> Self {
        let kept = Arc::new(Kept(Watched::new(Core::new(State {
            received: Vec::new(),
            app: None,
            volume: 0.5,
            muted: false,
            playing: None,
            refuse_load: false,
            refuse_queue: false,
            silent: false,
            starting: 0,
            pongs: 0,
            ended: 0,
        }))));
        let config = Config {
            id: kind.id().to_owned(),
            model: kind.model().to_owned(),
            capabilities: kind.capabilities(),
            certificate: Certificate::new().expect("a certificate for the fake"),
            identity,
            address: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            // Never stepped, so no sender is pinged or given up on,
            // however long a test takes.
            clock: Clock::stepped(Instant::now()),
        };
        let receiver = Receiver::start(config, Arc::clone(&kept)).expect("a port for the fake");
        let service = receiver.service(kind.name());
        let record = Record {
            instance: service.instance,
            addresses: vec![receiver.address().ip()],
            port: service.port,
            txt: service.txt.into_iter().collect(),
        };
        Self {
            device: Device::from_record(&record).expect("the fake is a device"),
            kept,
            receiver: Some(receiver),
        }
    }

    /// Returns the device as a [`Browser`](crate::Browser) finds it.
    pub fn device(&self) -> Device {
        self.device.clone()
    }

    /// Locks the state and returns it.
    ///
    /// When the lock is released, each thread that waits in
    /// [`wait_for`](Self::wait_for) looks at the state again.
    pub fn state(&self) -> Locked<'_> {
        Locked(self.kept.0.lock())
    }

    /// Waits until `done` returns `true` for the state.
    ///
    /// There is no time limit. The result is always `true`, so a test can pass
    /// it to `assert!`.
    pub fn wait_for(&self, done: impl Fn(&State) -> bool) -> bool {
        drop(self.kept.0.wait_until(|core| done(&core.owner)));
        true
    }

    /// Ends the current media, and tells the senders.
    pub fn finish(&self) {
        self.kept.with(|core| {
            core.owner.finish();
            core.changed();
        });
    }

    /// Ends the current media and starts the queued media, and tells the
    /// senders.
    ///
    /// # Panics
    ///
    /// Panics if no media is queued.
    pub fn go_on(&self) {
        assert!(self.kept.with(Core::go_on), "something to go on to");
    }

    /// Does the same as [`go_on`](Self::go_on), but starts the queued media in
    /// a new media session.
    ///
    /// # Panics
    ///
    /// Panics if no media is queued.
    pub fn go_on_anew(&self) {
        assert!(self.kept.with(Core::go_on_anew), "something to go on to");
    }

    /// Imitates another sender that plays something else in the same
    /// application.
    pub fn replace(&self) {
        let other = json!({"contentId": "http://192.0.2.9/other.mp4", "duration": 30.0});
        self.kept.with(|core| core.load_media(other));
    }

    /// Closes the application, as the home button of the remote control does.
    /// The application sends a `CLOSE` message.
    pub fn close_app(&self) {
        self.kept.with(|core| core.close_app(true));
    }

    /// Imitates another sender that starts a different application. Only the
    /// status of the device shows this.
    pub fn launch_another_app(&self) {
        self.kept.with(|core| {
            core.close_app(false);
            let mut status = core.status();
            status["status"]["applications"] = json!([{
                "appId": "233637DE",
                "displayName": "Another App",
                "sessionId": "another-session",
                "transportId": "another-transport",
            }]);
            core.say_to_all(PLATFORM, RECEIVER, &status);
        });
    }

    /// Sends `payload` from the application in this `namespace`.
    pub fn say(&self, namespace: &str, payload: &Value) {
        self.kept.with(|core| {
            if let Some(app) = &core.owner.app {
                core.say_to_all(&app.transport, namespace, payload);
            }
        });
    }

    /// Removes the device from the network. All connections and the listener
    /// are closed when this function returns.
    pub fn go_away(&mut self) {
        self.receiver = None;
    }
}

#[cfg(test)]
#[path = "tests/fake.rs"]
mod tests;
