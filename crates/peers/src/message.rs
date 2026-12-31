//! The messages between a sender and a receiver.
//!
//! Each message is a JSON object on a line of its own. The first message of a
//! sender says who it is. After that, each request has a number, and the
//! answer has the same number. The receiver also sends events while it plays.
//!
//! These types are independent of the player. The application converts them to
//! its own types. A receiver checks each command with [`Command::checked`]
//! before it uses it.

use effects::{Effects, MAX_VOLUME};
use serde::{Deserialize, Serialize};

/// The version of the protocol that this crate uses.
pub const PROTOCOL: u32 = 1;

/// The longest delay asked for either way, in seconds.
const MAX_DELAY: f64 = 3600.0;
/// The most a receiver plays sped up or slowed down by, and subtitles'
/// times are.
pub(crate) const MAX_SPEED: f64 = 4.0;
/// The widest shape, or the narrowest as one over it, that a picture is
/// shown at or cropped to.
const MAX_SHAPE: f64 = 16.0;
/// The longest title or name kept, in characters.
const MAX_TITLE: usize = 256;
/// The longest name of a tone curve, of deblocking, of debanding or of a color
/// format, in bytes.
const MAX_WORD: usize = 32;
/// The longest class of a subtitle file's lines, in bytes.
const MAX_CLASS: usize = 64;
/// The longest certificate taken (`Load::certificate`), in bytes.
const MAX_CERTIFICATE: usize = 4096;
/// The maximum length of [`Load::cast`], in bytes.
pub const MAX_CAST: usize = 64;

/// Returns `true` if a receiver accepts `class` as the class of a subtitle
/// file.
///
/// A class must not contain control characters, and its length is limited.
pub fn takes_class(class: &str) -> bool {
    class.len() <= MAX_CLASS && !class.chars().any(char::is_control)
}

/// The choice of a video stream or an audio stream.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// The stream that the media marks as its default.
    #[default]
    Default,
    /// No stream. A receiver refuses this value. See [`Command::checked`].
    Off,
    /// The stream with this index in the media.
    Stream(u32),
}

/// The subtitles to show.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum Subtitles {
    /// A subtitle stream of the media.
    Stream {
        /// The index of the stream in the media.
        index: u32,
        /// Whether to show only the forced subtitles, which translate foreign
        /// speech and signs.
        #[serde(default)]
        forced: bool,
    },
    /// Closed captions that are part of a video stream.
    Captions {
        /// The index of the video stream.
        video: u32,
        /// Whether to show the CEA-708 captions. If it is `false`, the
        /// receiver shows the CEA-608 captions.
        #[serde(default)]
        cea708: bool,
    },
    /// A subtitle file beside the media.
    File {
        /// The address of the file.
        url: String,
        /// What its server proves itself with, as `Load::certificate`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        certificate: Option<String>,
        /// The index of the stream in the file.
        #[serde(default)]
        stream: u32,
        /// Whether to show only the forced subtitles, which translate foreign
        /// speech and signs.
        #[serde(default)]
        forced: bool,
        /// The class of the paragraphs to show, for a SAMI file. A SAMI file
        /// uses classes for its languages.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        class: Option<String>,
    },
}

/// The changes that the sender makes to the picture, the sound and the
/// subtitles.
///
/// The receiver applies them. The default value changes nothing.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Changes {
    /// The delay of the sound, in seconds. If it is negative, the sound is
    /// earlier than the picture.
    pub audio_delay: f64,
    /// The delay of the subtitles, in seconds.
    pub subtitle_delay: f64,
    /// The factor for the times of the subtitles. It is applied before the
    /// delay.
    pub subtitle_speed: f64,
    /// The number of clockwise quarter turns, from 0 to 3. The turns are
    /// applied after the rotation of the media and after the mirroring.
    pub turns: u8,
    /// Whether left and right are swapped. This is applied before the turns.
    pub mirrored: bool,
    /// The aspect ratio (width divided by height) of the decoded picture.
    /// `None` keeps the ratio of the media.
    pub aspect: Option<f64>,
    /// The aspect ratio to crop the turned picture to, around its center.
    ///
    /// The value 0 removes the black bars of each shot, based on the metadata
    /// of Dolby Vision. `None` does not crop.
    pub crop: Option<f64>,
    /// Whether to use the brightness curves in the HDR metadata of the video,
    /// if it has them.
    pub own_curves: bool,
    /// The name of the tone curve for all other HDR video. If it is empty, the
    /// receiver uses its own setting.
    pub tone_curve: String,
    /// Whether to deinterlace interlaced video.
    pub deinterlace: bool,
    /// The name of the deblocking level. If it is empty, the receiver uses its
    /// own setting.
    pub deblock: String,
    /// The name of the debanding level. If it is empty, the receiver uses its
    /// own setting.
    pub deband: String,
    /// The name of the color format that the video is read as. If it is empty,
    /// the receiver uses the label of the video.
    pub colors: String,
    /// The sound effects that are on.
    pub effects: Effects,
    /// The loudness of the audio stream that plays, if the sender knows it.
    /// The receiver cannot measure a file that comes over the network.
    pub loudness: Option<Loudness>,
}

