//! A pretend Cast device on this computer, for tests: a receiver whose
//! owner plays nothing, but keeps every message, and ends a cast the ways
//! a device does.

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A Chromecast in a TV.
    Tv,
    /// A speaker, which plays sound only.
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

/// What it's playing.
#[derive(Clone, Debug)]
pub struct Playing {
    pub media_session: u64,
    /// The media as LOAD gave it.
    pub media: Value,
    /// `PLAYING`, `PAUSED` or `IDLE`.
    pub state: &'static str,
    pub idle_reason: Option<&'static str>,
    pub position: f64,
    pub active_tracks: Vec<u32>,
    pub style: Option<Value>,
    /// Its own volume, apart from the device's.
    pub volume: f64,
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

/// What the fake has been sent and is doing.
pub struct State {
    pub received: Vec<Received>,
    pub app: Option<App>,
    pub volume: f64,
    pub muted: bool,
    pub playing: Option<Playing>,
    /// Whether it says no to LOAD.
    pub refuse_load: bool,
    /// Whether it says no to what's to play next.
    pub refuse_queue: bool,
    /// Whether it answers nothing, as a device that has hung.
    pub silent: bool,
    /// How many statuses it gives once launching before the app is up,
    /// its transport not yet in them, as a device starting it does.
    pub starting: u32,
    /// PONGs it had from senders.
    pub pongs: usize,
    /// How many connections it had have ended.
    pub ended: usize,
}

impl State {
    /// The messages it was sent of this kind.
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

pub struct FakeDevice {
    kind: Kind,
    pretend: Arc<Pretend>,
    receiver: Receiver,
}

impl FakeDevice {
    /// One known by the certificate it shows, as it proves nothing more.
    pub fn start(kind: Kind) -> Self {
        Self::with(kind, None)
    }

    /// One that proves which it is, with the same identity whenever one is
    /// started, and shows a certificate that's new each time.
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

    /// The device as a browser finds it.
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

    /// Its state, locked: those waiting on it look at it again once it's
    /// let go of.
    pub fn state(&self) -> Changing<'_, State> {
        self.pretend.0.lock()
    }

    /// Wait for `done` to be true of its state, however long that takes:
    /// true once it is, for a test to assert.
    pub fn wait_for(&self, done: impl Fn(&State) -> bool) -> bool {
        drop(self.pretend.0.wait_until(done));
        true
    }

    /// What it plays comes to its end, which senders are told once this
    /// returns.
    pub fn finish(&self) {
        self.receiver.change_and_tell(|| self.state().finish());
    }

    /// What it plays comes to its end, and it goes on to what it was given
    /// to play next, which senders are told once this returns.
    pub fn go_on(&self) {
        let went_on = self.receiver.go_on_and_tell(false);
        assert!(went_on, "something to go on to");
    }

    /// As `go_on`, in a media session of its own.
    pub fn go_on_anew(&self) {
        let went_on = self.receiver.go_on_and_tell(true);
        assert!(went_on, "something to go on to");
    }

    /// Another sender plays something else in the app.
    pub fn replace(&self) {
        self.receiver
            .load(json!({"contentId": "http://192.0.2.9/other.mp4", "duration": 30.0}));
    }

    /// The app closes, as with the remote's home button, which the app's
    /// CLOSE says.
    pub fn close_app(&self) {
        self.receiver.close_app(true);
        self.receiver.told();
    }

    /// Another sender launches another app in its place, which only the
    /// platform's status says.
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

    /// Say `payload` from the app, whatever it is, as a device may.
    pub fn say(&self, namespace: &str, payload: &Value) {
        let transport = self.state().app.as_ref().map(|app| app.transport.clone());
        if let Some(transport) = transport {
            self.receiver.say(&transport, namespace, payload);
        }
    }

    /// Go off the network: every connection closed, and no more taken,
    /// its listener closed once this returns.
    pub fn go_away(&self) {
        self.receiver.stop();
    }
}

#[cfg(test)]
#[path = "tests/fake.rs"]
mod tests;
