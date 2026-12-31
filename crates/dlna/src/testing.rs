//! What the receiver's tests share: a receiver's state with an owner that keeps what it's told and
//! heard, and says what the test has it say.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use network::clock::Clock;
use network::sync::{Changing, Watched};

use crate::media::TransportState;
use crate::receiver::{Config, Core, Heard, Keeper, Owner, Playback, Receiver, Told};
use crate::soap::Fault;

pub(crate) struct Notes {
    pub name: String,
    pub told: Vec<Told>,
    pub heard: Vec<Heard>,
    pub playback: Playback,
    /// What it refuses to be told, with.
    pub refuses: Option<Fault>,
}

/// The receiver's state, as a test holds it.
pub(crate) struct Kept(pub Watched<Core<Notes>>);

impl Default for Kept {
    fn default() -> Self {
        Self(Watched::new(Core::new(Notes {
            name: "Den & <Loft>".into(),
            told: Vec::new(),
            heard: Vec::new(),
            playback: Playback {
                url: String::new(),
                metadata: String::new(),
                track: None,
                next_url: String::new(),
                next_metadata: String::new(),
                state: TransportState::NoMedia,
                failed: false,
                position: 0.0,
                duration: 0.0,
                volume: 40,
                muted: false,
            },
            refuses: None,
        })))
    }
}

impl Keeper for Kept {
    type Owner = Notes;

    fn with<T>(&self, act: impl FnOnce(&mut Core<Notes>) -> T) -> T {
        act(&mut self.0.lock())
    }
}

impl Owner for Notes {
    fn told(&mut self, told: Told) -> Result<(), Fault> {
        self.told.push(told);
        self.refuses.map_or(Ok(()), Err)
    }

    fn name(&self) -> String {
        self.name.clone()
    }

    fn playback(&self) -> Playback {
        self.playback.clone()
    }

    fn sink(&self) -> String {
        "http-get:*:video/mp4:DLNA.ORG_PN=AVC_MP4_HP_HD_AAC\\,X,http-get:*:audio/mpeg:*".into()
    }

    fn heard(&mut self, heard: Heard) {
        self.heard.push(heard);
    }
}

impl Kept {
    /// The state, locked.
    pub(crate) fn core(&self) -> Changing<'_, Core<Notes>> {
        self.0.lock()
    }
}

/// A receiver with the state `kept`, on this computer.
pub(crate) fn started(kept: &Arc<Kept>) -> Receiver<Kept> {
    started_by(kept, Clock::system())
}

/// As `started`, timed by `clock`.
pub(crate) fn started_by(kept: &Arc<Kept>, clock: Clock) -> Receiver<Kept> {
    started_at(kept, Ipv4Addr::LOCALHOST.into(), clock)
}

/// As `started_by`, at `ip`.
pub(crate) fn started_at<K: Keeper>(kept: &Arc<K>, ip: IpAddr, clock: Clock) -> Receiver<K> {
    let config = Config {
        udn: "uuid:00000000-0000-1000-8000-0000000000b2".into(),
        manufacturer: "Plays".into(),
        model: "Test TV".into(),
        evented: true,
        address: SocketAddr::new(ip, 0),
        clock,
    };
    Receiver::start(config, Arc::clone(kept)).unwrap()
}