/// How loud an audio stream of the media is.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Loudness {
    /// The index of the stream in the media.
    pub stream: u32,
    /// The loudness in LUFS.
    pub lufs: f32,
}

impl Default for Changes {
    fn default() -> Self {
        Self {
            audio_delay: 0.0,
            subtitle_delay: 0.0,
            subtitle_speed: 1.0,
            turns: 0,
            mirrored: false,
            aspect: None,
            crop: None,
            own_curves: true,
            tone_curve: String::new(),
            deinterlace: false,
            deblock: String::new(),
            deband: String::new(),
            colors: String::new(),
            effects: Effects::default(),
            loudness: None,
        }
    }
}

/// A cover image, which the receiver fetches. It must be a JPEG or a PNG file.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Cover {
    /// The address of the image, with the scheme `http` or `https`.
    pub url: String,
    /// The certificate of the server. See [`Load::certificate`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
}

/// The media to play, and how to play it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Load {
    /// The address of the media. Its scheme must be one that Plays can play.
    pub url: String,
    /// The certificate of the server at [`url`](Self::url), in PEM format.
    ///
    /// If it is set, the receiver accepts only this certificate. If it is
    /// `None`, the certificate must come from an authority that the computer
    /// of the receiver trusts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
    /// The title of the media.
    #[serde(default)]
    pub title: String,
    /// The artist of the media.
    #[serde(default)]
    pub artist: Option<String>,
    /// The album that the media is on.
    #[serde(default)]
    pub album: Option<String>,
    /// The artist of the album.
    #[serde(default)]
    pub album_artist: Option<String>,
    /// The cover image. The receiver shows it if the media has no cover of its
    /// own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Cover>,
    /// The position where playback starts, in seconds.
    #[serde(default)]
    pub start: f64,
    /// Whether playback starts immediately. If it is `false`, the media is
    /// loaded and paused.
    #[serde(default = "yes")]
    pub autoplay: bool,
    /// The volume, from 0.0 to [`MAX_VOLUME`]. 1.0 is the volume of the media.
    #[serde(default = "full")]
    pub volume: f32,
    /// Whether the sound is muted.
    #[serde(default)]
    pub muted: bool,
    /// The playback speed. The normal speed is 1.0.
    #[serde(default = "own_speed")]
    pub speed: f64,
    /// The video stream to play.
    #[serde(default)]
    pub video: Pick,
    /// The audio stream to play.
    #[serde(default)]
    pub audio: Pick,
    /// The subtitles to show, if any.
    #[serde(default)]
    pub subtitles: Option<Subtitles>,
    /// The changes to the picture, the sound and the subtitles.
    #[serde(default)]
    pub changes: Changes,
    /// The id of the block in the sender that casts this media. A block is one
    /// player in a window of Plays.
    ///
    /// Media with the same id plays in the same block of the receiver. If the
    /// id is empty, the media gets a block of its own. Use [`cast_id`] to
    /// create an id.
    #[serde(default)]
    pub cast: String,
}

