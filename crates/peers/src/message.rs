//! What goes over the control channel once it's sealed: a JSON object a
//! line. The sender asks, each request numbered (`id`), and says who it
//! is first (`hello`). The receiver answers each by its number (`re`),
//! and tells what happens as it plays. These are plain types, which the
//! app maps its own to. A receiver acts only on what it's asked once it's
//! checked (`Command::checked`).

use serde::{Deserialize, Serialize};

/// The version of the protocol spoken here.
pub const PROTOCOL: u32 = 1;

/// The longest delay asked for either way, in seconds.
const MOST_DELAY: f64 = 3600.0;
/// The most a receiver plays sped up or slowed down by, and subtitles'
/// times are.
pub(crate) const MOST_SPEED: f64 = 4.0;
/// The widest shape, or the narrowest as one over it, that a picture is
/// shown at or cropped to.
const MOST_SHAPE: f64 = 16.0;
/// The longest title or name kept, in characters.
const MOST_TITLE: usize = 256;
/// The longest name of a tone curve or of deblocking, in bytes.
const MOST_WORD: usize = 32;
/// The longest class of a subtitle file's lines, in bytes.
const MOST_CLASS: usize = 64;
/// The longest certificate taken (`Load::certificate`), in bytes.
const MOST_CERTIFICATE: usize = 4096;
/// The longest id of a sender block's casts (`Load::cast`), in bytes.
pub const MOST_CAST: usize = 64;

/// Whether a receiver takes `class` as the class of a subtitle file's
/// lines to show: as the file names it, with any characters but control
/// ones, `MOST_CLASS` bytes at most.
pub fn takes_class(class: &str) -> bool {
    class.len() <= MOST_CLASS && !class.chars().any(char::is_control)
}

/// Which stream of a kind plays.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// The one the media marks to play, as the receiver picks it.
    #[default]
    Default,
    /// None. A receiver refuses it (`Command::checked`): it plays the
    /// picture and the sound while there are any.
    Off,
    /// This one, by its index in the media.
    Stream(u32),
}

/// Subtitles to show.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum Subtitles {
    /// A subtitle stream of the media, by its index: its forced events
    /// alone where `forced`.
    Stream {
        index: u32,
        #[serde(default)]
        forced: bool,
    },
    /// The captions the packets of the media's video stream `video` carry:
    /// CEA-708's where `cea708`, else CEA-608's.
    Captions {
        video: u32,
        #[serde(default)]
        cea708: bool,
    },
    /// A stream of a subtitle file beside the media, at `url`: its forced
    /// events alone where `forced`, and of a SAMI file, the class of the
    /// paragraphs to show.
    File {
        url: String,
        /// What its server proves itself with, as `Load::certificate`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        certificate: Option<String>,
        #[serde(default)]
        stream: u32,
        #[serde(default)]
        forced: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        class: Option<String>,
    },
}

/// What the block cast changed of how it plays, which the receiver does
/// itself. Left out, each is as the media has it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Changes {
    /// Seconds the sound is held back; before the picture where it's less
    /// than 0.
    pub audio_delay: f64,
    /// Seconds the subtitles are held back.
    pub subtitle_delay: f64,
    /// What the subtitles' times are multiplied by, before their delay.
    pub subtitle_speed: f64,
    /// Quarter turns clockwise, 0 to 3, after mirroring: the viewer's,
    /// after the media's own.
    pub turns: u8,
    /// Mirrored left to right, before it's turned.
    pub mirrored: bool,
    /// The width over height to show the picture at, as decoded, instead
    /// of its own.
    pub aspect: Option<f64>,
    /// The shape to crop the turned picture to, centered; 0 to cut the
    /// bars around each shot's picture, as Dolby Vision's level 5 gives
    /// them.
    pub crop: Option<f64>,
    /// Whether HDR is fitted to the screen by the video's own curves where
    /// it has them.
    pub own_curves: bool,
    /// The tone curve HDR is fitted by otherwise, by its name; empty for
    /// the receiver's own.
    pub tone_curve: String,
    /// Whether interlaced frames are deinterlaced.
    pub deinterlace: bool,
    /// How frames are deblocked, by its name; empty for the receiver's
    /// own.
    pub deblock: String,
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
        }
    }
}

/// Cover art: a JPEG or a PNG the receiver fetches at an `http` or `https`
/// URL.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Cover {
    pub url: String,
    /// What its server proves itself with, as `Load::certificate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
}

/// What to play, and how.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Load {
    /// Where the receiver plays it from: a network stream's URL at a scheme
    /// Plays plays (`file_types::STREAM_SCHEMES`).
    pub url: String,
    /// The certificate, as PEM, that the server at `url` proves itself
    /// with, where the sender serves it over TLS: the receiver takes no
    /// other there. Without one, an authority the computer trusts signed
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
    #[serde(default)]
    pub title: String,
    /// Who made it, the album it's on, and whose that is, as the sender
    /// shows them.
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub album_artist: Option<String>,
    /// The media's cover art, shown where the media served holds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Cover>,
    /// Where to start, in seconds.
    #[serde(default)]
    pub start: f64,
    #[serde(default = "yes")]
    pub autoplay: bool,
    /// 0 to 1.
    #[serde(default = "full")]
    pub volume: f32,
    #[serde(default)]
    pub muted: bool,
    /// How fast it plays: 1 at its own speed.
    #[serde(default = "own_speed")]
    pub speed: f64,
    #[serde(default)]
    pub video: Pick,
    #[serde(default)]
    pub audio: Pick,
    #[serde(default)]
    pub subtitles: Option<Subtitles>,
    #[serde(default)]
    pub changes: Changes,
    /// Which of the sender's blocks casts it (`cast_id`): the same for
    /// each file that block plays, so the receiver plays them all in one
    /// block. Empty, it plays in a block of its own.
    #[serde(default)]
    pub cast: String,
}

