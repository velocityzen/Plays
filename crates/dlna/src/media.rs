//! The media that a renderer plays, and the status that it reports.
//!
//! UPnP describes a format with a text called protocol info, and media with an
//! XML document called DIDL-Lite. This module creates and reads both.

use std::fmt;
use std::time::Instant;

#[cfg(any(test, feature = "receiver"))]
use crate::xml::Element;
use crate::xml::escape;

/// A format that a renderer plays, from one entry of its protocol info.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Capability {
    /// The transfer protocol, which is usually `http-get`.
    pub protocol: String,
    /// The network of the protocol, which is usually `*`.
    pub network: String,
    /// The MIME type, or `*` for any type.
    pub mime: String,
    /// The DLNA name of the media profile, such as `AVC_MP4_HP_HD_AAC` or
    /// `MPEG_TS_HD_NA`.
    pub profile: Option<String>,
    /// The complete fourth field, which contains the DLNA parameters or `*`.
    pub info: String,
}

impl Capability {
    /// Parses one entry with the format `protocol:network:mime:info`.
    pub fn parse(entry: &str) -> Option<Self> {
        let mut fields = entry.trim().splitn(4, ':');
        let protocol = fields.next()?.trim();
        let network = fields.next()?.trim();
        let mime = fields.next()?.trim();
        let info = fields.next()?.trim();
        if protocol.is_empty() || mime.is_empty() {
            return None;
        }
        let profile = info
            .split(';')
            .find_map(|parameter| parameter.trim().strip_prefix("DLNA.ORG_PN="))
            .map(str::to_owned);
        Some(Self {
            protocol: protocol.to_owned(),
            network: network.to_owned(),
            mime: mime.to_owned(),
            profile,
            info: info.to_owned(),
        })
    }

    /// Parses a list of entries with commas between them. A comma inside an
    /// entry has a `\` before it.
    pub fn parse_list(list: &str) -> Vec<Self> {
        let mut entries = Vec::new();
        let mut entry = String::new();
        let mut chars = list.chars();
        while let Some(char) = chars.next() {
            match char {
                '\\' => entry.extend(chars.next()),
                ',' => entries.push(std::mem::take(&mut entry)),
                _ => entry.push(char),
            }
        }
        entries.push(entry);
        entries
            .iter()
            .filter_map(|entry| Self::parse(entry))
            .collect()
    }

    /// Returns `true` if the renderer fetches this format with HTTP.
    pub fn is_http(&self) -> bool {
        self.protocol == "http-get"
    }

    /// Returns `true` if the entry includes the MIME type `mime`. Parameters
    /// of the type, such as a sample rate, are ignored.
    pub fn takes(&self, mime: &str) -> bool {
        let essence = |mime: &str| {
            mime.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        };
        self.mime == "*" || essence(&self.mime) == essence(mime)
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}:{}",
            self.protocol, self.network, self.mime, self.info
        )
    }
}

/// The kind of media.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A video.
    Video,
    /// Music or other sound.
    Audio,
    /// A picture.
    Image,
}

impl Kind {
    fn class(self) -> &'static str {
        match self {
            Self::Video => "object.item.videoItem",
            Self::Audio => "object.item.audioItem.musicTrack",
            Self::Image => "object.item.imageItem.photo",
        }
    }
}

/// A subtitle file, which the renderer fetches.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Subtitles {
    /// The address of the file.
    pub url: String,
    /// The MIME type. Most TVs expect `text/srt`.
    pub mime: String,
}

impl Subtitles {
    /// Its format as Samsung names it: `srt`, `smi` and so on.
    fn format(&self) -> &str {
        match self.mime.rsplit('/').next().unwrap_or_default() {
            "x-subrip" | "srt" => "srt",
            "x-sami" | "smi" | "sami" => "smi",
            other => other,
        }
    }
}

/// A picture that represents the media, such as an album cover. The renderer
/// fetches it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Picture {
    /// The address of the picture.
    pub url: String,
    /// Whether the picture is a PNG file. If it is `false`, the picture is a
    /// JPEG file.
    pub png: bool,
    /// The width and height in pixels, if known.
    pub size: Option<(u32, u32)>,
}

