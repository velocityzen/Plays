//! The traits and types that every casting protocol implements.
//!
//! A [`Target`] finds the devices of one protocol and connects to them. A
//! [`Session`] controls one device, which plays what the stream server serves.
//! Each protocol has an adapter that implements these traits with the crate of
//! the protocol.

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

/// The time between two requests for the position of a device, while a picture
/// here follows its sound.
pub const FOLLOW_POLL: Duration = Duration::from_millis(100);

impl Protocol {
    /// Returns `true` if the devices of this protocol play the media
    /// themselves, as another Plays does.
    ///
    /// These devices get the media as it is (`Profile::is_player`). They can
    /// play at another speed and step through frames.
    pub const fn plays_itself(self) -> bool {
        matches!(self, Self::Plays)
    }
}

/// The kind of media that a device plays.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shows {
    /// Pictures and sound. This is a TV, or a stick in a TV.
    Video,
    /// Only sound, including the sound of a video. This is a speaker.
    Sound,
    /// Only songs, and not the sound of a video. This is a music player.
    Music,
}

impl Shows {
    /// Returns `true` if the device can play a file that holds `holds`.
    pub fn takes(self, holds: Holds) -> bool {
        match self {
            Self::Video => true,
            Self::Sound => holds != Holds::Picture,
            Self::Music => holds == Holds::Music,
        }
    }
}

/// What a file holds, as far as it is known. This decides which devices can
/// play it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Holds {
    /// Only sound, with an end. This is a song.
    Music,
    /// A picture without sound.
    Picture,
    /// A picture with sound, or sound without an end. Also a file whose
    /// content is not known yet.
    Any,
}

impl Holds {
    /// Returns what the file that `info` describes holds. The result for
    /// `None` is [`Any`](Self::Any).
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
    /// The protocol of the device, which is also the protocol of its target.
    pub kind: Protocol,
    /// The id of the device, which is unique within its protocol. It stays the
    /// same if the address changes.
    pub id: String,
    pub name: String,
    pub shows: Shows,
    /// The address of the device. A link-local address includes its zone.
    ///
    /// The stream server uses it to choose a URL on the network of the device.
    pub address: SocketAddr,
}

impl Device {
    /// Returns `true` if both are the same device, even if the name or the
    /// address changed.
    pub fn is(&self, other: &Device) -> bool {
        self.kind == other.kind && self.id == other.id
    }
}

/// A casting protocol, which finds devices and connects to them.
pub trait Target: Send + Sync {
    /// Returns the protocol. The devices have the same value as their
    /// [`kind`](Device::kind).
    fn kind(&self) -> Protocol;

    /// Returns the devices found so far.
    ///
    /// The search continues in the background, so this does not wait for the
    /// network.
    fn devices(&self) -> Vec<Device>;

    /// Connects to a device.
    ///
    /// This waits for the network, so do not call it on the UI thread.
    fn connect(&self, device: &Device) -> Result<Box<dyn Session>, Error>;

    /// Starts to pair with a device.
    ///
    /// Call this after [`connect`](Self::connect) failed with
    /// [`Error::NeedsPin`] or [`Error::NeedsPassword`]. In the first case, the
    /// device then shows a PIN. This waits for the network, so do not call it
    /// on the UI thread.
    fn pair(&self, device: &Device) -> Result<Box<dyn Pairing>, Error> {
        Err(Error::Failed(format!("{} doesn't pair", device.name)))
    }

    /// Returns what the user must enter to pair with a device.
    fn asks(&self, _device: &Device) -> Asks {
        Asks::Pin
    }

    /// Trusts the certificate that `device` shows next, whatever it is.
    ///
    /// Call this only if the user agreed to it after
    /// [`connect`](Self::connect) failed with [`Error::Changed`].
    fn trust(&self, _device: &Device) {}

    /// Returns what `device` says that it can do. Only another Plays says
    /// this, so other protocols return `None`.
    fn capabilities(&self, _device: &Device) -> Option<Capabilities> {
        None
    }
}

/// What the user must enter to pair with a device: the PIN that it shows, or
/// its password.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Asks {
    Pin,
    Password,
}

/// A pairing in progress, which needs a PIN or a password to finish.
///
/// After it succeeds, the target stores the result and uses it for all later
/// connections.
pub trait Pairing: Send {
    /// Finishes the pairing with the PIN or the password that the user
    /// entered.
    ///
    /// This waits for the network. If the PIN or the password is wrong, it
    /// fails, and the device no longer shows the PIN. Call [`Target::pair`]
    /// again for another attempt.
    fn finish(self: Box<Self>, pin: &str) -> Result<(), Error>;
}

