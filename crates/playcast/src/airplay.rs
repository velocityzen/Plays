//! PlayCast as an AirPlay device: the receiver, announced over mDNS as the
//! device picked, telling the window what senders do, and keeping who
//! paired with it.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};

use airplay::receiver::{
    Config, Heard, Identity, Owner, Paired, Received, Receiver, Start, Told, queue_info,
};
use network::clock::Clock;
use network::mdns::Announced;
#[cfg(test)]
use network::mdns::Service;
use plist::Dictionary;

use crate::device::{Device, SignIn};
use crate::kept::{self, Folder, Settings};
use crate::session::{Session, Shown};

/// An AirPlay device, on the network till it's dropped.
pub struct AirPlay {
    receiver: Receiver,
    owner: Arc<Emulated>,
    announced: Option<Announced>,
}

impl AirPlay {
    /// Act as `settings` says, taking connections at `at`, as `identity`,
    /// which is kept in `folder` as senders pair. What senders do goes to
    /// `session`. Not announced till `announce`.
    pub fn start(
        settings: &Settings,
        identity: Identity,
        at: IpAddr,
        folder: Option<Folder>,
        session: Arc<Shown<Session>>,
    ) -> io::Result<Self> {
        let device = settings.device;
        let sign_in = settings.sign_in;
        let secret = match sign_in {
            SignIn::Password => settings.password.clone(),
            // A new PIN each time a sender pairs, as a TV shows.
            SignIn::Pin | SignIn::Open => String::new(),
        };
        let owner = Arc::new(Emulated {
            device,
            folder,
            identity: Mutex::new(identity.clone()),
            session,
        });
        let config = Config {
            kind: device.receiver(sign_in),
            address: at,
            identity,
            secret,
            clock: Clock::system(),
        };
        let receiver = Receiver::start(config, Arc::clone(&owner) as Arc<dyn Owner>)?;
        Ok(Self {
            receiver,
            owner,
            announced: None,
        })
    }

    /// Announce it over mDNS as `name`, in place of how it was.
    pub fn announce(&mut self, name: &str) -> airplay::Result<()> {
        self.announced = None;
        let device = self.owner.device;
        let announced = self
            .receiver
            .announce(name, device.model(), device.features())?;
        self.announced = Some(announced);
        Ok(())
    }

    /// Its records, as `announce` announces them as `name`.
    #[cfg(test)]
    pub fn services(&self, name: &str) -> Vec<Service> {
        let device = self.owner.device;
        self.receiver
            .services(name, device.model(), device.features())
    }

    /// Where it takes connections.
    pub fn address(&self) -> SocketAddr {
        self.receiver.address()
    }

    /// Who it is, and who paired with it.
    pub fn identity(&self) -> Identity {
        self.owner.identity()
    }

    /// Forget the sender `id` paired, which must pair again.
    pub fn forget(&self, id: &str) {
        self.receiver.forget(id);
        self.owner
            .keep(|identity| identity.paired.retain(|paired| paired.id != id));
    }

    /// Ask for `password` from now on.
    pub fn change_password(&self, password: &str) {
        self.receiver.change_password(password);
    }
}

impl Drop for AirPlay {
    fn drop(&mut self) {
        // Off mDNS first, so no sender finds it gone.
        self.announced = None;
        self.receiver.stop();
    }
}

/// The device as the receiver's owner: what it heard goes to the session,
/// and who paired is kept.
struct Emulated {
    device: Device,
    folder: Option<Folder>,
    identity: Mutex<Identity>,
    session: Arc<Shown<Session>>,
}

impl Emulated {
    fn identity(&self) -> Identity {
        self.identity
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Change who it is with `change`, and keep it.
    fn keep(&self, change: impl FnOnce(&mut Identity)) {
        let identity = {
            let mut identity = self.identity.lock().unwrap_or_else(PoisonError::into_inner);
            change(&mut identity);
            identity.clone()
        };
        if let Some(folder) = &self.folder
            && let Err(err) = kept::keep_airplay_identity(folder, &identity)
        {
            log::warn!("could not keep who paired with PlayCast: {err}");
        }
    }

    /// What it says it does with what plays: nothing ready yet, as no
    /// picture comes till it fetches one.
    fn playback(&self) -> Dictionary {
        let session = self.session.get();
        let Some(item) = session.playing() else {
            return Dictionary::new();
        };
        let mut playback = Dictionary::new();
        playback.insert("readyToPlay".into(), false.into());
        playback.insert("playbackBufferEmpty".into(), true.into());
        playback.insert("rate".into(), session.rate.into());
        if let Start::Seconds(position) = item.position {
            playback.insert("position".into(), position.into());
        }
        playback
    }
}

impl Owner for Emulated {
    fn heard(&self, heard: Heard) {
        match &heard {
            Heard::ShowPin(pin) => log::info!("shows the PIN {pin}"),
            Heard::Paired(paired) => {
                log::info!("paired with {}", paired.id);
                self.keep(|identity| {
                    identity.paired.retain(|kept| kept.id != paired.id);
                    identity.paired.push(paired.clone());
                });
            }
            Heard::Told(told) => log::info!("told {told:?}"),
            _ => {}
        }
        if is_shown(&heard) {
            self.session.change(|session| session.heard(&heard));
        }
    }

    fn playback_info(&self) -> Result<Dictionary, u16> {
        Ok(self.playback())
    }

    fn command(&self, _command: Dictionary, told: Option<Told>) -> Option<Dictionary> {
        match told? {
            Told::Asked => {
                let playback = self.playback();
                let session = self.session.get();
                let item = session.playing().and_then(|item| item.uuid.as_deref());
                Some(queue_info(item, &playback, false, false))
            }
            told => {
                self.heard(Heard::Told(told));
                None
            }
        }
    }

    fn info(&self) -> Option<Dictionary> {
        self.device.info()
    }
}

/// Whether the window shows what `heard` changes: not sound, the clock,
/// and requests but a session's start, which come often.
fn is_shown(heard: &Heard) -> bool {
    match heard {
        Heard::Request(Received { method, .. }) => method == "SETUP",
        Heard::Sound { .. } | Heard::Sync(_) | Heard::Resent(_) | Heard::Clock { .. } => false,
        Heard::EventAnswer { .. } | Heard::Volume(_) => false,
        _ => true,
    }
}

/// The senders `identity` paired, by id.
pub fn paired_ids(identity: &Identity) -> Vec<String> {
    identity
        .paired
        .iter()
        .map(|Paired { id, .. }| id.clone())
        .collect()
}

#[cfg(test)]
#[path = "tests/airplay.rs"]
mod tests;