impl Picture {
    /// DLNA's name for the profile it's of, which goes by its size: none
    /// where that isn't known, or is larger than any allows.
    fn profile(&self) -> Option<&'static str> {
        let (width, height) = self.size?;
        let profiles: &[_] = if self.png {
            &[("PNG_TN", 160, 160), ("PNG_LRG", 4096, 4096)]
        } else {
            &[
                ("JPEG_TN", 160, 160),
                ("JPEG_SM", 640, 480),
                ("JPEG_MED", 1024, 768),
                ("JPEG_LRG", 4096, 4096),
            ]
        };
        profiles
            .iter()
            .find(|(_, most_wide, most_high)| width <= *most_wide && height <= *most_high)
            .map(|(name, ..)| *name)
    }
}

/// The media to play.
#[derive(Clone, PartialEq, Debug)]
pub struct Media {
    /// The address of the media, which the renderer fetches.
    pub url: String,
    /// The MIME type, such as `video/mp4` or `video/mpeg`.
    pub mime: String,
    /// The DLNA parameters, or `None` if there are none. The media server must
    /// send the same value in the `contentFeatures.dlna.org` header.
    pub features: Option<String>,
    /// The kind of media.
    pub kind: Kind,
    /// The title, which the renderer shows.
    pub title: Option<String>,
    /// The artist of the song.
    pub artist: Option<String>,
    /// The album that the song is on.
    pub album: Option<String>,
    /// The artist of the album.
    pub album_artist: Option<String>,
    /// The cover picture.
    pub cover: Option<Picture>,
    /// The duration in seconds, if known.
    pub duration: Option<f64>,
    /// The size in bytes, if known.
    pub size: Option<u64>,
    /// The subtitles, if there are any.
    pub subtitles: Option<Subtitles>,
}

impl Media {
    /// Returns the protocol info of the media.
    pub fn protocol_info(&self) -> String {
        format!(
            "http-get:*:{}:{}",
            self.mime,
            self.features.as_deref().unwrap_or("*")
        )
    }

    /// Returns the DIDL-Lite document that describes the media.
    ///
    /// If there are subtitles, the document contains them twice. Some TVs
    /// expect a second `res` element, and Samsung TVs expect the element
    /// `sec:CaptionInfoEx`.
    pub fn didl(&self) -> String {
        let title = self.title.clone().unwrap_or_else(|| {
            let path = self.url.split(['?', '#']).next().unwrap_or_default();
            path.rsplit('/').next().unwrap_or_default().to_owned()
        });
        let mut res = format!(" protocolInfo=\"{}\"", escape(&self.protocol_info()));
        if let Some(duration) = self.duration {
            res.push_str(&format!(" duration=\"{}\"", clock_exact(duration)));
        }
        if let Some(size) = self.size {
            res.push_str(&format!(" size=\"{size}\""));
        }
        let mut item = format!(
            "<dc:title>{}</dc:title><upnp:class>{}</upnp:class>",
            escape(&title),
            self.kind.class(),
        );
        for (name, text) in [
            ("upnp:artist", &self.artist),
            ("upnp:album", &self.album),
            ("upnp:albumArtist", &self.album_artist),
        ] {
            if let Some(text) = text {
                item.push_str(&format!("<{name}>{}</{name}>", escape(text)));
            }
        }
        if let Some(cover) = &self.cover {
            let profile = (cover.profile())
                .map(|profile| format!(" dlna:profileID=\"{profile}\""))
                .unwrap_or_default();
            item.push_str(&format!(
                "<upnp:albumArtURI{profile}>{}</upnp:albumArtURI>",
                escape(&cover.url)
            ));
        }
        item.push_str(&format!("<res{res}>{}</res>", escape(&self.url)));
        if let Some(subtitles) = &self.subtitles {
            let url = escape(&subtitles.url);
            let format = escape(subtitles.format());
            item.push_str(&format!(
                "<res protocolInfo=\"http-get:*:{}:*\">{url}</res>\
                 <sec:CaptionInfoEx sec:type=\"{format}\">{url}</sec:CaptionInfoEx>\
                 <sec:CaptionInfo sec:type=\"{format}\">{url}</sec:CaptionInfo>",
                escape(&subtitles.mime)
            ));
        }
        format!(
            "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" \
             xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
             xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" \
             xmlns:dlna=\"urn:schemas-dlna-org:metadata-1-0/\" \
             xmlns:sec=\"http://www.sec.co.kr/\">\
             <item id=\"0\" parentID=\"-1\" restricted=\"1\">{item}</item></DIDL-Lite>"
        )
    }
}

