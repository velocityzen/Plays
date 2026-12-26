//! What Plays asks of a casting protocol: finding devices, and playing on
//! one what the stream server serves. Each protocol's crate is adapted to
//! these traits.

use std::fmt;
use std::io::Cursor;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use peers::Capabilities;
use stream_server::{Pick, Profile, Segments, SubtitleSource};
use subtitles::captions::Kind;

use super::link::Changes;
pub use crate::settings::Protocol;
use crate::settings::SubtitleStyle;
use crate::time::Seconds;
use media::Tags;
use media::decoder::MediaInfo;

/// How often a device is asked where it is while a picture here follows
/// its sound.
pub const FOLLOW_POLL: Duration = Duration::from_millis(100);

impl Protocol {
    /// Whether its devices play the media themselves, as another Plays
    /// does (`Profile::player`): they play at the speed they're told, and
    /// step through frames.
    pub const fn plays_itself(self) -> bool {
        matches!(self, Self::Plays)
    }
}

/// What a device shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shows {
    /// Pictures and sound: a TV, or a stick in one.
    Video,
    /// Sound only: a speaker.
    Sound,
    /// Songs only: a music player, given no video's sound.
    Music,
}

impl Shows {
    /// Whether it's offered a file that holds what `holds` says.
    pub fn takes(self, holds: Holds) -> bool {
        match self {
            Self::Video => true,
            Self::Sound => holds != Holds::Picture,
            Self::Music => holds == Holds::Music,
        }
    }
}

/// What a file holds, as far as it's known, for which devices play it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Holds {
    /// Sound alone, that ends: a song.
    Music,
    /// A picture with no sound.
    Picture,
    /// Both, sound with no end, or what's not known yet.
    Any,
}

impl Holds {
    pub fn of(info: Option<&MediaInfo>) -> Self {
        match info {
            Some(info) if !info.has_audio => Self::Picture,
            Some(info) if !info.has_video && !info.live => Self::Music,
            _ => Self::Any,
        }
    }
}

/// A device found on the network.
#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    /// Its protocol, which is its target's.
    pub kind: Protocol,
    /// Its id among its protocol's devices, which stays as its address
    /// changes.
    pub id: String,
    pub name: String,
    pub shows: Shows,
    /// Where it is, in its zone where it's link-local, for the stream
    /// server to give it a URL on the network it is on.
    pub address: SocketAddr,
}

impl Device {
    /// The same device, whatever its name or address now.
    pub fn is(&self, other: &Device) -> bool {
        self.kind == other.kind && self.id == other.id
    }
}

/// A protocol: the devices it finds, and how to reach them.
pub trait Target: Send + Sync {
    /// Its protocol, which its devices have as their `kind`.
    fn kind(&self) -> Protocol;

    /// The devices found so far. Finding them goes on in the background,
    /// so this only says what has been found.
    fn devices(&self) -> Vec<Device>;

    /// Connect to one of its devices. Waits on the network, so not for the
    /// UI thread.
    fn connect(&self, device: &Device) -> Result<Box<dyn Session>, Error>;

    /// Start pairing with a device whose `connect` said `Error::NeedsPin`,
    /// which has it show a PIN, or `Error::NeedsPassword`. Waits on the
    /// network too.
    fn pair(&self, device: &Device) -> Result<Box<dyn Pairing>, Error> {
        Err(Error::Failed(format!("{} doesn't pair", device.name)))
    }

    /// What pairing with `device` asks for.
    fn asks(&self, _device: &Device) -> Asks {
        Asks::Pin
    }

    /// Take whatever certificate `device` shows next, as the user said to
    /// once `connect` failed as `Error::Changed`.
    fn trust(&self, _device: &Device) {}

    /// What `device` says it can do, where it says: another Plays does.
    fn capabilities(&self, _device: &Device) -> Option<Capabilities> {
        None
    }
}

/// What pairing with a device asks for: the PIN it shows, or its password.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Asks {
    Pin,
    Password,
}

/// Pairing with a device, which shows a PIN, or asks for its password:
/// finished with it, the target keeps what pairing left, and connects with
/// that from then on.
pub trait Pairing: Send {
    /// Waits on the network. A wrong PIN fails, and the device shows no
    /// PIN any more: pairing starts again for another. A wrong password
    /// fails, and pairing starts again too.
    fn finish(self: Box<Self>, pin: &str) -> Result<(), Error>;
}

