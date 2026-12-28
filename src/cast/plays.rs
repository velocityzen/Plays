//! Casts to other copies of Plays.
//!
//! This adapts the `peers` crate. Another Plays announces itself on the
//! network. The user pairs with it once, with the PIN that it shows.
//! [`PlaysPairings`] stores the result, which is verified on each later
//! connection.
//!
//! The other Plays gets the file or the stream as it is, and plays it itself.
//! It uses the tracks, the subtitles and the changes of the block, and follows
//! them when they change. A subtitle file is also served as it is.
//!
//! The other Plays reports its capabilities, which Settings and the commands
//! show. They are also in its profile: the codecs that it decodes in hardware,
//! and the HDR that its screen shows. The block uses them to say what the
//! other Plays does in software.

use std::net::SocketAddr;
use std::sync::Arc;

use decoders::ProRes;
use futures::channel::mpsc::Receiver;
use gpui::App;
use peers::{Browser, Capabilities, Codec, Event, Peer, Sender};
use stream_server::{Hdr, Pick, Profile, VideoCodec};
use subtitles::captions::Kind;

use super::Casting;
use super::computer;
use super::link::Changes;
use super::plays_pairings::{AppPlaysPairings, PlaysPairings};
use super::session::{Core, Remote};
use super::target::{
    Device, Error, Load, Pairing, Played, PlayedSubtitles, Protocol, Session, Shows, State, Status,
    Subtitles, Target,
};
use crate::time::Seconds;

/// The version of Plays this is, as others are told.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Removes the pairing with the Plays that has this id, and asks it to remove
/// this one too.
///
/// The request runs in the background, and only if the other Plays is on the
/// network now. The pairing is removed here in all cases. A later cast needs
/// the PIN again.
pub fn forget(id: &str, cx: &mut App) {
    let found: Vec<SocketAddr> = Casting::devices(cx)
        .iter()
        .filter(|device| device.kind == Protocol::Plays && device.id == id)
        .map(|device| device.address)
        .collect();
    if !cx.has_global::<AppPlaysPairings>() {
        return;
    }
    // Through `global_mut`, so what shows the pairings shows them again.
    let pairings = &cx.global_mut::<AppPlaysPairings>().0;
    pairings.forget_telling(id, move |paired| {
        if found.is_empty() {
            return;
        }
        if let Err(err) = peers::forget(&found, &paired) {
            log::info!("plays: a Plays forgotten here wasn't told: {err}");
        }
    });
}

/// Removes the pairing with a Plays that no longer accepts it. A later cast
/// needs the PIN again.
///
/// Call this when a cast ends with [`Error::Forgotten`].
pub fn forgotten_by(id: &str, cx: &mut App) {
    if cx.has_global::<AppPlaysPairings>() {
        cx.global_mut::<AppPlaysPairings>().0.forget(id);
    }
}

/// Finds other copies of Plays, and connects to them.
pub struct PlaysTarget {
    /// Looking for other Plays until dropped; tests have their fakes
    /// instead.
    browser: Option<Browser>,
    pairings: Arc<PlaysPairings>,
    #[cfg(test)]
    fakes: Vec<Peer>,
}

impl PlaysTarget {
    /// Starts to look for other copies of Plays on all networks of this
    /// computer.
    ///
    /// Connections use the stored `pairings`.
    pub fn start(pairings: Arc<PlaysPairings>) -> peers::Result<Self> {
        // What's found is asked for when wanted, so news of it goes unheard.
        let (browser, _found) = Browser::start()?;
        Ok(Self {
            browser: Some(browser),
            pairings,
            #[cfg(test)]
            fakes: Vec::new(),
        })
    }

    /// Creates a target that finds `fakes` and does not use the network.
    #[cfg(test)]
    pub fn with(fakes: Vec<Peer>, pairings: Arc<PlaysPairings>) -> Self {
        Self {
            browser: None,
            pairings,
            fakes,
        }
    }