/// The description of media, read from a DIDL-Lite document.
#[cfg(any(test, feature = "receiver"))]
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Described {
    /// The title.
    pub title: Option<String>,
    /// The artist of the song.
    pub artist: Option<String>,
    /// The album that the song is on.
    pub album: Option<String>,
    /// The artist of the album.
    pub album_artist: Option<String>,
    /// The address of the cover picture.
    pub cover: Option<String>,
    /// The MIME type.
    pub mime: Option<String>,
    /// The duration in seconds.
    pub duration: Option<f64>,
    /// The address of the subtitles.
    pub subtitles: Option<String>,
}

#[cfg(any(test, feature = "receiver"))]
impl Described {
    /// Reads the first item of a DIDL-Lite document.
    ///
    /// All fields are `None` if the document cannot be read, because many
    /// programs send no document at all.
    pub fn read(didl: &str) -> Self {
        let Ok(didl) = Element::parse(didl) else {
            return Self::default();
        };
        let Some(item) = didl.child("item") else {
            return Self::default();
        };
        let said = |name: &str| {
            let text = item.child_text(name)?;
            (!text.is_empty()).then(|| text.to_owned())
        };
        let mime_of = |res: &Element| {
            let info = Capability::parse(res.attribute("protocolInfo")?)?;
            Some(info.mime)
        };
        // The media's first, then its subtitles, where they're there.
        let mut resources = item.children("res");
        let media = resources.next();
        let subtitles = resources
            .find(|res| mime_of(res).is_some_and(|mime| mime.starts_with("text/")))
            .map(|res| res.text().to_owned());
        Self {
            title: said("title"),
            artist: said("artist"),
            album: said("album"),
            album_artist: said("albumArtist"),
            cover: said("albumArtURI"),
            mime: media.and_then(mime_of),
            duration: media
                .and_then(|res| res.attribute("duration"))
                .and_then(seconds),
            subtitles: subtitles
                .or_else(|| said("CaptionInfoEx"))
                .or_else(|| said("CaptionInfo")),
        }
    }
}

/// Returns the position that a seek to `seconds` goes to.
///
/// The result is a whole second, because many renderers do not accept
/// fractions.
pub fn sought(seconds: f64) -> f64 {
    seconds.max(0.0).trunc()
}

/// `H:MM:SS`, as Seek takes a time: `sought`'s.
pub(crate) fn clock(seconds: f64) -> String {
    let whole = sought(seconds) as u64;
    format!("{}:{:02}:{:02}", whole / 3600, whole / 60 % 60, whole % 60)
}

/// `H:MM:SS.mmm`, as DIDL-Lite gives a duration.
pub(crate) fn clock_exact(seconds: f64) -> String {
    let millis = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{}.{:03}", clock(millis as f64 / 1000.0), millis % 1000)
}

/// Seconds from `H+:MM:SS[.F+]`, or `None` for what a renderer says when it
/// doesn't know: empty, `NOT_IMPLEMENTED` and the like.
pub(crate) fn seconds(clock: &str) -> Option<f64> {
    let clock = clock.trim();
    let mut parts = clock.split(':');
    let (hours, minutes, seconds) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let hours: f64 = hours.trim_start_matches('+').parse().ok()?;
    let minutes: f64 = minutes.parse().ok()?;
    let seconds: f64 = seconds.parse().ok()?;
    let total = hours * 3600.0 + minutes * 60.0 + seconds;
    total.is_finite().then_some(total)
}

