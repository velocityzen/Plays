//! Casts to AirPlay receivers that show video, which are Apple TVs and TVs
//! with AirPlay.
//!
//! This adapts the `airplay` crate. The receiver gets a URL and plays it
//! itself. If the receiver needs a PIN or a password, the user pairs with it
//! once. [`Pairings`] stores the result, which is verified on each later
//! connection.
//!
//! The model of a receiver decides which formats it gets:
//!
//! - An Apple TV gets the formats that Apple lists for its model. For example,
//!   an Apple TV 4K gets HEVC and HDR.
//! - A TV that plays files gets an MP4 or MOV file as it is, if it can play
//!   the content and no subtitles are on.
//! - All other media goes as HLS (HTTP Live Streaming), with the subtitles in
//!   the playlist.
//!
//! The receiver draws the subtitles in its own style. It reads the playlist
//! only once, so other subtitles make it load the media again at the current
//! position. TVs that are not from Apple stretch each picture to fill the
//! screen. They get a video of another shape with black bars around it.
//!
//! A receiver has 30 seconds to start the media. If a file does not start or
//! cannot be played, the receiver gets HLS instead, now and in all later casts
//! ([`HlsOnly`]). If other media does not start, the receiver is stopped.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ::airplay::{
    Browser, Clock, Credentials, Event, Features, PasswordPairing, PinPairing, PlaybackInfo,
    PlaybackState, Screen, Sender, VideoSession,
};
use futures::channel::mpsc::Receiver;
use stream_server::{AudioCodec, Container, FULL_HD, Hdr, Profile, Segments, UHD, VideoCodec};

use super::hls_only::HlsOnly;
use super::pairings::{Pairings, Said};
use super::session::{Core, Playback, Remote};
use super::target::{
    Asks, Device, Error, Load, Pairing, Protocol, Session, Shows, State, Status, Subtitles, Target,
};
use crate::hooks::Unhooked;
use crate::time::Seconds;

/// How long a receiver has to start playing what it was given: one that
/// can't get it says nothing of why, and shows a spinner till stopped.
pub(crate) const START_LIMIT: Duration = Duration::from_secs(30);

/// Finds AirPlay receivers that show video, and connects to them.
pub struct AirPlayTarget {
    /// Looking for receivers until dropped; tests have their fakes instead.
    browser: Option<Browser>,
    pairings: Arc<Pairings>,
    /// The TVs given HLS alone, as they couldn't play a file as it is.
    hls_only: Arc<HlsOnly>,
    /// What a test has it find, and keep time by: nothing outside tests.
    hooks: Hooked,
}

impl AirPlayTarget {
    /// Starts to look for receivers on all networks of this computer.
    ///
    /// Connections use the stored `pairings`. The receivers in `hls_only` get
    /// only HLS.
    pub fn start(pairings: Arc<Pairings>, hls_only: Arc<HlsOnly>) -> ::airplay::Result<Self> {
        // What's found is asked for when wanted, so news of it goes unheard.
        let (browser, _found) = Browser::start()?;
        Ok(Self {
            browser: Some(browser),
            pairings,
            hls_only,
            hooks: Hooked::default(),
        })
    }

    fn found(&self) -> Vec<::airplay::Device> {
        let mut found = self
            .browser
            .as_ref()
            .map(Browser::devices)
            .unwrap_or_default();
        found.extend(self.hooks.found());
        found
    }

    /// The receiver `device` is, as found now.
    fn receiver(&self, device: &Device) -> Result<::airplay::Device, Error> {
        self.found()
            .into_iter()
            .find(|found| found.id == device.id)
            .ok_or(Error::Gone)
    }
}

impl Target for AirPlayTarget {
    fn kind(&self) -> Protocol {
        Protocol::AirPlay
    }

    /// Receivers that show video; speakers are outputs of their own.
    fn devices(&self) -> Vec<Device> {
        self.found()
            .into_iter()
            .filter(::airplay::Device::shows_video)
            .filter_map(|receiver| {
                Some(Device {
                    kind: Protocol::AirPlay,
                    shows: Shows::Video,
                    address: *receiver.addresses.first()?,
                    id: receiver.id,
                    name: receiver.name,
                })
            })
            .collect()
    }

