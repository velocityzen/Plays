//! AirPlay speakers as outputs of Plays' mixer, beside this computer's own:
//! found on the network, listed with the other outputs as they come and
//! go, and played through with the mixer's sound, straight from it, while
//! the pictures stay here, in step. Apple TVs are listed too, for their
//! sound. One that wants it is paired with the PIN it shows, the first
//! time, as a TV cast to is: what that leaves is kept in the same
//! `Pairings`, until Settings forget it. One a block is cast to is held
//! (`hold_receiver`): a receiver plays one thing at a time, and opening its
//! output again would take it back from the cast. Each is sent the best
//! format it lists, from where it played before (`SpeakerFormats`).

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::thread;

use airplay::{AudioStream, Browser, Found, Remote};
use futures::StreamExt as _;
use futures::channel::mpsc::Receiver;
use gpui::App;
use parking_lot::Mutex;

use super::AudioEngine;
use super::speaker_formats::{self, SpeakerFormats};
use crate::cast::airplay::{AirPlayPairing, turned_away};
use crate::cast::target::{Error, Pairing};
use crate::cast::{AppPairings, Pairings, Protocol};
use crate::hooks::Unhooked;
use media::AudioOutput;
use media::output::{DeviceEvent, DeviceInfo, OpenError, Playing};
use network::mdns::Advert;

/// What a speaker's id starts with among the outputs, after which comes
/// its id among AirPlay receivers.
const PREFIX: &str = "airplay:";

/// The id among AirPlay receivers of output `id`, if it's an AirPlay
/// speaker.
pub fn airplay_id(id: &str) -> Option<&str> {
    id.strip_prefix(PREFIX)
}

/// The protocol output `id` is reached by: AirPlay for an AirPlay speaker,
/// none for this computer's own outputs. A device found by another
/// protocol too, as a speaker with DLNA, is told apart by it.
pub fn output_kind(id: &str) -> Option<Protocol> {
    airplay_id(id).map(|_| Protocol::AirPlay)
}

/// Forget AirPlay receiver `id`, which then asks for its PIN, or its
/// password, again, and play through it no longer: what picked it as an
/// output no longer does (`AudioEngine::unpick`).
pub fn forget_receiver(id: &str, cx: &mut App) {
    if let Some(pairings) = cx.try_global::<AppPairings>() {
        pairings.0.forget(id);
    }
    AudioEngine::unpick(&format!("{PREFIX}{id}"), cx);
}

/// Hold AirPlay receiver `id` while a block is cast to it: outputs playing
/// through it let go of it, and wait for it or play through the system's
/// default, as while it's gone, until the `Held` handed back is dropped.
pub fn hold_receiver(id: &str, cx: &mut App) -> Option<Held> {
    let speakers = AudioEngine::speakers(cx)?;
    speakers.held.lock().push(id.to_owned());
    AudioEngine::reopen(&format!("{PREFIX}{id}"), cx);
    Some(Held {
        speakers,
        id: id.to_owned(),
    })
}

/// An AirPlay receiver held for a cast (`hold_receiver`), let go of when
/// dropped: outputs waiting for it find it again.
pub struct Held {
    speakers: Arc<Speakers>,
    id: String,
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut held = self.speakers.held.lock();
        if let Some(at) = held.iter().position(|id| *id == self.id) {
            held.swap_remove(at);
        }
    }
}

pub struct Speakers {
    /// Looking for them until dropped; tests have their fakes instead.
    browser: Option<Browser>,
    /// What the browser finds, until watched.
    found: Mutex<Option<Receiver<Found>>>,
    pairings: Arc<Pairings>,
    /// The format each played in, kept.
    formats: Arc<SpeakerFormats>,
    /// The volume each speaker that leaves it to us was last set to on the
    /// speaker itself, by its id, while the app runs: one opened again
    /// plays as loud as it did, not at full.
    volumes: Arc<Mutex<HashMap<String, f32>>>,
    /// The receivers held for casts, once for each (`hold_receiver`).
    held: Mutex<Vec<String>>,
    /// What a test has it find: nothing outside tests.
    hooks: Hooked,
    /// Where the speakers played through ask for play, pause and so on, from
    /// the first one on: until then, no port is open for it.
    asked: Mutex<Option<Asked>>,
    /// The address it's at: every one of this computer's, or, in a test, its
    /// loopback.
    asked_at: Ipv4Addr,
}