/// Creates a random id for [`Load::cast`].
pub fn cast_id() -> String {
    let bytes: [u8; 16] = rand::random();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn yes() -> bool {
    true
}

fn full() -> f32 {
    1.0
}

fn own_speed() -> f64 {
    1.0
}

impl Load {
    /// Creates a request that plays `url` from its start, without changes.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            certificate: None,
            title: String::new(),
            artist: None,
            album: None,
            album_artist: None,
            cover: None,
            start: 0.0,
            autoplay: true,
            volume: 1.0,
            muted: false,
            speed: 1.0,
            video: Pick::Default,
            audio: Pick::Default,
            subtitles: None,
            changes: Changes::default(),
            cast: String::new(),
        }
    }
}

/// A request from a sender to a receiver.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Command {
    /// Load this media, and replace the current media.
    Load(Box<Load>),
    /// Start or resume playback.
    Play,
    /// Pause playback.
    Pause,
    /// Move to another position.
    Seek {
        /// The new position, in seconds.
        time: f64,
    },
    /// Change the playback speed.
    Speed {
        /// The new speed. The normal speed is 1.0.
        speed: f64,
    },
    /// Pause, and move by one frame.
    Step {
        /// Whether to show the next frame. If it is `false`, the receiver
        /// shows the previous frame.
        forward: bool,
    },
    /// Change the volume.
    Volume {
        /// The new volume, from 0.0 to [`MAX_VOLUME`].
        volume: f32,
        /// Whether the sound is muted.
        muted: bool,
    },
    /// Change the streams that play.
    Tracks {
        /// The new video stream.
        video: Pick,
        /// The new audio stream.
        audio: Pick,
    },
    /// Change the subtitles.
    Subtitles {
        /// The new subtitles, or `None` to hide them.
        subtitles: Option<Subtitles>,
    },
    /// Change how the picture, the sound and the subtitles are shown.
    Changes(Changes),
    /// Report the current status.
    Status,
    /// Stop playback and end the cast.
    Stop,
}

impl Command {
    /// Makes sure that a receiver can safely use this command.
    ///
    /// Titles and names that are too long are cut.
    ///
    /// # Errors
    ///
    /// Returns the reason in these cases:
    ///
    /// - An address does not have an accepted scheme. Media must come from the
    ///   network, and subtitles must use `http` or `https`.
    /// - A number is not finite or is out of range.
    /// - The video stream or the audio stream is [`Pick::Off`].
    pub fn checked(self) -> Result<Self, String> {
        match self {
            Self::Load(load) => Ok(Self::Load(Box::new(checked_load(*load)?))),
            Self::Seek { time } => {
                at_or_past_start(time, "a time")?;
                Ok(Self::Seek { time })
            }
            Self::Speed { speed } => {
                played_speed_checked(speed)?;
                Ok(Self::Speed { speed })
            }
            Self::Volume { volume, muted } => {
                volume_checked(volume)?;
                Ok(Self::Volume { volume, muted })
            }
            Self::Subtitles { subtitles } => {
                subtitles_checked(subtitles.as_ref())?;
                Ok(Self::Subtitles { subtitles })
            }
            Self::Changes(changes) => checked_changes(changes).map(Self::Changes),
            Self::Tracks { video, audio } => {
                played_checked(video, audio)?;
                Ok(Self::Tracks { video, audio })
            }
            command
            @ (Self::Play | Self::Pause | Self::Step { .. } | Self::Status | Self::Stop) => {
                Ok(command)
            }
        }
    }
}

fn checked_load(mut load: Load) -> Result<Load, String> {
    stream_url(&load.url)?;
    certificate_checked(load.certificate.as_deref(), &load.url)?;
    at_or_past_start(load.start, "a start")?;
    volume_checked(load.volume)?;
    played_speed_checked(load.speed)?;
    subtitles_checked(load.subtitles.as_ref())?;
    if let Some(cover) = &load.cover {
        web_url(&cover.url)?;
        certificate_checked(cover.certificate.as_deref(), &cover.url)?;
    }
    played_checked(load.video, load.audio)?;
    load.title = shown(&load.title, MAX_TITLE);
    for tag in [&mut load.artist, &mut load.album, &mut load.album_artist] {
        let text = tag.take().map(|text| shown(&text, MAX_TITLE));
        *tag = text.filter(|text| !text.is_empty());
    }
    load.changes = checked_changes(load.changes)?;
    if load.cast.len() > MAX_CAST {
        return Err(format!("a cast id of {} bytes", load.cast.len()));
    }
    Ok(load)
}