    fn connect(&self, device: &Device) -> Result<Box<dyn Session>, Error> {
        let receiver = self.receiver(device)?;
        let credentials = self.pairings.credentials_for(&receiver);
        let sender = self.pairings.sender_or_create();
        // Only a TV that stretches pictures to its screen is asked its shape.
        let screen = (!by_apple(&receiver.model))
            .then(|| Screen::ask(&receiver))
            .flatten();
        let files = plays_files(&receiver) && !self.hls_only.contains(&receiver.id);
        match self.hooks.connect(&receiver, credentials.as_ref(), &sender) {
            Ok((session, events)) => Ok(Box::new(AirPlaySession::new(
                (session, events),
                profile(&receiver.model, screen.as_ref(), files),
                (receiver.id, Arc::clone(&self.hls_only)),
            ))),
            Err(::airplay::Error::NeedsPin) => Err(Error::NeedsPin),
            Err(::airplay::Error::NeedsPassword) => Err(Error::NeedsPassword),
            // It no longer knows us, as after it's reset: paired again,
            // which replaces what's kept. Kept till then: a receiver turning
            // its pairing down isn't to be taken at its word.
            Err(::airplay::Error::Forgotten(why)) => {
                log::info!("airplay: {} turned down its pairing: {why}", receiver.name);
                Err(Error::NeedsPin)
            }
            Err(err) => Err(failed_at(&receiver, &err)),
        }
    }

    fn pair(&self, device: &Device) -> Result<Box<dyn Pairing>, Error> {
        AirPlayPairing::start(self.receiver(device)?, Arc::clone(&self.pairings))
    }

    fn asks(&self, device: &Device) -> Asks {
        self.receiver(device)
            .map_or(Asks::Pin, |receiver| asks(&receiver))
    }
}

/// What pairing with `receiver` asks for: its password, where it has one,
/// or the PIN it shows.
pub(crate) fn asks(receiver: &::airplay::Device) -> Asks {
    match receiver.pairing() {
        ::airplay::Pairing::Password => Asks::Password,
        _ => Asks::Pin,
    }
}

/// What went wrong, as the block is told; why it can't be reached, or
/// can't play what it was told to, goes to the log.
fn failed(err: &::airplay::Error) -> Error {
    match err {
        err if err.is_gone() => {
            log::warn!("airplay: can't reach the receiver: {err}");
            Error::Gone
        }
        ::airplay::Error::Unplayable(why) => {
            log::warn!("airplay: the receiver can't play it: {why}");
            Error::Unplayable
        }
        err => Error::Failed(err.to_string()),
    }
}

/// `failed`, saying what to change on `receiver` if it turned this
/// computer away.
fn failed_at(receiver: &::airplay::Device, err: &::airplay::Error) -> Error {
    match err {
        ::airplay::Error::Refused => Error::Failed(turned_away(receiver)),
        err => failed(err),
    }
}

/// Why `receiver` turned this computer away, and what lets it in: a Mac
/// lets only its own user's devices play to it unless set otherwise, as
/// macOS sets it at first, and an Apple TV or HomePod may let only the
/// people of its home.
pub(crate) fn turned_away(receiver: &::airplay::Device) -> String {
    let model = receiver.model.as_str();
    let change = if model.starts_with("Mac") || model.starts_with("iMac") {
        "On it, set System Settings → General → AirDrop & Handoff → Allow AirPlay \
         for to Anyone on the Same Network or Everyone."
    } else if model.starts_with("AppleTV") || model.starts_with("AudioAccessory") {
        "In the Home app, set Home Settings → Speakers & TV → Allow Speaker & TV \
         Access to Anyone on the Same Network or Everyone."
    } else {
        "Its settings say which."
    };
    format!("it lets only some devices play to it. {change}")
}

/// Whether `receiver` plays a file it's told the URL of, downloading it as
/// it plays: feature bit 0.
fn plays_files(receiver: &::airplay::Device) -> bool {
    receiver.features.has(Features::VIDEO)
}