    fn found(&self) -> Vec<Peer> {
        let found = self
            .browser
            .as_ref()
            .map(Browser::devices)
            .unwrap_or_default();
        #[cfg(test)]
        let found = [found, self.fakes.clone()].concat();
        found
    }

    /// The Plays `device` is, as found now.
    fn peer(&self, device: &Device) -> Result<Peer, Error> {
        self.found()
            .into_iter()
            .find(|peer| peer.id == device.id)
            .ok_or(Error::Gone)
    }
}

impl Target for PlaysTarget {
    fn kind(&self) -> Protocol {
        Protocol::Plays
    }

    fn devices(&self) -> Vec<Device> {
        self.found()
            .into_iter()
            .filter_map(|peer| {
                Some(Device {
                    kind: Protocol::Plays,
                    shows: Shows::Video,
                    address: *peer.addresses.first()?,
                    id: peer.id,
                    name: peer.name,
                })
            })
            .collect()
    }

    fn connect(&self, device: &Device) -> Result<Box<dyn Session>, Error> {
        let peer = self.peer(device)?;
        let Some(paired) = self.pairings.paired(&peer.id) else {
            return Err(Error::NeedsPin);
        };
        match Sender::connect(&peer.addresses, &paired, &computer::name(), VERSION) {
            Ok((sender, events)) => Ok(Box::new(PlaysSession::new(
                sender,
                events,
                profile(&peer.capabilities),
            ))),
            // It no longer knows us, as after it forgot this computer:
            // what's kept is no use, and pairing again is. One that didn't
            // prove it's that Plays (`Unproven`) can't say so: its id is
            // its key's, so another key is another Plays in its place.
            Err(peers::Error::Pairing(pairing::Error::Forgotten(why))) => {
                log::info!("plays: {} turned down its pairing: {why}", peer.name);
                self.pairings.forget(&peer.id);
                Err(Error::NeedsPin)
            }
            Err(err) => Err(failed(err)),
        }
    }

    fn pair(&self, device: &Device) -> Result<Box<dyn Pairing>, Error> {
        let peer = self.peer(device)?;
        let pairing = peers::pair(&peer.addresses, &computer::name()).map_err(failed)?;
        Ok(Box::new(PlaysPairing {
            pairing,
            peer,
            pairings: Arc::clone(&self.pairings),
        }))
    }

    fn capabilities(&self, device: &Device) -> Option<Capabilities> {
        self.peer(device).ok().map(|peer| peer.capabilities)
    }
}

/// What went wrong, as the block is told; why it can't be reached goes to
/// the log.
fn failed(err: peers::Error) -> Error {
    match err {
        peers::Error::Io(_) | peers::Error::Timeout | peers::Error::Ended => {
            log::warn!("plays: can't reach it: {err}");
            Error::Gone
        }
        peers::Error::Refused(why) | peers::Error::Protocol(why) => Error::Failed(why),
        peers::Error::Pairing(err) => Error::Failed(err.to_string()),
    }
}

/// How the stream server serves a Plays that says it can do as
/// `capabilities` says: anything as it is, which it plays itself. What it
/// decodes on its hardware and what HDR its screen shows are its profile's
/// video codecs and HDR, for what's done in software there to be said.
pub(crate) fn profile(capabilities: &Capabilities) -> Profile {
    let video = capabilities
        .decodes
        .iter()
        .map(|codec| match codec {
            Codec::H264 => VideoCodec::H264,
            Codec::Hevc => VideoCodec::Hevc,
            Codec::Vp9 => VideoCodec::Vp9,
            Codec::Av1 => VideoCodec::Av1,
            &kind => prores(kind).map_or(VideoCodec::Other, VideoCodec::ProRes),
        })
        .collect();
    let hdr = capabilities
        .hdr
        .iter()
        .map(|hdr| match hdr {
            peers::Hdr::Pq => Hdr::Hdr10,
            peers::Hdr::Hlg => Hdr::Hlg,
        })
        .collect();
    Profile {
        video,
        hdr,
        ..Profile::player()
    }
}