/// Whether a receiver plays at `speed`: no more than `MAX_SPEED` times
/// faster or slower than its own.
fn played_speed_checked(speed: f64) -> Result<(), String> {
    if speed.is_finite() && (1.0 / MAX_SPEED..=MAX_SPEED).contains(&speed) {
        return Ok(());
    }
    Err(format!("played {speed} times as fast"))
}

/// Whether a receiver can play the picture and the sound as `video` and
/// `audio` pick them: neither off, as a receiver can't turn them off.
fn played_checked(video: Pick, audio: Pick) -> Result<(), String> {
    for (pick, what) in [(video, "the picture"), (audio, "the sound")] {
        if pick == Pick::Off {
            return Err(format!("{what} can't be turned off"));
        }
    }
    Ok(())
}

fn checked_changes(changes: Changes) -> Result<Changes, String> {
    for (delay, what) in [
        (changes.audio_delay, "a sound delay"),
        (changes.subtitle_delay, "a subtitle delay"),
    ] {
        if !(delay.is_finite() && delay.abs() <= MAX_DELAY) {
            return Err(format!("{what} of {delay} seconds"));
        }
    }
    let speed = changes.subtitle_speed;
    if !(speed.is_finite() && (1.0 / MAX_SPEED..=MAX_SPEED).contains(&speed)) {
        return Err(format!("subtitles sped up {speed} times"));
    }
    if changes.turns > 3 {
        return Err(format!("{} quarter turns", changes.turns));
    }
    // A crop of 0 cuts the bars.
    let crop = changes.crop.filter(|&crop| crop != 0.0);
    for shape in [changes.aspect, crop].into_iter().flatten() {
        if !(shape.is_finite() && (1.0 / MAX_SHAPE..=MAX_SHAPE).contains(&shape)) {
            return Err(format!("a picture's shape of {shape}"));
        }
    }
    for word in [
        &changes.tone_curve,
        &changes.deblock,
        &changes.deband,
        &changes.colors,
    ] {
        word_checked(word)?;
    }
    if let Some(Loudness { lufs, .. }) = changes.loudness
        && !lufs.is_finite()
    {
        return Err(format!("a loudness of {lufs} LUFS"));
    }
    Ok(changes)
}

/// Whether `word` names a setting or a curve as a receiver takes it:
/// letters, digits, `_` and `-`, a few of them.
fn word_checked(word: &str) -> Result<(), String> {
    let letter = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    if word.len() > MAX_WORD || !word.bytes().all(letter) {
        return Err(format!("a setting called {word:?}"));
    }
    Ok(())
}

/// Whether `url` is one a receiver opens: a stream at a scheme Plays
/// streams from (`file_types::STREAM_SCHEMES`), never a file.
fn stream_url(url: &str) -> Result<(), String> {
    if !of_a_host(url, file_types::STREAM_SCHEMES) {
        return Err(format!("only network streams are played, not {url:?}"));
    }
    Ok(())
}

/// Whether `url` is one a receiver fetches subtitles or a cover from:
/// `http` or `https`.
fn web_url(url: &str) -> Result<(), String> {
    if !of_a_host(url, &["http", "https"]) {
        return Err(format!("only http and https URLs are fetched, not {url:?}"));
    }
    Ok(())
}

/// Whether `certificate`, if there's one, is one a receiver takes for the
/// server at `url`: one certificate as PEM, for an `https` URL.
fn certificate_checked(certificate: Option<&str>, url: &str) -> Result<(), String> {
    let Some(certificate) = certificate else {
        return Ok(());
    };
    if !of_a_host(url, &["https"]) {
        return Err(format!("a certificate for {url:?}, which isn't https"));
    }
    let base64 = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'\n');
    let inside = certificate
        .strip_prefix("-----BEGIN CERTIFICATE-----\n")
        .and_then(|rest| rest.strip_suffix("\n-----END CERTIFICATE-----\n"));
    if certificate.len() > MAX_CERTIFICATE
        || !inside.is_some_and(|inside| !inside.is_empty() && inside.bytes().all(base64))
    {
        return Err("a certificate that isn't one".into());
    }
    Ok(())
}