/// How the stream server serves a receiver, by its model: an Apple TV 4K
/// (`AppleTV6,2` and later) HEVC up to 2160p with HDR10, HLG and Dolby
/// Vision, profiles 5 and 8 as they are; an Apple TV HD (`AppleTV5,3`) HEVC up to 1080p; an older Apple
/// TV H.264. An Apple TV 4K or HD takes AC-3, E-AC-3 and ALAC too, up to
/// 7.1, in HLS of fragmented MP4, which HEVC and HDR need. An older Apple TV takes AAC
/// alone, up to 5.1: an Apple TV 3 refuses a stream whose sound is AC-3 or
/// E-AC-3, before it fetches any of it. Any other TV gets what nearly
/// every TV plays: H.264 and AAC in MPEG-TS, its HDR fitted to SDR, whatever
/// HDR its screen lists: a TV's own player may show no HEVC, as a Google
/// TV's plays its sound over a black picture, nor start on fragmented MP4,
/// asking for no `init.mp4`; and as it stretches every picture to fill its
/// `screen`, whatever shape the picture says it is, video of another shape
/// goes fitted to the screen's, 16:9 where it doesn't say. Where it plays
/// `files`, an MP4 or MOV it plays goes as it is, but with subtitles, which
/// go in the playlist of HLS alone, and video tagged as only having its
/// parameter sets in its pictures, `hev1` or `dvhe`, which Apple's players
/// show no picture of.
fn profile(model: &str, screen: Option<&Screen>, files: bool) -> Profile {
    let plain = Profile {
        files: if files {
            vec![Container::Mp4]
        } else {
            Vec::new()
        },
        hls_subtitles: true,
        subtitles_beside: false,
        in_band: false,
        ..Profile::default()
    };
    let Some(generation) = apple_tv(model) else {
        return Profile {
            fills: (!by_apple(model)).then(|| filled(screen)),
            ..plain
        };
    };
    let tvos = Profile {
        audio: vec![
            AudioCodec::Aac,
            AudioCodec::Ac3,
            AudioCodec::Eac3,
            AudioCodec::Alac,
        ],
        max_channels: 8,
        ..plain.clone()
    };
    match generation {
        6.. => Profile {
            hls: Some(Segments::Fmp4),
            video: vec![VideoCodec::H264, VideoCodec::Hevc],
            max_size: Some(UHD),
            max_bit_depth: 10,
            hdr: vec![Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision],
            dolby_vision: Some(vec![5, 8]),
            ..tvos
        },
        5 => Profile {
            hls: Some(Segments::Fmp4),
            video: vec![VideoCodec::H264, VideoCodec::Hevc],
            max_size: Some(FULL_HD),
            max_bit_depth: 10,
            ..tvos
        },
        _ => Profile {
            max_channels: 6,
            ..plain
        },
    }
}

/// Whether `model` is one of Apple's, which shows a picture in its own
/// shape: an Apple TV, a Mac or a HomePod.
fn by_apple(model: &str) -> bool {
    ["AppleTV", "Mac", "iMac", "AudioAccessory"]
        .iter()
        .any(|apple| model.starts_with(apple))
}

/// The shape of `screen`, as it says it is: 16:9, nearly every TV's,
/// where it doesn't say.
fn filled(screen: Option<&Screen>) -> f64 {
    screen
        .and_then(|screen| screen.max_size)
        .map_or(16.0 / 9.0, |(width, height)| {
            f64::from(width) / f64::from(height)
        })
}

/// An Apple TV's generation, from its model: 6 in `AppleTV6,2`.
fn apple_tv(model: &str) -> Option<u32> {
    let (generation, _) = model.strip_prefix("AppleTV")?.split_once(',')?;
    generation.parse().ok()
}

/// Pairing with the PIN a receiver shows, or giving it its password, kept
/// once it's done: a TV cast to, or a speaker played through.
pub(crate) struct AirPlayPairing {
    pairing: Started,
    receiver: ::airplay::Device,
    pairings: Arc<Pairings>,
}

/// Pairing started, by what it asks for.
enum Started {
    Pin(PinPairing),
    Password(PasswordPairing),
}

impl AirPlayPairing {
    /// Have `receiver` show a PIN, or reach it for its password, to finish
    /// pairing with, kept in `pairings`. Waits on the network.
    pub(crate) fn start(
        receiver: ::airplay::Device,
        pairings: Arc<Pairings>,
    ) -> Result<Box<dyn Pairing>, Error> {
        let pairing = match asks(&receiver) {
            Asks::Pin => PinPairing::start(&receiver).map(Started::Pin),
            Asks::Password => PasswordPairing::start(&receiver).map(Started::Password),
        }
        .map_err(|err| failed_at(&receiver, &err))?;
        Ok(Box::new(Self {
            pairing,
            receiver,
            pairings,
        }))
    }
}

impl Pairing for AirPlayPairing {
    fn finish(self: Box<Self>, pin: &str) -> Result<(), Error> {
        let credentials: Credentials = match self.pairing {
            Started::Pin(pairing) => pairing.finish(pin),
            Started::Password(pairing) => pairing.finish(pin),
        }
        .map_err(|err| failed_at(&self.receiver, &err))?;
        self.pairings.keep(
            &self.receiver.id,
            &self.receiver.name,
            Said::of(&self.receiver),
            &credentials,
        );
        Ok(())
    }
}

impl Remote for VideoSession {
    type Event = Event;
    type Error = ::airplay::Error;