/// Returns the type of ProRes that `codec` is, or `None` if it is another
/// codec.
pub fn prores(codec: Codec) -> Option<ProRes> {
    match codec {
        Codec::ProResProxy => Some(ProRes::Proxy),
        Codec::ProResLt => Some(ProRes::Lt),
        Codec::ProRes422 => Some(ProRes::Standard),
        Codec::ProResHq => Some(ProRes::Hq),
        Codec::ProRes4444 => Some(ProRes::P4444),
        Codec::ProRes4444Xq => Some(ProRes::Xq),
        Codec::H264 | Codec::Hevc | Codec::Vp9 | Codec::Av1 => None,
    }
}

/// Describes the capabilities of another Plays in one line, for a menu row.
///
/// An example is "HEVC, AV1, ProRes 422/HQ · PQ, HLG · 3840×2160 · 8
/// channels". If it decodes no codec in hardware, the line starts with "no
/// hardware decoding".
pub fn describe(capabilities: &Capabilities) -> String {
    let names = |names: Vec<&str>| names.join(", ");
    let mut said = Vec::new();
    said.push(if capabilities.decodes.is_empty() {
        "no hardware decoding".to_owned()
    } else {
        let decodes = || capabilities.decodes.iter();
        let mut codecs: Vec<String> = decodes()
            .filter(|codec| codec.prores_kind().is_none())
            .map(|codec| codec.name().to_owned())
            .collect();
        let kinds: Vec<&str> = decodes().filter_map(|codec| codec.prores_kind()).collect();
        if !kinds.is_empty() {
            codecs.push(format!("ProRes {}", kinds.join("/")));
        }
        codecs.join(", ")
    });
    if !capabilities.hdr.is_empty() {
        said.push(names(
            capabilities.hdr.iter().map(|hdr| hdr.name()).collect(),
        ));
    }
    if let Some((width, height)) = capabilities.screen {
        said.push(format!("{width}×{height}"));
    }
    match capabilities.channels {
        Some(1) => said.push("1 channel".to_owned()),
        Some(channels) => said.push(format!("{channels} channels")),
        None => {}
    }
    said.join(" · ")
}

/// Returns the capabilities of another Plays as JSON, for the command
/// `cast.ls`.
pub fn to_json(capabilities: &Capabilities) -> serde_json::Value {
    serde_json::json!({
        "decodes": capabilities.decodes.iter().map(|codec| codec.name()).collect::<Vec<_>>(),
        "hdr": capabilities.hdr.iter().map(|hdr| hdr.name()).collect::<Vec<_>>(),
        "screen": capabilities.screen.map(|(width, height)| [width, height]),
        "channels": capabilities.channels,
    })
}

/// Pairing with the PIN another Plays shows, kept once it's done.
struct PlaysPairing {
    pairing: peers::Pairing,
    peer: Peer,
    pairings: Arc<PlaysPairings>,
}

impl Pairing for PlaysPairing {
    fn finish(self: Box<Self>, pin: &str) -> Result<(), Error> {
        let paired = self.pairing.finish(pin).map_err(failed)?;
        // Its id is its key's: one pairing with another key isn't the
        // Plays found by that id, but another answering in its place.
        if peers::id_of(&paired.accessory_key) != self.peer.id {
            return Err(Error::Failed(format!(
                "{} answered as another Plays",
                self.peer.name
            )));
        }
        self.pairings.keep(&self.peer.id, &self.peer.name, &paired);
        Ok(())
    }
}

impl Remote for Sender {
    type Event = Event;
    type Error = peers::Error;