/// The reason that a device cannot be reached, or cannot play.
#[derive(Clone, PartialEq, Debug)]
pub enum Error {
    /// The device is gone. It is off, or not on the network.
    Gone,
    /// The device plays something else now, for example because of another
    /// app.
    Replaced,
    /// Playback was stopped on the device, for example with its remote
    /// control.
    Stopped,
    /// The device cannot play the media.
    Unplayable,
    /// The device did not start to play in time, and did not give a reason.
    NotStarted,
    /// The device cannot play a file as it is ([`Load::file`]), or did not
    /// start it in time.
    ///
    /// The session continues. Read [`Session::profile`] again, and load the
    /// media in a form that fits the new profile. Start at `from`, in seconds.
    /// Playback continues if `playing` is `true`.
    FileRefused { from: f64, playing: bool },
    /// The device must be paired first, with the PIN that it shows. Use
    /// [`Target::pair`].
    NeedsPin,
    /// The device needs its password first. Use [`Target::pair`].
    NeedsPassword,
    /// The user must enable Plays on the device first. Only a Roon Server
    /// needs this.
    NotEnabled,
    /// The device shows another certificate than in the last cast, so another
    /// device can be posing as it.
    ///
    /// Plays does not cast to it until the user trusts the new certificate
    /// ([`Target::trust`]).
    Changed,
    /// Another Plays removed its pairing with this one during the cast. Pair
    /// again to cast to it.
    Forgotten,
    /// The device refused, or sent something unexpected. The text is the
    /// reason.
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
    /// The certificate of the server at `url` in PEM format, if no certificate
    /// authority has signed it. Only another Plays gets one.
    pub certificate: Option<String>,
    pub mime: String,
    /// The `protocolInfo` of the media, which UPnP devices need.
    pub protocol_info: String,
    /// The title, the artist and the album that the device shows.
    pub tags: Tags,
    /// The cover art. It is present only if the device shows it
    /// ([`Session::shows_cover`]).
    pub cover: Option<Cover>,
    /// Whether the media is only sound. This is a song, or the sound of a
    /// video whose picture plays here.
    pub sound: bool,
    /// The duration in seconds. `None` means that the media has no end.
    pub duration: Option<f64>,
    /// Whether the media is a stream without an end. The device cannot seek in
    /// it.
    pub live: bool,
    /// The format of the segments, if the stream server makes HLS (HTTP Live
    /// Streaming) from the media.
    pub segments: Option<Segments>,
    /// Whether the device gets the original file. The stream server serves it
    /// unchanged, or the device fetches it from its own URL. This is `false`
    /// for HLS.
    pub file: bool,
    /// The position where playback starts, in seconds.
    pub start: f64,
    pub autoplay: bool,
    /// The volume of the block, from 0 to [`media::MAX_VOLUME`]. Only another
    /// Plays plays louder than 1. Any other device then plays at 1.
    pub volume: f32,
    pub muted: bool,
    pub subtitles: Option<Subtitles>,
    /// Whether the picture plays here and follows the sound of the device. The
    /// device is then asked for its position every [`FOLLOW_POLL`].
    pub picture_here: bool,
    /// Whether the media is a sound stream that starts at the position in its
    /// URL, which is the parameter `start=`.
    ///
    /// Speakers cannot seek in such a stream, and report only how long they
    /// have played it. To move to another position, load the media again with
    /// another start. Add the start to the position that the device reports.
    pub starts_at_url: bool,
    /// How to play the media, for a device that plays it itself
    /// (`Profile::is_player`). `None` for all other devices.
    pub played: Option<Box<Played>>,
    /// The id of the block that casts. It stays the same for all files that
    /// the block plays.
    pub cast_id: String,
}

/// Cover art that the stream server serves with the media.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cover {
    pub url: String,
    /// The certificate of the stream server in PEM format, if `url` uses TLS.
    pub certificate: Option<String>,
    /// Whether the picture is a PNG. If it is `false`, the picture is a JPEG.
    pub png: bool,
    /// The width and the height in pixels. `None` if they cannot be read.
    pub size: Option<(u32, u32)>,
}

