//! The information about the current media that a speaker shows.
//!
//! There are two ways to send it:
//!
//! - In one message, in the format of the MediaRemote framework from Apple.
//!   The first message of a song contains everything, and later messages
//!   contain only the changes.
//! - With SET_PARAMETER requests, one for each kind of information. The title,
//!   artist and album are a DMAP listing, a binary format with four-letter
//!   tags. The cover is a JPEG or PNG file. The progress is in the RTP time of
//!   the stream.

use std::sync::Arc;
use std::time::{Instant, SystemTime};

use plist::{Date, Dictionary, Value};

/// The current media, for a speaker to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NowPlaying {
    /// The title.
    pub title: String,
    /// The artist.
    pub artist: Option<String>,
    /// The album.
    pub album: Option<String>,
    /// The cover.
    pub artwork: Option<Artwork>,
    /// Whether the media plays. If it is `false`, the media is paused.
    pub playing: bool,
    /// The progress, if the duration is known.
    pub progress: Option<Progress>,
}

/// A cover picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Artwork {
    /// The MIME type, which is `image/jpeg` or `image/png`.
    pub kind: &'static str,
    /// The contents of the image file.
    pub bytes: Arc<[u8]>,
}

impl Artwork {
    /// Creates a cover from an image file.
    ///
    /// Returns `None` if the file is not a JPEG or PNG file, because speakers
    /// show only these.
    pub fn of(bytes: Arc<[u8]>) -> Option<Self> {
        let kind = if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            "image/jpeg"
        } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else {
            return None;
        };
        Some(Self { kind, bytes })
    }

    /// Whether it is `other`: the same bytes, without comparing them.
    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.bytes, &other.bytes)
    }
}

/// The progress of the media.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    /// The position at the time `at`, in seconds.
    pub position: f64,
    /// The time of the `position`.
    pub at: Instant,
    /// The playback speed. It is 1.0 for normal speed, and 0.0 during a pause.
    pub speed: f64,
    /// The duration, in seconds.
    pub duration: f64,
}

/// How far two positions can be apart and still be the same, in seconds:
/// a progress told again from a later look lands this close.
const SAME_WITHIN: f64 = 0.5;

impl Progress {
    /// Returns the position at the time `now`, in seconds. The result is
    /// between 0 and the duration.
    pub fn position_at(&self, now: Instant) -> f64 {
        let moved = match now.checked_duration_since(self.at) {
            Some(since) => since.as_secs_f64() * self.speed,
            None => -self.at.duration_since(now).as_secs_f64() * self.speed,
        };
        (self.position + moved).clamp(0.0, self.duration.max(0.0))
    }

    /// Returns `true` if both values describe the same progress.
    ///
    /// The speed and the duration must be equal, and the positions must be
    /// less than half a second apart.
    pub fn goes_as(&self, other: &Self) -> bool {
        self.speed == other.speed
            && (self.duration - other.duration).abs() < f64::EPSILON
            && (self.position_at(other.at) - other.position).abs() < SAME_WITHIN
    }

    /// Where it starts, where it is, and where it ends, in RTP time at
    /// `rate`, `current` being where it is at `now`.
    pub(crate) fn in_rtp(&self, current: u32, now: Instant, rate: u32) -> (u32, u32, u32) {
        let frames = |seconds: f64| (seconds * f64::from(rate)).round() as u32;
        let start = current.wrapping_sub(frames(self.position_at(now)));
        (start, current, start.wrapping_add(frames(self.duration)))
    }
}

impl NowPlaying {
    /// Returns `true` if both values look the same to someone who sees them.
    ///
    /// Everything must be equal, except the position, which goes on by itself
    /// ([`Progress::goes_as`]).
    pub fn goes_as(&self, other: &Self) -> bool {
        self.playing == other.playing
            && !self.listing_differs(Some(other))
            && !self.artwork_differs(Some(other))
            && !self.progress_differs(Some(other))
    }