    fn ended(event: &Event) -> Option<Error> {
        match event {
            Event::Ended => None,
            Event::Stopped => Some(Error::Stopped),
            Event::Replaced => Some(Error::Replaced),
            Event::Failed(why) => {
                log::warn!("plays: it can't play it: {why}");
                Some(Error::Unplayable)
            }
            Event::Gone => Some(Error::Gone),
            Event::Forgotten => Some(Error::Forgotten),
        }
    }

    fn failed(err: peers::Error) -> Option<Error> {
        match err {
            // How it ended, its events say.
            peers::Error::Ended => None,
            err => Some(failed(err)),
        }
    }

    fn end(self) {
        self.stop();
    }
}

struct PlaysSession {
    core: Core<Sender>,
    profile: Profile,
    /// How it was last told to play the media.
    played: Option<Played>,
}

impl PlaysSession {
    fn new(sender: Sender, events: Receiver<Event>, profile: Profile) -> Self {
        Self {
            core: Core::new(sender, events),
            profile,
            played: None,
        }
    }
}

impl Session for PlaysSession {
    fn profile(&self) -> Profile {
        self.profile.clone()
    }

    fn shows_cover(&self) -> bool {
        true
    }

    fn load(&mut self, load: &Load) -> Result<(), Error> {
        let played = load.played.as_deref().cloned().unwrap_or_else(|| Played {
            video: Pick::Best,
            audio: Pick::Best,
            subtitles: None,
            changes: Changes::default(),
            speed: 1.0,
        });
        let sent = peers::Load {
            url: load.url.clone(),
            certificate: load.certificate.clone(),
            title: load.tags.title.clone().unwrap_or_default(),
            artist: load.tags.artist.clone(),
            album: load.tags.album.clone(),
            album_artist: load.tags.album_artist.clone(),
            cover: load.cover.as_ref().map(|cover| peers::Cover {
                url: cover.url.clone(),
                certificate: cover.certificate.clone(),
            }),
            start: load.start,
            autoplay: load.autoplay,
            volume: load.volume,
            muted: load.muted,
            speed: played.speed,
            video: pick(played.video),
            audio: pick(played.audio),
            subtitles: played.subtitles.as_ref().map(subtitles),
            changes: changes(&played.changes),
            cast: load.cast_id.clone(),
        };
        self.core.tell(|sender| sender.load(&sent))?;
        self.played = Some(played);
        Ok(())
    }

    fn play(&mut self) -> Result<(), Error> {
        self.core.tell(|sender| sender.play())
    }

    fn pause(&mut self) -> Result<(), Error> {
        self.core.tell(|sender| sender.pause())
    }

    fn seek(&mut self, time: Seconds) -> Result<(), Error> {
        self.core.tell(|sender| sender.seek(time.0))
    }

    fn set_volume(&mut self, volume: f32, muted: bool) -> Result<(), Error> {
        self.core.tell(|sender| sender.set_volume(volume, muted))
    }

    /// It's told of subtitles with the rest of how it plays
    /// (`set_played`).
    fn set_subtitles(&mut self, _: Option<&Subtitles>) -> Result<(), Error> {
        Ok(())
    }

    /// What differs from how it was told to play the media, told.
    fn set_played(&mut self, played: &Played) -> Result<(), Error> {
        let was = self.played.clone();
        if was
            .as_ref()
            .is_none_or(|was| (was.video, was.audio) != (played.video, played.audio))
        {
            let (video, audio) = (pick(played.video), pick(played.audio));
            self.core.tell(|sender| sender.set_tracks(video, audio))?;
        }
        if was
            .as_ref()
            .is_none_or(|was| was.subtitles != played.subtitles)
        {
            let shown = played.subtitles.as_ref().map(subtitles);
            self.core.tell(|sender| sender.set_subtitles(shown))?;
        }
        if was.as_ref().is_none_or(|was| was.changes != played.changes) {
            let changed = changes(&played.changes);
            self.core.tell(|sender| sender.set_changes(&changed))?;
        }
        if was.as_ref().is_none_or(|was| was.speed != played.speed) {
            self.core.tell(|sender| sender.set_speed(played.speed))?;
        }
        self.played = Some(played.clone());
        Ok(())
    }