/// A new id for what one of a sender's blocks casts (`Load::cast`): one
/// no other block, nor any Plays, is likely ever to have.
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
    /// `url` from its start, with nothing changed.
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

/// What a sender asks of a receiver.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Command {
    /// Play this in place of what it played.
    Load(Box<Load>),
    Play,
    Pause,
    /// Go to this many seconds in.
    Seek {
        time: f64,
    },
    /// Play this many times as fast: 1 at its own speed.
    Speed {
        speed: f64,
    },
    /// Pause, and show the next frame, or the one before where not
    /// `forward`.
    Step {
        forward: bool,
    },
    Volume {
        volume: f32,
        muted: bool,
    },
    /// Play these streams.
    Tracks {
        video: Pick,
        audio: Pick,
    },
    /// Show these subtitles, or none.
    Subtitles {
        subtitles: Option<Subtitles>,
    },
    /// Play it so changed.
    Changes(Changes),
    /// Say what it's doing.
    Status,
    /// Stop playing: the cast is over.
    Stop,
}

impl Command {
    /// It, as a receiver acts on it, else why not: URLs only of a network
    /// stream, subtitles only from `http` and `https`, numbers
    /// finite and in their ranges, the picture and the sound never off,
    /// and titles and names cut short.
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
    load.title = shown(&load.title, MOST_TITLE);
    for tag in [&mut load.artist, &mut load.album, &mut load.album_artist] {
        let text = tag.take().map(|text| shown(&text, MOST_TITLE));
        *tag = text.filter(|text| !text.is_empty());
    }
    load.changes = checked_changes(load.changes)?;
    if load.cast.len() > MOST_CAST {
        return Err(format!("a cast id of {} bytes", load.cast.len()));
    }
    Ok(load)
}

/// Whether a receiver plays at `speed`: no more than `MOST_SPEED` times
/// faster or slower than its own.
fn played_speed_checked(speed: f64) -> Result<(), String> {
    if speed.is_finite() && (1.0 / MOST_SPEED..=MOST_SPEED).contains(&speed) {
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
        if !(delay.is_finite() && delay.abs() <= MOST_DELAY) {
            return Err(format!("{what} of {delay} seconds"));
        }
    }
    let speed = changes.subtitle_speed;
    if !(speed.is_finite() && (1.0 / MOST_SPEED..=MOST_SPEED).contains(&speed)) {
        return Err(format!("subtitles sped up {speed} times"));
    }
    if changes.turns > 3 {
        return Err(format!("{} quarter turns", changes.turns));
    }
    // A crop of 0 cuts the bars.
    let crop = changes.crop.filter(|&crop| crop != 0.0);
    for shape in [changes.aspect, crop].into_iter().flatten() {
        if !(shape.is_finite() && (1.0 / MOST_SHAPE..=MOST_SHAPE).contains(&shape)) {
            return Err(format!("a picture's shape of {shape}"));
        }
    }
    for word in [&changes.tone_curve, &changes.deblock] {
        word_checked(word)?;
    }
    Ok(changes)
}

/// Whether `word` names a setting or a curve as a receiver takes it:
/// letters, digits, `_` and `-`, a few of them.
fn word_checked(word: &str) -> Result<(), String> {
    let letter = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    if word.len() > MOST_WORD || !word.bytes().all(letter) {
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
    if certificate.len() > MOST_CERTIFICATE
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
    if (0.0..=1.0).contains(&volume) {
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
pub(crate) const MOST_NAME: usize = 64;

/// `text` as it's shown, at most `most` characters, with no space after
/// where it's cut.
pub(crate) fn shown(text: &str, most: usize) -> String {
    let cut: String = network::shown_name(text).chars().take(most).collect();
    cut.trim_end().to_owned()
}

/// What a receiver is doing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Opening the media, or waiting for more of it.
    Buffering,
    Playing,
    Paused,
    /// Played to the end.
    Ended,
}

/// What a receiver is doing, and where.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// Where it is in the media, in seconds.
    pub position: f64,
    /// How long the media is, once it knows.
    #[serde(default)]
    pub duration: Option<f64>,
    /// How fast it plays: 1 at its own speed.
    #[serde(default = "own_speed")]
    pub speed: f64,
}

/// What a sender hears as the receiver plays.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    /// It played to the end. The cast goes on: it's loaded again, or sent
    /// elsewhere in it, to play on.
    Ended,
    /// Its window was closed there. The cast is over.
    Stopped,
    /// It plays something else there now. The cast is over.
    Replaced,
    /// It couldn't play it, as this says. The cast is over.
    Failed(String),
    /// The connection to it ended. The cast is over.
    Gone,
    /// It forgot this Plays, which pairs with it again to cast to it. The
    /// cast is over.
    Forgotten,
}

impl Event {
    /// Whether the cast is over.
    pub fn is_over(&self) -> bool {
        !matches!(self, Self::Ended)
    }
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