/// A remote control, advertised for speakers to find.
struct Asked {
    remote: Arc<Remote>,
    _advert: Option<Advert>,
}

impl Speakers {
    /// Look for them on every network this computer is on, connecting as
    /// `pairings` say, in the formats `formats` keep; `None` if it can't
    /// look.
    pub fn start(pairings: Arc<Pairings>, formats: Arc<SpeakerFormats>) -> Option<Self> {
        match Browser::start() {
            Ok((browser, found)) => Some(Self {
                browser: Some(browser),
                found: Mutex::new(Some(found)),
                pairings,
                formats,
                volumes: Arc::default(),
                held: Mutex::default(),
                hooks: Hooked::default(),
                asked: Mutex::default(),
                asked_at: Ipv4Addr::UNSPECIFIED,
            }),
            Err(err) => {
                log::warn!("can't look for AirPlay speakers: {err}");
                None
            }
        }
    }

    /// Call `changed` whenever one is found, changes or goes, from a thread
    /// of its own, as long as it looks.
    pub fn watch(&self, changed: Box<dyn Fn() + Send + Sync>) {
        let Some(mut found) = self.found.lock().take() else {
            return;
        };
        thread::Builder::new()
            .name("airplay speakers".into())
            .spawn(move || {
                while futures::executor::block_on(found.next()).is_some() {
                    changed();
                }
            })
            .inspect_err(|err| log::warn!("can't follow AirPlay speakers: {err}"))
            .ok();
    }

    fn found(&self) -> Vec<airplay::Device> {
        let mut found = self
            .browser
            .as_ref()
            .map(Browser::devices)
            .unwrap_or_default();
        found.extend(self.hooks.found());
        found
    }

    /// The receivers that play sound, as outputs.
    pub fn list(&self) -> Vec<DeviceInfo> {
        self.found()
            .into_iter()
            .filter(airplay::Device::plays_audio)
            .map(|receiver| DeviceInfo {
                id: format!("{PREFIX}{}", receiver.id),
                name: receiver.name,
                bluetooth: false,
                built_in_speakers: false,
            })
            .collect()
    }

    /// Whether output `id` is one of these.
    pub fn owns(id: &str) -> bool {
        airplay_id(id).is_some()
    }

    /// The receiver output `id` is, as found now, unless it's held.
    fn receiver(&self, id: &str) -> Option<airplay::Device> {
        let id = airplay_id(id)?;
        if self.held.lock().iter().any(|held| held == id) {
            return None;
        }
        self.found()
            .into_iter()
            .find(|receiver| receiver.id == id && receiver.plays_audio())
    }

    /// Whether output `id` is found now.
    pub fn is_there(&self, id: &str) -> bool {
        self.receiver(id).is_some()
    }

    /// Where a speaker played through asks, started with the first; `None`
    /// if it can't be, which the next one tries again.
    fn remote(&self) -> Option<Arc<Remote>> {
        let mut asked = self.asked.lock();
        if asked.is_none() {
            let remote = Remote::start_at(self.asked_at)
                .inspect_err(|err| log::warn!("can't take what AirPlay speakers ask: {err}"))
                .ok()?;
            let host = format!("plays-{}.local.", remote.id()[..8].to_lowercase());
            let advert = (!self.asked_at.is_loopback()).then(|| {
                Advert::start(&host, remote.service()).inspect_err(|err| {
                    log::warn!("AirPlay speakers can't find where to ask: {err}");
                })
            });
            *asked = Some(Asked {
                remote: Arc::new(remote),
                _advert: advert.and_then(Result::ok),
            });
        }
        asked.as_ref().map(|asked| Arc::clone(&asked.remote))
    }