    /// Whether the title, artist and album differ from `before`'s.
    pub(crate) fn listing_differs(&self, before: Option<&Self>) -> bool {
        before.is_none_or(|before| {
            (&self.title, &self.artist, &self.album)
                != (&before.title, &before.artist, &before.album)
        })
    }

    /// Whether the cover differs from `before`'s.
    pub(crate) fn artwork_differs(&self, before: Option<&Self>) -> bool {
        let before = before.and_then(|before| before.artwork.as_ref());
        match (&self.artwork, before) {
            (Some(now), Some(before)) => !now.is(before),
            (now, before) => now.is_some() || before.is_some(),
        }
    }

    /// Whether the progress differs from `before`'s, as it goes.
    pub(crate) fn progress_differs(&self, before: Option<&Self>) -> bool {
        let before = before.and_then(|before| before.progress.as_ref());
        match (&self.progress, before) {
            (Some(now), Some(before)) => !now.goes_as(before),
            (now, before) => now.is_some() || before.is_some(),
        }
    }
}

/// The DMAP tags of a listing, and of what's in it.
pub(crate) const LISTING: [u8; 4] = *b"mlit";
pub(crate) const TITLE: [u8; 4] = *b"minm";
pub(crate) const ARTIST: [u8; 4] = *b"asar";
pub(crate) const ALBUM: [u8; 4] = *b"asal";

/// The title, artist and album, as a DMAP listing: those it has, each as
/// UTF-8.
pub(crate) fn listing(now: &NowPlaying) -> Vec<u8> {
    let mut items = item(TITLE, now.title.as_bytes());
    for (tag, text) in [(ARTIST, &now.artist), (ALBUM, &now.album)] {
        if let Some(text) = text {
            items.extend(item(tag, text.as_bytes()));
        }
    }
    item(LISTING, &items)
}

/// One DMAP item: its tag, its length in four bytes, big-endian, and its
/// value. A value past 4 GiB is cut there.
fn item(tag: [u8; 4], value: &[u8]) -> Vec<u8> {
    let value = &value[..value.len().min(u32::MAX as usize)];
    let mut item = Vec::with_capacity(8 + value.len());
    item.extend_from_slice(&tag);
    item.extend_from_slice(&(value.len() as u32).to_be_bytes());
    item.extend_from_slice(value);
    item
}

/// The items of DMAP `bytes`, each its tag and its value, as far as they
/// go whole.
#[cfg(any(test, feature = "receiver"))]
pub(crate) fn items(mut bytes: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut items = Vec::new();
    while let Some((tag, rest)) = bytes.split_first_chunk::<4>()
        && let Some((length, rest)) = rest.split_first_chunk::<4>()
        && let Some((value, rest)) = rest.split_at_checked(u32::from_be_bytes(*length) as usize)
    {
        items.push((*tag, value));
        bytes = rest;
    }
    items
}

/// The `progress` parameter: where it starts, where it is, and where it
/// ends, in RTP time.
pub(crate) fn progress_text((start, current, end): (u32, u32, u32)) -> String {
    format!("progress: {start}/{current}/{end}\r\n")
}

/// MediaRemote's playback states.
pub(crate) const PLAYING: u64 = 1;
pub(crate) const PAUSED: u64 = 2;
pub(crate) const STOPPED: u64 = 3;

/// A MediaRemote message: what it is, and with what.
pub(crate) fn message(kind: &str, params: Dictionary) -> Value {
    let mut message = Dictionary::new();
    message.insert("type".into(), kind.into());
    message.insert("params".into(), Value::Dictionary(params));
    Value::Dictionary(message)
}

/// The playback state, as MediaRemote tells it.
pub(crate) fn playback_state(state: u64) -> Value {
    let mut params = Dictionary::new();
    params.insert("mrPlaybackState".into(), state.into());
    message("updateMRPlaybackState", params)
}