impl Cover {
    /// Describes `picture`, which must be a JPEG or a PNG, and which is served
    /// at `url`.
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

/// How a device plays the media, if it plays it itself.
#[derive(Clone, PartialEq, Debug)]
pub struct Played {
    pub video: Pick,
    pub audio: Pick,
    pub subtitles: Option<PlayedSubtitles>,
    pub changes: Changes,
    /// The playback speed, where 1 is the normal speed.
    pub speed: f64,
}

/// The subtitles that a device shows, if it plays the media itself.
#[derive(Clone, PartialEq, Debug)]
pub enum PlayedSubtitles {
    /// A subtitle stream of the media, which `index` identifies. If `forced`
    /// is `true`, only its forced subtitles are shown.
    Stream { index: usize, forced: bool },
    /// The closed captions of the given `kind`, which are in the packets of
    /// the video stream with the index `video`.
    Captions { video: usize, kind: Kind },
    /// A stream of a subtitle file, which is served unchanged at `url`.
    ///
    /// If `forced` is `true`, only its forced subtitles are shown. For a SAMI
    /// file, `class` selects the paragraphs to show, for example one language.
    File {
        url: String,
        /// The certificate of the stream server in PEM format, if `url` uses
        /// TLS.
        certificate: Option<String>,
        stream: usize,
        forced: bool,
        class: Option<String>,
    },
}

/// Subtitles that the stream server serves with the media.
#[derive(Clone, PartialEq, Debug)]
pub struct Subtitles {
    /// The source of the subtitles. The URLs can stay the same when the source
    /// changes, so compare the source to find a change.
    pub source: SubtitleSource,
    pub webvtt_url: String,
    pub srt_url: String,
    /// The language as an ISO 639-2 code, as the file gives it.
    pub language: Option<String>,
    /// The name of the subtitles in the track menu of the block.
    pub name: String,
    /// The style of the subtitles in Settings, for devices that let the sender
    /// choose it.
    pub style: SubtitleStyle,
}

/// What a device does at a moment.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Status {
    pub state: State,
    /// The position in the media.
    pub position: Seconds,
    /// The time when the device was at `position`. `None` means the time of
    /// its answer.
    pub at: Option<Instant>,
    /// The duration of the media, if the device reports it.
    pub duration: Option<Seconds>,
    /// The position up to which the media is loaded, if the device reports it.
    pub loaded: Option<Seconds>,
    /// The playback speed, where 1 is the normal speed. It is 1 for a device
    /// that does not report it.
    pub speed: f64,
}

/// The playback state of a device.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// The device loads the media, or waits for more of it.
    Buffering,
    Playing,
    Paused,
    /// The media played to its end.
    Ended,
}

/// A connection to one device, which controls its playback.
///
/// Only one thread uses a session at a time. The methods can wait for the
/// network, so do not call them on the UI thread.
pub trait Session: Send {
    /// Returns the formats that the device plays. The stream server prepares
    /// the media for them.
    ///
    /// The profile can change after an [`Error::FileRefused`].
    fn profile(&self) -> Profile;

    /// Returns `true` if the device shows cover art. The stream server serves
    /// [`Load::cover`] only in this case.
    fn shows_cover(&self) -> bool {
        false
    }

    /// Loads media, and replaces what the device plays.
    fn load(&mut self, load: &Load) -> Result<(), Error>;

    /// Starts or resumes playback.
    fn play(&mut self) -> Result<(), Error>;

    /// Pauses playback.
    fn pause(&mut self) -> Result<(), Error>;

    /// Moves playback to `time`.
    fn seek(&mut self, time: Seconds) -> Result<(), Error>;

    /// Sets the volume, and whether the sound is muted. The volume has the
    /// range of [`Load::volume`].
    ///
    /// If the protocol has a separate volume for the media, this changes that
    /// one and not the volume of the device.
    fn set_volume(&mut self, volume: f32, muted: bool) -> Result<(), Error>;

    /// Shows `subtitles`, or hides them if it is `None`.
    fn set_subtitles(&mut self, subtitles: Option<&Subtitles>) -> Result<(), Error>;

    /// Changes how the device plays the media: its tracks, subtitles, picture,
    /// delays and speed.
    ///
    /// This replaces [`Load::played`]. It works only for a device that plays
    /// the media itself (`Profile::is_player`).
    fn set_played(&mut self, _played: &Played) -> Result<(), Error> {
        Err(Error::Failed("it plays only what it's served".into()))
    }

    /// Pauses, and shows the next frame, or the previous one if `forward` is
    /// `false`.
    ///
    /// This works only for a device that plays the media itself
    /// (`Profile::is_player`).
    fn step(&mut self, _forward: bool) -> Result<(), Error> {
        Err(Error::Failed("it can't step through frames".into()))
    }

    /// Returns `true` if the device can continue with another file by itself,
    /// as far as is known. See [`set_next`](Self::set_next).
    fn takes_next(&self) -> bool {
        false
    }

    /// Sets the media that the device starts by itself when the current media
    /// ends.
    ///
    /// `None` removes the media that was set before. If the device does not
    /// accept the media, the current playback continues.
    fn set_next(&mut self, _next: Option<&Load>) -> Result<(), Error> {
        Ok(())
    }

    /// Returns `true` if the device has started the media from
    /// [`set_next`](Self::set_next).
    ///
    /// It returns `true` once for each start. From then on, the session is
    /// about that media.
    fn take_went_on(&mut self) -> bool {
        false
    }

    /// Stops playback and ends the session.
    fn stop(&mut self) -> Result<(), Error>;

    /// Ends the session, but lets a device keep its state for the next file of
    /// the block.
    ///
    /// Another Plays then plays the next file in the same place. All other
    /// devices stop.
    fn pass_on(&mut self) -> Result<(), Error> {
        self.stop()
    }

    /// Returns what the device does now. Fails with [`Error::Gone`] if the
    /// device is gone.
    fn status(&mut self) -> Result<Status, Error>;
}

#[cfg(test)]
#[path = "tests/target.rs"]
mod tests;