/// What a device says went wrong.
#[derive(Clone, PartialEq, Debug)]
pub enum Error {
    /// It's gone: turned off, or off the network.
    Gone,
    /// It plays something else now, as from its remote or another app.
    Replaced,
    /// It was stopped there, from its remote or another app.
    Stopped,
    /// It couldn't play the media.
    Unplayable,
    /// It didn't start playing the media in time, saying nothing of why.
    NotStarted,
    /// It couldn't play a file as it is (`Load::file`), or didn't start it
    /// in time, and goes on: it's to be given the media as
    /// `Session::profile` now says, from `from` seconds, played as
    /// `playing` says.
    FileRefused { from: f64, playing: bool },
    /// It needs to be paired with the PIN it shows first (`Target::pair`).
    NeedsPin,
    /// It asks for its password first (`Target::pair`).
    NeedsPassword,
    /// The user is to let Plays in there first: a Roon Server.
    NotEnabled,
    /// It shows another certificate than when Plays last played on it, so
    /// it may be something else posing as it: not played on till the user
    /// trusts it (`Target::trust`).
    Changed,
    /// Another Plays forgot this one as it cast there: it pairs with the
    /// PIN shown again to cast to it.
    Forgotten,
    /// It refused, or said something unexpected.
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone => f.write_str("it can't be reached"),
            Self::Replaced => f.write_str("it plays something else now"),
            Self::Stopped => f.write_str("it was stopped there"),
            Self::Unplayable => f.write_str("it can't play this"),
            Self::NotStarted => f.write_str("it didn't start playing"),
            Self::FileRefused { .. } => f.write_str("it can't play the file as it is"),
            Self::NeedsPin => f.write_str("it needs to be paired with the PIN it shows"),
            Self::NeedsPassword => f.write_str("it asks for its password"),
            Self::NotEnabled => {
                f.write_str("enable Plays in Roon first, in its Settings → Extensions")
            }
            Self::Changed => {
                f.write_str("it shows another certificate than when Plays last played on it")
            }
            Self::Forgotten => f.write_str("it forgot this Plays"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// Media for a device to play, as the stream server serves it.
#[derive(Clone, PartialEq, Debug)]
pub struct Load {
    pub url: String,
    /// What the stream server proves itself with at `url`, where it serves
    /// that over TLS (`Cast::certificate_of`).
    pub certificate: Option<String>,
    pub mime: String,
    /// UPnP's `protocolInfo` for it.
    pub protocol_info: String,
    /// What the device shows of it.
    pub tags: Tags,
    /// Its cover art, where the device shows it (`Session::shows_cover`).
    pub cover: Option<Cover>,
    /// Sound with no picture: a song, or what a picture here is heard as.
    pub sound: bool,
    /// In seconds, when it has an end.
    pub duration: Option<f64>,
    /// A stream with no end, which can't seek.
    pub live: bool,
    /// For HLS this computer makes, what its segments are.
    pub segments: Option<Segments>,
    /// A file as it is: served unchanged, or fetched by its own URL, but
    /// not HLS.
    pub file: bool,
    /// Where to start, in seconds.
    pub start: f64,
    pub autoplay: bool,
    /// The block's volume, 0 to 1.
    pub volume: f32,
    pub muted: bool,
    pub subtitles: Option<Subtitles>,
    /// The picture plays here, following the device's sound: it's asked
    /// where it is every `FOLLOW_POLL`.
    pub picture_here: bool,
    /// A stream of the sound alone this computer makes, which starts where
    /// `start=` in its URL says. Speakers can't seek in it (they say it's
    /// an illegal seek target) and say how long it is as how much they have
    /// played, so a device is given it from where it's to start, again to
    /// go elsewhere, and says where it is from there.
    pub starts_at_url: bool,
    /// For a device that plays the media itself (`Profile::player`): which
    /// of its tracks to play, with what subtitles, and what's done to it,
    /// all of which it does there.
    pub played: Option<Box<Played>>,
    /// Which block casts it (`Request::cast_id`): the same for each file
    /// the block plays.
    pub cast_id: String,
}

/// Cover art served beside the media.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cover {
    pub url: String,
    /// As `Load::certificate`.
    pub certificate: Option<String>,
    /// A PNG, else a JPEG.
    pub png: bool,
    /// Its width and height in pixels, where they can be read.
    pub size: Option<(u32, u32)>,
}

impl Cover {
    /// `picture`, a JPEG or a PNG, served at `url`, over TLS with
    /// `certificate` where there's one.
    pub fn served(picture: &[u8], url: String, certificate: Option<String>) -> Self {
        let format = image::guess_format(picture).ok();
        Self {
            url,
            certificate,
            png: format == Some(image::ImageFormat::Png),
            size: format.and_then(|format| {
                image::ImageReader::with_format(Cursor::new(picture), format)
                    .into_dimensions()
                    .ok()
            }),
        }
    }
}

/// How a device that plays the media itself is to play it.
#[derive(Clone, PartialEq, Debug)]
pub struct Played {
    pub video: Pick,
    pub audio: Pick,
    pub subtitles: Option<PlayedSubtitles>,
    pub changes: Changes,
    /// How fast it plays: 1 at its own speed.
    pub speed: f64,
}

/// Subtitles a device that plays the media itself shows.
#[derive(Clone, PartialEq, Debug)]
pub enum PlayedSubtitles {
    /// A subtitle stream of the media, by its index: its forced events
    /// alone where `forced`.
    Stream { index: usize, forced: bool },
    /// The captions of `kind` the packets of the media's video stream
    /// `video` carry.
    Captions { video: usize, kind: Kind },
    /// A stream of a subtitle file served as it is beside the media, at
    /// `url`: its forced events alone where `forced`, and of a SAMI file,
    /// the class of the paragraphs to show.
    File {
        url: String,
        /// As `Load::certificate`.
        certificate: Option<String>,
        stream: usize,
        forced: bool,
        class: Option<String>,
    },
}

/// Subtitles served beside the media.
#[derive(Clone, PartialEq, Debug)]
pub struct Subtitles {
    /// Where they come from: the same at the same URLs, else others.
    pub source: SubtitleSource,
    pub webvtt_url: String,
    pub srt_url: String,
    /// ISO 639-2, as the file has it.
    pub language: Option<String>,
    /// What the block's track menu calls them.
    pub name: String,
    /// How Settings say subtitles look, for devices that draw them as told.
    pub style: SubtitleStyle,
}

/// What a device is doing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Status {
    pub state: State,
    /// Where it is in the media.
    pub position: Seconds,
    /// When it was there, where it says; otherwise it was there as it
    /// answered.
    pub at: Option<Instant>,
    /// How long the media is, when the device says.
    pub duration: Option<Seconds>,
    /// How far into the media it's loaded on from where it is, when it
    /// says.
    pub loaded: Option<Seconds>,
    /// How fast it plays: 1 at its own speed, as a device that says
    /// nothing of it plays.
    pub speed: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// Getting the media, or waiting for more of it.
    Buffering,
    Playing,
    Paused,
    /// Played to the end.
    Ended,
}