    fn ended(event: &Event) -> Option<Error> {
        match event {
            // The TV plays the cast itself, and says what it does.
            Event::Command(_) | Event::Volume(_) => None,
            Event::Gone => Some(Error::Gone),
        }
    }

    fn failed(err: ::airplay::Error) -> Option<Error> {
        Some(failed(&err))
    }

    fn end(self) {
        self.stop();
    }
}

struct AirPlaySession {
    core: Core<VideoSession>,
    profile: Profile,
    /// The receiver's id, and the TVs given HLS alone, which it joins once
    /// it can't play a file as it is.
    id: String,
    hls_only: Arc<HlsOnly>,
    /// The URL it was last given.
    url: Option<String>,
    /// Whether that's a file as it is (`Load::file`).
    file: bool,
    /// How many times it was given the media again for other subtitles:
    /// each time at a URL of its own, so it reads the playlist anew.
    given: u32,
    /// What it last said it was doing.
    info: PlaybackInfo,
    /// Since when it was given what it hasn't started playing yet, by
    /// `clock`, the session's.
    waiting: Option<Instant>,
    clock: Clock,
    playback: Playback,
    /// The block's volume, which is the receiver's.
    volume: f32,
    muted: bool,
}

impl AirPlaySession {
    fn new(
        (session, events): (VideoSession, Receiver<Event>),
        profile: Profile,
        (id, hls_only): (String, Arc<HlsOnly>),
    ) -> Self {
        let clock = Hooked::clock_of(&session);
        Self {
            core: Core::new(session, events),
            profile,
            id,
            hls_only,
            url: None,
            file: false,
            given: 0,
            info: PlaybackInfo {
                state: PlaybackState::Loading,
                position: 0.0,
                duration: None,
                loaded: None,
            },
            waiting: None,
            clock,
            playback: Playback::Paused,
            volume: 1.0,
            muted: false,
        }
    }

    /// The URL to give it: the media's, marked with how many times it was
    /// given again.
    fn url(&self) -> Option<String> {
        let url = self.url.as_ref()?;
        Some(match self.given {
            0 => url.clone(),
            given => format!("{url}?{given}"),
        })
    }

    /// Give it the media to play from `start`, and play it with `play`.
    fn give(&mut self, play: bool, start: f64) -> Result<(), Error> {
        let url = self.url().ok_or(Error::Unplayable)?;
        let duration = self.info.duration;
        self.core
            .tell(|session| session.play(&url, start, duration, play))?;
        self.playback = Playback::given(play);
        self.waiting = Some(self.clock.now());
        self.info = PlaybackInfo {
            state: PlaybackState::Loading,
            position: start,
            duration: self.info.duration,
            loaded: None,
        };
        // Each starts at full volume.
        if self.volume < 1.0 || self.muted {
            self.turn()?;
        }
        Ok(())
    }

    /// Set its volume to the block's.
    fn turn(&mut self) -> Result<(), Error> {
        self.core
            .tell(|session| session.set_volume(self.volume, self.muted))
    }

    /// Ask what it's doing now. Till it starts playing what it was given,
    /// it's where it was told to start.
    fn ask(&mut self) -> Result<(), Error> {
        let info = match self.core.tell(|session| session.playback_info()) {
            Ok(info) => info,
            Err(err) => return Err(self.end_if_stuck(err)),
        };
        if info.state != PlaybackState::Loading {
            self.waiting = None;
        } else if self.waited_too_long() {
            return Err(self.give_up(Error::NotStarted));
        }
        let position = match self.waiting {
            Some(_) => self.info.position,
            None => info.position,
        };
        self.info = PlaybackInfo {
            position,
            duration: info.duration.or(self.info.duration),
            ..info
        };
        if info.state == PlaybackState::Ended {
            self.playback.finish();
        }
        Ok(())
    }

    /// Whether it's had more than `START_LIMIT` to start playing.
    fn waited_too_long(&self) -> bool {
        let now = self.clock.now();
        self.waiting
            .is_some_and(|since| now.saturating_duration_since(since) >= START_LIMIT)
    }

    /// `err`, giving up on what it was given when it leaves the receiver
    /// stuck on it: what it can't play, or, past `START_LIMIT`, can't say
    /// it's doing.
    fn end_if_stuck(&mut self, err: Error) -> Error {
        match err {
            Error::Unplayable => self.give_up(err),
            Error::Failed(why) if self.waited_too_long() => {
                log::warn!("airplay: no word of it playing: {why}");
                self.give_up(Error::NotStarted)
            }
            err => err,
        }
    }

