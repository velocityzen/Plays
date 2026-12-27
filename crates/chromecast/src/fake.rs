//! A Cast device for tests, which runs in the same process.
//!
//! It plays nothing, but records each message. A test can also end a cast in
//! all the ways that a real device does.

use std::net::{Ipv4Addr, SocketAddr};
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
    Certificate, Config, Heard, Identity, Loaded, Owner, Playback, Receiver, Refused, Told,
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
}

/// Its state, which those waiting on it look at again as it changes.
struct Pretend(Watched<State>);

impl Owner for Pretend {
    fn told(&self, told: Told) -> Result<(), Refused> {
        self.0.lock().told(told)
    }

    fn playback(&self) -> Playback {
        let state = self.0.lock();
        let (now, position) =
            state
                .playing
                .as_ref()
                .map_or((PlayerState::Idle(None), 0.0), |playing| {
                    let now = PlayerState::named(playing.state, playing.idle_reason);
                    (now, playing.position)
                });
        Playback {
            state: now,
            position,
            duration: None,
        }
    }

    fn volume(&self) -> Volume {
        let state = self.0.lock();
        Volume {
            level: state.volume as f32,
            muted: state.muted,
        }
    }

    fn heard(&self, heard: Heard) {
        let mut state = self.0.lock();
        match heard {
            Heard::Message(message) => {
                if message.namespace == HEARTBEAT
                    && kind(&message.payload) == "PONG"
                    && !state.silent
                {
                    state.pongs += 1;
                }
                state.received.push(message);
            }
            Heard::Launched(app) => state.app = Some(app),
            Heard::Closed => state.app = None,
            Heard::Gone { .. } => state.ended += 1,
            Heard::Connected { .. } => {}
        }
    }

    fn queues(&self) -> bool {
        !self.0.lock().refuse_queue
    }

    fn answers(&self) -> bool {
        !self.0.lock().silent
    }

    fn starting(&self) -> bool {
        let mut state = self.0.lock();
        let starting = state.starting > 0;
        state.starting = state.starting.saturating_sub(1);
        starting
    }
}

/// A Cast device for tests.
///
/// The device stops when this value is dropped.
pub struct FakeDevice {
    kind: Kind,
    pretend: Arc<Pretend>,
    receiver: Receiver,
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
        let pretend = Arc::new(Pretend(Watched::new(State {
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
        })));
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
        let owner = Arc::clone(&pretend);
        let receiver = Receiver::start(config, owner).expect("a port for the fake");
        Self {
            kind,
            pretend,
            receiver,
        }
    }

    /// Returns the device as a [`Browser`](crate::Browser) finds it.
    ///
    /// # Panics
    ///
    /// Panics if the device cannot describe itself.
    pub fn device(&self) -> Device {
        let service = self.receiver.service(self.kind.name());
        let record = Record {
            instance: service.instance,
            addresses: vec![self.receiver.address().ip()],
            port: service.port,
            txt: service.txt.into_iter().collect(),
        };
        Device::from_record(&record).expect("the fake is a device")
    }

    /// Locks the state and returns it.
    ///
    /// When the lock is released, each thread that waits in
    /// [`wait_for`](Self::wait_for) looks at the state again.
    pub fn state(&self) -> Changing<'_, State> {
        self.pretend.0.lock()
    }

    /// Waits until `done` returns `true` for the state.
    ///
    /// There is no time limit. The result is always `true`, so a test can pass
    /// it to `assert!`.
    pub fn wait_for(&self, done: impl Fn(&State) -> bool) -> bool {
        drop(self.pretend.0.wait_until(done));
        true
    }

    /// Ends the current media. The senders know about it when this function
    /// returns.
    pub fn finish(&self) {
        self.receiver.change_and_tell(|| self.state().finish());
    }

    /// Ends the current media and starts the queued media. The senders know
    /// about it when this function returns.
    ///
    /// # Panics
    ///
    /// Panics if no media is queued.
    pub fn go_on(&self) {
        let went_on = self.receiver.go_on_and_tell(false);
        assert!(went_on, "something to go on to");
    }

    /// Does the same as [`go_on`](Self::go_on), but starts the queued media in
    /// a new media session.
    ///
    /// # Panics
    ///
    /// Panics if no media is queued.
    pub fn go_on_anew(&self) {
        let went_on = self.receiver.go_on_and_tell(true);
        assert!(went_on, "something to go on to");
    }

    /// Imitates another sender that plays something else in the same
    /// application.
    pub fn replace(&self) {
        self.receiver
            .load(json!({"contentId": "http://192.0.2.9/other.mp4", "duration": 30.0}));
    }

    /// Closes the application, as the home button of the remote control does.
    /// The application sends a `CLOSE` message.
    pub fn close_app(&self) {
        self.receiver.close_app(true);
        self.receiver.told();
    }

    /// Imitates another sender that starts a different application. Only the
    /// status of the device shows this.
    pub fn launch_another_app(&self) {
        self.receiver.close_app(false);
        let mut status = self.receiver.status();
        status["status"]["applications"] = json!([{
            "appId": "233637DE",
            "displayName": "Another App",
            "sessionId": "another-session",
            "transportId": "another-transport",
        }]);
        self.receiver.say(PLATFORM, RECEIVER, &status);
    }

    /// Sends `payload` from the application in this `namespace`.
    pub fn say(&self, namespace: &str, payload: &Value) {
        let transport = self.state().app.as_ref().map(|app| app.transport.clone());
        if let Some(transport) = transport {
            self.receiver.say(&transport, namespace, payload);
        }
    }

    /// Removes the device from the network. All connections and the listener
    /// are closed when this function returns.
    pub fn go_away(&self) {
        self.receiver.stop();
    }
}

#[cfg(test)]
#[path = "tests/fake.rs"]
mod tests;