/// The state of the playback on a renderer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TransportState {
    /// The media is stopped.
    Stopped,
    /// The media is playing.
    Playing,
    /// The media is paused.
    Paused,
    /// The renderer changes to another state, for example while it loads the
    /// media.
    Transitioning,
    /// The renderer has no media.
    NoMedia,
    /// Another state. Contains the text that the renderer reported.
    Other(String),
}

impl TransportState {
    pub(crate) fn parse(state: &str) -> Self {
        match state.trim() {
            "STOPPED" => Self::Stopped,
            "PLAYING" => Self::Playing,
            "PAUSED_PLAYBACK" => Self::Paused,
            "TRANSITIONING" => Self::Transitioning,
            "NO_MEDIA_PRESENT" => Self::NoMedia,
            other => Self::Other(other.to_owned()),
        }
    }

    /// As UPnP names it.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Stopped => "STOPPED",
            Self::Playing => "PLAYING",
            Self::Paused => "PAUSED_PLAYBACK",
            Self::Transitioning => "TRANSITIONING",
            Self::NoMedia => "NO_MEDIA_PRESENT",
            Self::Other(state) => state,
        }
    }
}

/// The playback status of a renderer.
///
/// The fields that end in `_at` contain the time when the session learned the
/// value.
#[derive(Clone, PartialEq, Debug)]
pub struct Status {
    /// The playback state.
    pub state: TransportState,
    /// The time when the renderer first reported this `state`.
    pub state_at: Option<Instant>,
    /// The position in seconds, if the renderer reports it.
    pub position: Option<f64>,
    /// The time when the renderer first reported this `position` in the
    /// current `state`.
    ///
    /// Renderers update their position about once a second, so the position is
    /// most accurate at this time.
    pub position_at: Option<Instant>,
    /// The time of the first answer to a position request in the current
    /// `state`. The answer can be without a position.
    pub placed_at: Option<Instant>,
    /// The duration in seconds, if the renderer reports it.
    pub duration: Option<f64>,
    /// The address of the media that plays, if the renderer reports it. It is
    /// one of the addresses that this session set.
    pub url: Option<String>,
    /// The time when the renderer first reported this `url`.
    pub url_at: Option<Instant>,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            state: TransportState::NoMedia,
            state_at: None,
            position: None,
            position_at: None,
            placed_at: None,
            duration: None,
            url: None,
            url_at: None,
        }
    }
}

impl Status {
    /// Returns `true` if the renderer answered a position request in the
    /// current state.
    ///
    /// An event can report a new state before the session asks for the
    /// position. Until then, the old position can be wrong.
    pub fn placed_since_state(&self) -> bool {
        self.placed_at >= self.state_at
    }

    /// Be doing `state`, heard `at`; whether that's news.
    pub(crate) fn doing(&mut self, state: TransportState, at: Instant) -> bool {
        let news = state != self.state;
        if news {
            self.state = state;
            self.state_at = Some(at);
        }
        news
    }

    /// Play what's at `url`, heard `at`: how long what it played before was
    /// says nothing of it.
    pub(crate) fn playing(&mut self, url: &str, at: Instant) {
        if self.url.as_deref() != Some(url) {
            self.url = Some(url.to_owned());
            self.url_at = Some(at);
            self.duration = None;
        }
    }

    /// Be at `position`, heard `at`: it's news if it moved, or wasn't
    /// heard there since it began doing what it does.
    pub(crate) fn heard_at(&mut self, position: Option<f64>, at: Instant) {
        if position != self.position || !self.placed_since_state() {
            self.position = position;
            self.position_at = position.map(|_| at);
            self.placed_at = Some(at);
        }
    }
}

/// The answer to a position request.
#[derive(Clone, PartialEq, Debug)]
pub struct Position {
    /// The address of the track that plays, if the renderer reports it.
    pub track_uri: Option<String>,
    /// The position in seconds, if the renderer reports it.
    pub position: Option<f64>,
    /// The duration in seconds, if the renderer reports it.
    pub duration: Option<f64>,
}

/// The volume of a renderer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Volume {
    /// The level, from 0.0 to 1.0.
    pub level: f32,
    /// Whether the renderer is muted.
    pub muted: bool,
}

#[cfg(test)]
#[path = "tests/media_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/media.rs"]
mod tests;