/// The commands a speaker may ask for, by MediaRemote's numbers: play,
/// pause, either, the next item, the one before, and going to a time, by
/// dragging a time bar too, which is asked for only if it's said so.
pub(crate) fn supported_commands() -> Value {
    let command = |number: u64, options: Option<Dictionary>| {
        let mut info = Dictionary::new();
        info.insert("kCommandInfoCommandKey".into(), number.into());
        info.insert("kCommandInfoEnabledKey".into(), true.into());
        if let Some(options) = options {
            info.insert("kCommandInfoOptionsKey".into(), Value::Dictionary(options));
        }
        let mut serialized = Vec::new();
        plist::to_writer_binary(&mut serialized, &Value::Dictionary(info))
            .expect("a property list writes");
        Value::Data(serialized)
    };
    let mut seeking = Dictionary::new();
    seeking.insert(
        "kMRMediaRemoteCommandInfoCanBeControlledByScrubbingKey".into(),
        true.into(),
    );
    seeking.insert(
        "kMRMediaRemoteCommandInfoSupportsReferencePosition".into(),
        false.into(),
    );
    let mut commands: Vec<Value> = [PLAY, PAUSE, PLAY_PAUSE, NEXT, PREVIOUS]
        .into_iter()
        .map(|number| command(number, None))
        .collect();
    commands.push(command(SEEK, Some(seeking)));
    let mut params = Dictionary::new();
    params.insert(
        "mrSupportedCommandsFromSender".into(),
        Value::Array(commands),
    );
    message("updateMRSupportedCommands", params)
}

/// MediaRemote's numbers for the commands a speaker may ask for.
const PLAY: u64 = 0;
const PAUSE: u64 = 1;
const PLAY_PAUSE: u64 = 2;
const NEXT: u64 = 4;
const PREVIOUS: u64 = 5;
const SEEK: u64 = 24;

/// MediaRemote's now playing info: `info`, which takes the place of what
/// was shown (`replace`), or goes into it.
pub(crate) fn now_playing_info(info: Dictionary, replace: bool) -> Value {
    let mut params = Dictionary::new();
    params.insert("type".into(), "npi-text".into());
    let policy = if replace { "replace" } else { "update" };
    params.insert("mergePolicy".into(), policy.into());
    params.insert("params".into(), Value::Dictionary(info));
    message("updateMRNowPlayingInfo", params)
}

/// What MediaRemote names each field of its now playing info by.
pub(crate) fn key(name: &str) -> String {
    format!("kMRMediaRemoteNowPlayingInfo{name}")
}

/// `now`, as item `item` of MediaRemote's now playing info: all of it
/// (`whole`), the cover too, or where it is alone; where it is at `at`,
/// told as at `timestamp`.
pub(crate) fn info(
    now: &NowPlaying,
    item: &str,
    whole: bool,
    at: Instant,
    timestamp: SystemTime,
) -> Dictionary {
    let mut info = Dictionary::new();
    let mut put = |name: &str, value: Value| {
        info.insert(key(name), value);
    };
    put("ContentItemIdentifier", item.into());
    put("Timestamp", Value::Date(Date::from(timestamp)));
    if let Some(progress) = &now.progress {
        put("Duration", progress.duration.into());
        put("ElapsedTime", progress.position_at(at).into());
    }
    let rate = match (&now.progress, now.playing) {
        (_, false) => 0.0,
        (Some(progress), true) => progress.speed,
        (None, true) => 1.0,
    };
    put("PlaybackRate", rate.into());
    put("DefaultPlaybackRate", 1.0.into());
    if !whole {
        return info;
    }
    put("Title", now.title.clone().into());
    for (name, text) in [("Artist", &now.artist), ("Album", &now.album)] {
        if let Some(text) = text {
            put(name, text.clone().into());
        }
    }
    put("MediaType", "kMRMediaRemoteNowPlayingInfoTypeAudio".into());
    if let Some(artwork) = &now.artwork {
        put("ArtworkData", Value::Data(artwork.bytes.to_vec()));
        put("ArtworkMIMEType", artwork.kind.into());
        put("ArtworkIdentifier", item.into());
    }
    info
}

#[cfg(test)]
#[path = "tests/now_playing.rs"]
mod tests;