    fn step(&mut self, forward: bool) -> Result<(), Error> {
        self.core.tell(|sender| sender.step(forward))
    }

    fn stop(&mut self) -> Result<(), Error> {
        self.core.stop();
        Ok(())
    }

    /// The connection ends with no Stop: the other Plays plays the block's
    /// next file in the block that played this one, as it's cast from the
    /// same block (`peers::Load::cast`).
    fn pass_on(&mut self) -> Result<(), Error> {
        self.core.let_go();
        Ok(())
    }

    fn status(&mut self) -> Result<Status, Error> {
        let status = self.core.tell(|sender| sender.status())?;
        Ok(Status {
            state: match status.state {
                peers::State::Buffering => State::Buffering,
                peers::State::Playing => State::Playing,
                peers::State::Paused => State::Paused,
                peers::State::Ended => State::Ended,
            },
            position: Seconds(status.position),
            at: None,
            duration: status.duration.map(Seconds),
            loaded: None,
            speed: status.speed,
        })
    }
}

/// A track picked, as another Plays is told it.
fn pick(pick: Pick) -> peers::Pick {
    match pick {
        Pick::Best => peers::Pick::Default,
        Pick::Off => peers::Pick::Off,
        Pick::Stream(index) => {
            u32::try_from(index).map_or(peers::Pick::Default, peers::Pick::Stream)
        }
    }
}

/// Subtitles, as another Plays is told them.
fn subtitles(subtitles: &PlayedSubtitles) -> peers::Subtitles {
    let index = |index: usize| u32::try_from(index).unwrap_or(u32::MAX);
    match subtitles {
        PlayedSubtitles::Stream { index: at, forced } => peers::Subtitles::Stream {
            index: index(*at),
            forced: *forced,
        },
        PlayedSubtitles::Captions { video, kind } => peers::Subtitles::Captions {
            video: index(*video),
            cea708: *kind == Kind::Cea708,
        },
        PlayedSubtitles::File {
            url,
            certificate,
            stream,
            forced,
            class,
        } => peers::Subtitles::File {
            url: url.clone(),
            certificate: certificate.clone(),
            stream: index(*stream),
            forced: *forced,
            // A class it doesn't take is left out, so the cast plays: with
            // the file's first class, which is often the one.
            class: class.clone().filter(|class| peers::takes_class(class)),
        },
    }
}

/// What the block does to what it plays, as another Plays is told to do
/// it: but the gamma, which is its own. It plays the media as it is, so
/// it's told the viewer's turns, which it adds to the media's own.
pub(crate) fn changes(changes: &Changes) -> peers::Changes {
    let picture = changes.picture;
    peers::Changes {
        audio_delay: changes.audio_delay,
        subtitle_delay: changes.subtitle_delay,
        subtitle_speed: changes.subtitle_speed,
        turns: picture.orientation.clockwise_turns(),
        mirrored: picture.orientation.is_mirrored(),
        aspect: picture.aspect.map(|ratio| f64::from(ratio.value)),
        crop: picture.crop.map(|ratio| f64::from(ratio.value)),
        own_curves: changes.tone.own,
        tone_curve: changes.tone.curve.key().to_owned(),
        deinterlace: changes.filters.deinterlace,
        deblock: match changes.filters.deblock {
            filters::Deblock::Off => "off",
            filters::Deblock::Light => "light",
            filters::Deblock::Strong => "strong",
        }
        .to_owned(),
        effects: changes.effects,
        loudness: changes.loudness.and_then(|measured| {
            Some(peers::Loudness {
                stream: u32::try_from(measured.track).ok()?,
                lufs: measured.loudness,
            })
        }),
    }
}

#[cfg(test)]
#[path = "tests/plays.rs"]
mod tests;