    /// Give up on what it was given, `why`: a file as it is, it's to be
    /// given HLS instead, from now on, and goes on; anything else, it's
    /// stopped.
    fn give_up(&mut self, why: Error) -> Error {
        if !self.file {
            return self.end(why);
        }
        log::info!(
            "airplay: {} can't play a file as it is ({why}): HLS alone from now on",
            self.id
        );
        self.hls_only.add(&self.id);
        self.profile.files.clear();
        self.file = false;
        self.waiting = None;
        Error::FileRefused {
            from: self.info.position,
            playing: self.playback == Playback::Playing,
        }
    }

    /// Stop it, and why.
    fn end(&mut self, why: Error) -> Error {
        log::info!("airplay: stopping it: {why}");
        self.core.stop();
        why
    }
}

impl Session for AirPlaySession {
    fn profile(&self) -> Profile {
        self.profile.clone()
    }

    fn load(&mut self, load: &Load) -> Result<(), Error> {
        self.url = Some(load.url.clone());
        self.file = load.file;
        self.given = 0;
        self.volume = load.volume;
        self.muted = load.muted;
        self.info.duration = load.duration;
        self.give(load.autoplay, load.start)
    }

    fn play(&mut self) -> Result<(), Error> {
        if let Some(start) = self.playback.start_over() {
            return self.give(true, start);
        }
        self.core.tell(|session| session.resume())?;
        self.playback.play();
        Ok(())
    }

    fn pause(&mut self) -> Result<(), Error> {
        if self.playback.is_finished() {
            return Ok(());
        }
        self.playback = Playback::Paused;
        self.core.tell(|session| session.pause())
    }

    fn seek(&mut self, Seconds(time): Seconds) -> Result<(), Error> {
        if let Playback::Finished { start_over } = &mut self.playback {
            *start_over = Some(time);
            return Ok(());
        }
        self.core.tell(|session| session.seek(time))?;
        if self.waiting.is_some() {
            self.info.position = time;
        }
        Ok(())
    }

    fn set_volume(&mut self, volume: f32, muted: bool) -> Result<(), Error> {
        self.volume = volume;
        self.muted = muted;
        if self.url.is_none() || self.playback.is_finished() {
            return Ok(());
        }
        self.turn()
    }

    /// The playlist says what subtitles there are, and the stream server
    /// says them anew: it's given again, from where it is.
    fn set_subtitles(&mut self, _: Option<&Subtitles>) -> Result<(), Error> {
        if self.url.is_none() {
            return Ok(());
        }
        self.given += 1;
        if self.playback.is_finished() {
            return Ok(());
        }
        self.ask()?;
        if self.playback.is_finished() {
            return Ok(());
        }
        let (playing, position) = (self.playback == Playback::Playing, self.info.position);
        self.give(playing, position)
    }

    fn stop(&mut self) -> Result<(), Error> {
        self.core.stop();
        Ok(())
    }

    fn status(&mut self) -> Result<Status, Error> {
        if self.playback.is_finished() {
            // Nothing to ask once it's played to the end, but whether it's
            // gone since.
            self.core.live()?;
        } else {
            self.ask()?;
        }
        let end = self.info.duration.unwrap_or(self.info.position);
        let (state, position) = self
            .playback
            .at_end(end)
            .unwrap_or((state(self.info.state), self.info.position));
        Ok(Status {
            state,
            position: Seconds(position),
            at: None,
            duration: self.info.duration.map(Seconds),
            loaded: self.info.loaded.map(Seconds),
            speed: 1.0,
        })
    }
}

/// What a block makes of what a receiver says it's doing.
fn state(state: PlaybackState) -> State {
    match state {
        PlaybackState::Loading => State::Buffering,
        PlaybackState::Playing => State::Playing,
        PlaybackState::Paused => State::Paused,
        PlaybackState::Ended => State::Ended,
    }
}

/// The hooks AirPlay casting calls: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a test has AirPlay casting find, and keep time by.
trait Hooks {
    /// The receivers found besides those looked for: none.
    fn found(&self) -> Vec<::airplay::Device> {
        Vec::new()
    }

    /// Connect to `receiver`, verified with `credentials`, as `sender`:
    /// the session going by the system's clock.
    fn connect(
        &self,
        receiver: &::airplay::Device,
        credentials: Option<&Credentials>,
        sender: &Sender,
    ) -> ::airplay::Result<(VideoSession, Receiver<Event>)> {
        VideoSession::connect(receiver, credentials, sender)
    }

    /// The clock `session` is timed by: the system's.
    fn clock_of(_session: &VideoSession) -> Clock {
        Clock::system()
    }
}

#[cfg(test)]
#[path = "tests/airplay_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/airplay.rs"]
mod tests;