    /// Play `output` through speaker `id`, connected with what pairing
    /// with it left, if it was, in the best format it takes from where it
    /// played before. Its own volume is set once, to where it says it is,
    /// as senders tell it as they start; the master volume and each
    /// player's set the level from then on. One that leaves its volume to
    /// us (`sv`) is told none: it starts where it was last set on the
    /// speaker itself, or at full. Waits on the network.
    pub fn open(
        &self,
        output: &mut AudioOutput,
        id: &str,
        on_event: impl Fn(DeviceEvent) + Send + 'static,
    ) -> Result<Playing, OpenError> {
        let receiver = self.receiver(id).ok_or(OpenError::Missing)?;
        let credentials = self.pairings.credentials_for(&receiver);
        let sender = match self.remote() {
            Some(remote) => self.pairings.sender().answering_at(remote),
            None => self.pairings.sender(),
        };
        let start = self.formats.start_for(&receiver.id);
        let (mut stream, events) = match AudioStream::connect_from(
            &receiver,
            credentials.as_ref(),
            &sender,
            start,
            &media::speaker_encoders::encoder,
        ) {
            Ok(connected) => connected,
            Err(airplay::Error::NeedsPin) => return Err(OpenError::NeedsPin),
            Err(airplay::Error::NeedsPassword) => return Err(OpenError::NeedsPassword),
            // It no longer knows us, as after it's reset: paired again,
            // which replaces what's kept. Kept till then: a receiver
            // turning its pairing down isn't to be taken at its word.
            Err(airplay::Error::Forgotten(why)) => {
                log::info!("airplay: {} turned down its pairing: {why}", receiver.name);
                return Err(OpenError::NeedsPin);
            }
            Err(airplay::Error::Refused) => {
                return Err(OpenError::Failed(anyhow::anyhow!(turned_away(&receiver))));
            }
            Err(err) => return Err(OpenError::Failed(anyhow::Error::new(err))),
        };
        if let Some(&volume) = self.volumes.lock().get(&receiver.id) {
            stream.set_by_speaker(volume);
        }
        match stream.volume() {
            Ok(volume) => {
                if let Err(err) = stream.set_volume(volume, false) {
                    log::info!(
                        "airplay: {} kept its volume to itself: {err}",
                        receiver.name
                    );
                }
            }
            Err(err) => log::info!("airplay: {} didn't say its volume: {err}", receiver.name),
        }
        let (volumes, speaker) = (Arc::clone(&self.volumes), receiver.id.clone());
        let on_event = move |event| match event {
            DeviceEvent::Volume(volume) => {
                volumes.lock().insert(speaker.clone(), volume);
            }
            event => on_event(event),
        };
        let on_event =
            speaker_formats::keeping(self.formats.clone(), receiver.id, stream.sound(), on_event);
        output
            .play_to_speaker(stream, events, id.to_owned(), receiver.name, on_event)
            .cloned()
    }

    /// Start pairing with speaker `id`, which said it needs its PIN, which
    /// it shows then, or its password. Waits on the network.
    pub fn pair(&self, id: &str) -> Result<Box<dyn Pairing>, Error> {
        let receiver = self.receiver(id).ok_or(Error::Gone)?;
        AirPlayPairing::start(receiver, Arc::clone(&self.pairings))
    }
}

/// The hooks speakers call: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a test has the speakers find.
trait Hooks {
    /// The receivers found besides those looked for: none.
    fn found(&self) -> Vec<airplay::Device> {
        Vec::new()
    }
}

#[cfg(test)]
#[path = "tests/speakers_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/speakers.rs"]
mod tests;
