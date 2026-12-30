//! AirPlay speakers as outputs of the mixer.
//!
//! The speakers are found on the network and listed beside the outputs of this
//! computer. A speaker plays the sound of the mixer directly. The picture
//! stays on this computer and is synchronized with the sound. Apple TVs are
//! also listed, for their sound.
//!
//! Some speakers must be paired with a PIN or a password the first time. The
//! pairing is kept in the same `Pairings` as the pairing with a TV, until the
//! user removes it in Settings.
//!
//! A receiver plays one thing at a time. An output that connects to a receiver
//! takes it away from a cast. While a block is cast to a receiver,
//! [`hold_receiver`] therefore keeps the outputs away from it.
//!
//! Each speaker gets the best format that it lists, but starts with the format
//! that worked before (`SpeakerFormats`).

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::{Arc, Weak};
use std::thread;

use airplay::{AudioStream, Browser, Found, Ptp, Remote};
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

/// Returns the id of the AirPlay receiver behind the output `id`.
///
/// Returns `None` if the output is not an AirPlay speaker.
pub fn airplay_id(id: &str) -> Option<&str> {
    id.strip_prefix(PREFIX)
}

/// Returns the protocol of the output `id`: AirPlay for an AirPlay speaker, or
/// `None` for an output of this computer.
///
/// One device can support several protocols, such as AirPlay and DLNA. The
/// protocol tells the entries of the same device apart.
pub fn output_kind(id: &str) -> Option<Protocol> {
    airplay_id(id).map(|_| Protocol::AirPlay)
}

/// Removes the pairing with the AirPlay receiver `id`, and stops the use of it
/// as an output.
///
/// The receiver asks for its PIN or its password at the next connection. See
/// [`AudioEngine::unpick`] for what happens to the sound.
pub fn forget_receiver(id: &str, cx: &mut App) {
    if let Some(pairings) = cx.try_global::<AppPairings>() {
        pairings.0.forget(id);
    }
    AudioEngine::unpick(&format!("{PREFIX}{id}"), cx);
}

/// Reserves the AirPlay receiver `id` for a cast.
///
/// Outputs that play through the receiver release it. Until the returned
/// [`Held`] is dropped, they behave as if the receiver was not connected: they
/// wait for it, or play through the default device of the system. Returns
/// `None` if Plays does not look for AirPlay speakers.
pub fn hold_receiver(id: &str, cx: &mut App) -> Option<Held> {
    let speakers = AudioEngine::speakers(cx)?;
    speakers.held.lock().push(id.to_owned());
    AudioEngine::reopen(&format!("{PREFIX}{id}"), cx);
    Some(Held {
        speakers,
        id: id.to_owned(),
    })
}

/// The reservation of an AirPlay receiver for a cast, from [`hold_receiver`].
///
/// When it is dropped, the outputs that wait for the receiver can use it
/// again.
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

/// The AirPlay speakers on the network, and the connections to them.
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
    /// What follows the clocks of the speakers that take buffered sound.
    follower: Follower,
    /// What a test has it find: nothing outside tests.
    hooks: Hooked,
    /// Where the speakers played through ask for play, pause and so on, from
    /// the first one on: until then, no port is open for it.
    asked: Mutex<Option<Asked>>,
    /// The address it's at: every one of this computer's, or, in a test, its
    /// loopback.
    asked_at: Ipv4Addr,
}

/// The follower of the speakers' clocks that every stream shares, as its
/// ports take one alone. It's there while a stream holds it.
#[derive(Default)]
struct Follower(Mutex<Weak<Ptp>>);

impl Follower {
    /// The one there, or else the one `start` starts; `None` where that
    /// fails, which the next stream tries again.
    fn get(&self, start: impl FnOnce() -> airplay::Result<Ptp>) -> Option<Arc<Ptp>> {
        let mut kept = self.0.lock();
        if let Some(ptp) = kept.upgrade() {
            return Some(ptp);
        }
        let ptp = start()
            .inspect_err(|err| log::info!("airplay: no PTP, so no buffered sound: {err}"))
            .ok()?;
        let ptp = Arc::new(ptp);
        *kept = Arc::downgrade(&ptp);
        Some(ptp)
    }
}

/// A remote control, advertised for speakers to find.
struct Asked {
    remote: Arc<Remote>,
    _advert: Option<Advert>,
}

impl Speakers {
    /// Starts to look for speakers on every network of this computer.
    ///
    /// `pairings` holds the pairings to connect with, and `formats` the format
    /// to start each speaker with. Returns `None` if the search cannot start.
    pub fn start(pairings: Arc<Pairings>, formats: Arc<SpeakerFormats>) -> Option<Self> {
        match Browser::start() {
            Ok((browser, found)) => Some(Self {
                browser: Some(browser),
                found: Mutex::new(Some(found)),
                pairings,
                formats,
                volumes: Arc::default(),
                held: Mutex::default(),
                follower: Follower::default(),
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

    /// Calls `changed` each time a speaker is found, changes or disappears.
    ///
    /// The calls come from a separate thread, for as long as the search runs.
    /// Only the first call of this function has an effect.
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

    /// Returns the receivers that play sound, in the form of outputs.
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

    /// Returns `true` if the output `id` is an AirPlay speaker.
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

    /// Returns `true` if the output `id` is on the network now and is not
    /// reserved for a cast.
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

    /// Plays `output` through speaker `id`.
    ///
    /// The connection uses the saved pairing, if there is one, and starts with
    /// the format that worked before. `on_event` receives what happens to the
    /// speaker later. This call waits for the network.
    ///
    /// The volume of the speaker stays as it is. After that, the volume of each
    /// player controls the level. Some speakers leave
    /// the volume to the sender. Such a speaker starts at the volume that was
    /// last set on the speaker itself, or at full volume.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError::NeedsPin`] or [`OpenError::NeedsPassword`] if the
    /// speaker must be paired first. This includes a speaker that does not
    /// accept the saved pairing anymore. Returns [`OpenError::Missing`] if the
    /// speaker is not found or is reserved for a cast.
    pub fn open(
        &self,
        output: &mut AudioOutput,
        id: &str,
        on_event: impl Fn(DeviceEvent) + Send + 'static,
    ) -> Result<Playing, OpenError> {
        let receiver = self.receiver(id).ok_or(OpenError::Missing)?;
        let credentials = self.pairings.credentials_for(&receiver);
        let sender = match self.remote() {
            Some(remote) => self.pairings.sender_or_create().with_remote(remote),
            None => self.pairings.sender_or_create(),
        };
        let start = self.formats.start_for(&receiver.id);
        let (mut stream, events) = match AudioStream::connect_from(
            &receiver,
            credentials.as_ref(),
            &sender,
            start,
            &media::speaker_encoders::encoder,
            &|| self.follower.get(|| Ptp::start(&sender)),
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
            stream.note_speaker_volume(volume);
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

    /// Starts to pair with speaker `id`, which asked for a PIN or a password.
    ///
    /// A speaker with a PIN shows it now. This call waits for the network.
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