/// Control of one device, from one thread at a time.
pub trait Session: Send {
    /// What the device plays, for the stream server to serve it that way.
    fn profile(&self) -> Profile;

    /// Whether it shows the cover art of what it's given to play
    /// (`Load::cover`), which is served only then.
    fn shows_cover(&self) -> bool {
        false
    }

    fn load(&mut self, load: &Load) -> Result<(), Error>;

    fn play(&mut self) -> Result<(), Error>;

    fn pause(&mut self) -> Result<(), Error>;

    fn seek(&mut self, time: Seconds) -> Result<(), Error>;

    /// The block's volume, 0 to 1. Where the protocol has a volume for the
    /// media apart from the device's own, it is that one.
    fn set_volume(&mut self, volume: f32, muted: bool) -> Result<(), Error>;

    /// Show these subtitles, or none.
    fn set_subtitles(&mut self, subtitles: Option<&Subtitles>) -> Result<(), Error>;

    /// For a device that plays the media itself (`Profile::player`):
    /// play it as `played` says from now on, its tracks, subtitles,
    /// changes and speed, as `Load::played` said at first.
    fn set_played(&mut self, _played: &Played) -> Result<(), Error> {
        Err(Error::Failed("it plays only what it's served".into()))
    }

    /// For a device that plays the media itself (`Profile::player`):
    /// pause, and show the next frame, or the one before where not
    /// `forward`.
    fn step(&mut self, _forward: bool) -> Result<(), Error> {
        Err(Error::Failed("it can't step through frames".into()))
    }

    /// Whether it can go on to another file by itself (`set_next`), as far
    /// as is known.
    fn takes_next(&self) -> bool {
        false
    }

    /// Have it go on to `next`, from its start, by itself once what it
    /// plays ends; or, with none, not to go on to what it was given to
    /// before. One that turns out not to take it plays on as it does.
    fn set_next(&mut self, _next: Option<&Load>) -> Result<(), Error> {
        Ok(())
    }

    /// Whether it went on to what `set_next` gave it, as heard by now: once
    /// for each. That's what it plays from then on.
    fn went_on(&mut self) -> bool {
        false
    }

    /// Stop playing. The session ends here.
    fn stop(&mut self) -> Result<(), Error>;

    /// End the session, the device left as it is for the block's next
    /// file, which it plays in the same place: another Plays does. Others
    /// stop.
    fn pass_on(&mut self) -> Result<(), Error> {
        self.stop()
    }

    /// What it is doing now; `Error::Gone` once it's gone.
    fn status(&mut self) -> Result<Status, Error>;
}

#[cfg(test)]
#[path = "tests/target.rs"]
mod tests;