/// Whether `url` is at one of `schemes`, of any case, with a host, and no
/// space or control character in it.
fn of_a_host(url: &str, schemes: &[&str]) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    schemes
        .iter()
        .any(|taken| scheme.eq_ignore_ascii_case(taken))
        && !host.is_empty()
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn at_or_past_start(time: f64, what: &str) -> Result<(), String> {
    if time.is_finite() && time >= 0.0 {
        Ok(())
    } else {
        Err(format!("{what} of {time} seconds"))
    }
}

fn volume_checked(volume: f32) -> Result<(), String> {
    if (0.0..=MAX_VOLUME).contains(&volume) {
        Ok(())
    } else {
        Err(format!("a volume of {volume}"))
    }
}

fn subtitles_checked(subtitles: Option<&Subtitles>) -> Result<(), String> {
    match subtitles {
        Some(Subtitles::File {
            url,
            certificate,
            class,
            ..
        }) => {
            web_url(url)?;
            certificate_checked(certificate.as_deref(), url)?;
            match class {
                Some(class) if !takes_class(class) => {
                    Err(format!("subtitles of a class called {class:?}"))
                }
                _ => Ok(()),
            }
        }
        Some(Subtitles::Stream { .. } | Subtitles::Captions { .. }) | None => Ok(()),
    }
}

/// The longest name or version a Plays is shown by, in characters.
pub(crate) const MAX_NAME: usize = 64;

/// `text` as it's shown, at most `most` characters, with no space after
/// where it's cut.
pub(crate) fn shown(text: &str, most: usize) -> String {
    let cut: String = network::shown_name(text).chars().take(most).collect();
    cut.trim_end().to_owned()
}

/// The playback state of a receiver.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The receiver opens the media, or waits for more data.
    Buffering,
    /// The media is playing.
    Playing,
    /// The media is paused.
    Paused,
    /// The media played to its end.
    Ended,
}

/// The playback status of a receiver.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Status {
    /// The playback state.
    pub state: State,
    /// The position in the media, in seconds.
    pub position: f64,
    /// The duration of the media, in seconds, if it is known.
    #[serde(default)]
    pub duration: Option<f64>,
    /// The playback speed. The normal speed is 1.0.
    #[serde(default = "own_speed")]
    pub speed: f64,
}

/// Something that happened on the receiver.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    /// The media played to its end. The cast continues, so the sender can load
    /// other media or seek.
    Ended,
    /// The window on the receiver was closed. The cast is over.
    Stopped,
    /// The receiver plays something else now. The cast is over.
    Replaced,
    /// The receiver cannot play the media. Contains the reason. The cast is
    /// over.
    Failed(String),
    /// The connection to the receiver ended. The cast is over.
    Gone,
    /// The receiver removed the pairing with this sender. The cast is over,
    /// and the sender must pair again.
    Forgotten,
}

/// A request: its number, and what's asked.
#[derive(Serialize, Deserialize)]
pub(crate) struct Request<C> {
    pub id: u64,
    #[serde(flatten)]
    pub command: C,
}

/// What a sender says first, proven as the sender paired by pair-verify:
/// who it is, to cast; or that it's to be forgotten, as it forgot the
/// receiver.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub(crate) enum Opening {
    Hello { name: String, version: String },
    Forget,
}

/// What a receiver says: an answer to a request, by its number, or what
/// happened.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "said", rename_all = "snake_case")]
pub(crate) enum Said {
    Done {
        re: u64,
    },
    Status {
        re: u64,
        status: Status,
    },
    Refused {
        re: u64,
        why: String,
    },
    Ended,
    Stopped,
    Replaced,
    Failed {
        why: String,
    },
    /// It forgot the sender: the connection ends.
    Forgot,
}

impl Said {
    /// The request it answers, if it's an answer.
    pub fn answers(&self) -> Option<u64> {
        match self {
            Self::Done { re } | Self::Status { re, .. } | Self::Refused { re, .. } => Some(*re),
            Self::Ended | Self::Stopped | Self::Replaced | Self::Failed { .. } | Self::Forgot => {
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/message_properties.rs"]
pub(crate) mod properties;
#[cfg(test)]
#[path = "tests/message.rs"]
mod tests;
