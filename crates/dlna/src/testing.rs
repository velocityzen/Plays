//! What the receiver's tests share: an owner that keeps what it's told and
//! heard, and says what the test has it say.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use network::clock::Clock;
use network::sync::Watched;

use crate::media::TransportState;
use crate::receiver::{Config, Heard, Owner, Playback, Receiver, Told};
use crate::soap::Fault;

pub(crate) struct Notes {
    pub told: Vec<Told>,
    pub heard: Vec<Heard>,
    pub playback: Playback,
    /// What it refuses to be told, with.
    pub refuses: Option<Fault>,
}

pub(crate) struct Owned(pub Watched<Notes>);

impl Default for Owned {
    fn default() -> Self {
        Self(Watched::new(Notes {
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
        }))
    }
}

impl Owner for Owned {
    fn told(&self, told: Told) -> Result<(), Fault> {
        let mut notes = self.0.lock();
        notes.told.push(told);
        notes.refuses.map_or(Ok(()), Err)
    }

    fn playback(&self) -> Playback {
        self.0.lock().playback.clone()
    }

    fn sink(&self) -> String {
        "http-get:*:video/mp4:DLNA.ORG_PN=AVC_MP4_HP_HD_AAC\\,X,http-get:*:audio/mpeg:*".into()
    }

    fn heard(&self, heard: Heard) {
        self.0.lock().heard.push(heard);
    }
}

impl Owned {
    /// A receiver of `owner`'s at `ip`, timed by `clock`.
    pub(crate) fn at(owner: &Arc<Self>, ip: IpAddr, clock: Clock) -> Receiver {
        let config = Config {
            udn: "uuid:00000000-0000-1000-8000-0000000000b2".into(),
            name: "Den & <Loft>".into(),
            manufacturer: "Plays".into(),
            model: "Test TV".into(),
            evented: true,
            address: SocketAddr::new(ip, 0),
            clock,
        };
        Receiver::start(config, Arc::clone(owner) as Arc<dyn Owner>).unwrap()
    }
}

/// A receiver of `owner`'s on this computer.
pub(crate) fn started(owner: &Arc<Owned>) -> Receiver {
    started_by(owner, Clock::system())
}

/// As `started`, timed by `clock`.
pub(crate) fn started_by(owner: &Arc<Owned>, clock: Clock) -> Receiver {
    Owned::at(owner, Ipv4Addr::LOCALHOST.into(), clock)
}
