//! The media that a device plays, and the status that it reports.
//!
//! The types match the messages of the Default Media Receiver, which is
//! Google's standard player application.

use serde_json::{Map, Value, json};

/// The media to play.
#[derive(Clone, PartialEq, Debug)]
pub struct Media {
    /// The address of the media, which the device fetches.
    pub url: String,
    /// The MIME type, such as `video/mp4` or `application/x-mpegURL`.
    pub content_type: String,
    /// Whether the media has an end or is live.
    pub stream_type: StreamType,
    /// The title, which the device shows.
    pub title: Option<String>,
    /// Information about a song. If it is set, the device shows the media as
    /// music.
    pub song: Option<Song>,
    /// An image to show with the title, such as an album cover.
    pub cover: Option<Image>,
    /// The duration in seconds, if known.
    pub duration: Option<f64>,
    /// The subtitle tracks that the device can show.
    pub text_tracks: Vec<TextTrack>,
    /// The format of the segments, for HLS. Without this value, the device
    /// expects MPEG-TS.
    pub hls_segments: Option<HlsSegments>,
}

/// Information about a song.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Song {
    /// The artist of the song.
    pub artist: Option<String>,
    /// The album that the song is on.
    pub album: Option<String>,
    /// The artist of the album.
    pub album_artist: Option<String>,
}

/// A JPEG or PNG image, which the device fetches.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Image {
    /// The address of the image.
    pub url: String,
    /// The width and height in pixels, if known.
    pub size: Option<(u32, u32)>,
}

impl Image {
    fn json(&self) -> Value {
        let mut image = json!({"url": self.url});
        if let Some((width, height)) = self.size {
            image["width"] = width.into();
            image["height"] = height.into();
        }
        image
    }
}

/// The format of the segments in an HLS stream.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HlsSegments {
    /// MPEG-TS.
    Ts,
    /// Fragmented MP4.
    Fmp4,
}

/// Whether media has an end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StreamType {
    /// A file or a stream with an end. The user can seek in it.
    Buffered,
    /// A live stream.
    Live,
}

/// A subtitle track in a separate file, which the device fetches.
#[derive(Clone, PartialEq, Debug)]
pub struct TextTrack {
    /// The id of the track, which must be unique in the media.
    pub id: u32,
    /// The address of the file.
    pub url: String,
    /// The MIME type. The Default Media Receiver expects `text/vtt`.
    pub content_type: String,
    /// The name of the track, as text for the user.
    pub name: String,
    /// The language, as a BCP 47 tag such as `en-US`.
    pub language: Option<String>,
}

/// A color with the channels red, green, blue and alpha.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Color(pub [u8; 4]);

impl Color {
    /// Opaque white.
    pub const WHITE: Self = Self([0xFF, 0xFF, 0xFF, 0xFF]);
    /// Opaque black.
    pub const BLACK: Self = Self([0, 0, 0, 0xFF]);
    /// Fully transparent.
    pub const CLEAR: Self = Self([0, 0, 0, 0]);

    /// `#RRGGBBAA`, as Cast says it.
    fn hex(self) -> String {
        let [r, g, b, a] = self.0;
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

/// The effect around the letters of subtitles.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    /// No effect.
    None,
    /// A line around each letter.
    Outline,
    /// A shadow behind each letter.
    DropShadow,
    /// Letters that look raised.
    Raised,
    /// Letters that look pressed in.
    Depressed,
}

/// A general font style, which each device has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FontFamily {
    /// A proportional font without serifs.
    SansSerif,
    /// A font without serifs, where all letters have the same width.
    MonospacedSansSerif,
    /// A proportional font with serifs.
    Serif,
    /// A font with serifs, where all letters have the same width.
    MonospacedSerif,
    /// An informal font.
    Casual,
    /// A font that looks like handwriting.
    Cursive,
    /// A font with small capital letters.
    SmallCapitals,
}

/// The appearance of subtitles.
#[derive(Clone, PartialEq, Debug)]
pub struct TextTrackStyle {
    /// The color of the letters.
    pub foreground: Color,
    /// The color behind the letters.
    pub background: Color,
    /// The effect around the letters.
    pub edge: Edge,
    /// The color of the effect.
    pub edge_color: Color,
    /// The size of the letters, as a factor. The value 1.0 is the default size
    /// of the device.
    pub font_scale: f32,
    /// The name of a font. If the device does not have it, the device uses
    /// [`generic_family`](Self::generic_family).
    pub font_family: Option<String>,
    /// The general font style.
    pub generic_family: FontFamily,
    /// Whether the letters are bold.
    pub bold: bool,
    /// Whether the letters are italic.
    pub italic: bool,
}

impl Default for TextTrackStyle {
    fn default() -> Self {
        Self {
            foreground: Color::WHITE,
            background: Color::CLEAR,
            edge: Edge::Outline,
            edge_color: Color::BLACK,
            font_scale: 1.0,
            font_family: None,
            generic_family: FontFamily::SansSerif,
            bold: false,
            italic: false,
        }
    }
}

impl TextTrackStyle {
    pub(crate) fn json(&self) -> Value {
        let edge = match self.edge {
            Edge::None => "NONE",
            Edge::Outline => "OUTLINE",
            Edge::DropShadow => "DROP_SHADOW",
            Edge::Raised => "RAISED",
            Edge::Depressed => "DEPRESSED",
        };
        let generic = match self.generic_family {
            FontFamily::SansSerif => "SANS_SERIF",
            FontFamily::MonospacedSansSerif => "MONOSPACED_SANS_SERIF",
            FontFamily::Serif => "SERIF",
            FontFamily::MonospacedSerif => "MONOSPACED_SERIF",
            FontFamily::Casual => "CASUAL",
            FontFamily::Cursive => "CURSIVE",
            FontFamily::SmallCapitals => "SMALL_CAPITALS",
        };
        let font_style = match (self.bold, self.italic) {
            (false, false) => "NORMAL",
            (true, false) => "BOLD",
            (false, true) => "ITALIC",
            (true, true) => "BOLD_ITALIC",
        };
        let mut style = json!({
            "foregroundColor": self.foreground.hex(),
            "backgroundColor": self.background.hex(),
            "edgeType": edge,
            "edgeColor": self.edge_color.hex(),
            "fontScale": self.font_scale,
            "fontGenericFamily": generic,
            "fontStyle": font_style,
            "windowType": "NONE",
        });
        if let Some(family) = &self.font_family {
            style["fontFamily"] = family.as_str().into();
        }
        style
    }
}

/// A field of `of` that's text, unless it's empty.
#[cfg(any(test, feature = "receiver"))]
fn text(of: &Value, field: &str) -> Option<String> {
    let text = of[field].as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(any(test, feature = "receiver"))]
impl TextTrack {
    /// A track of LOAD's, if it's text, and says where it is.
    fn read(track: &Value) -> Option<Self> {
        if track["type"] != "TEXT" {
            return None;
        }
        Some(Self {
            id: u32::try_from(track["trackId"].as_u64()?).ok()?,
            url: text(track, "trackContentId")?,
            content_type: text(track, "trackContentType").unwrap_or_default(),
            name: text(track, "name").unwrap_or_default(),
            language: text(track, "language"),
        })
    }
}

#[cfg(any(test, feature = "receiver"))]
impl Media {
    /// LOAD's `media`, if it says where it is.
    pub(crate) fn read(media: &Value) -> Option<Self> {
        let metadata = &media["metadata"];
        let image = &metadata["images"][0];
        let pixels = |side: &str| u32::try_from(image[side].as_u64()?).ok();
        Some(Self {
            url: text(media, "contentUrl").or_else(|| text(media, "contentId"))?,
            content_type: text(media, "contentType").unwrap_or_default(),
            stream_type: match media["streamType"].as_str() {
                Some("LIVE") => StreamType::Live,
                _ => StreamType::Buffered,
            },
            title: text(metadata, "title"),
            // MUSIC_TRACK.
            song: (metadata["metadataType"] == 3).then(|| Song {
                artist: text(metadata, "artist"),
                album: text(metadata, "albumName"),
                album_artist: text(metadata, "albumArtist"),
            }),
            cover: text(image, "url").map(|url| Image {
                url,
                size: pixels("width").zip(pixels("height")),
            }),
            duration: media["duration"]
                .as_f64()
                .filter(|duration| *duration > 0.0),
            text_tracks: media["tracks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(TextTrack::read)
                .collect(),
            hls_segments: match media["hlsVideoSegmentFormat"]
                .as_str()
                .or(media["hlsSegmentFormat"].as_str())
            {
                Some("fmp4") => Some(HlsSegments::Fmp4),
                Some("mpeg2_ts" | "ts") => Some(HlsSegments::Ts),
                _ => None,
            },
        })
    }
}

impl Media {
    /// As LOAD takes it, with how its subtitles look.
    pub(crate) fn json(&self, style: Option<&TextTrackStyle>) -> Value {
        let mut media = Map::new();
        media.insert("contentId".into(), self.url.as_str().into());
        media.insert("contentUrl".into(), self.url.as_str().into());
        media.insert("contentType".into(), self.content_type.as_str().into());
        let stream_type = match self.stream_type {
            StreamType::Buffered => "BUFFERED",
            StreamType::Live => "LIVE",
        };
        media.insert("streamType".into(), stream_type.into());
        // GENERIC, or MUSIC_TRACK.
        let kind = if self.song.is_some() { 3 } else { 0 };
        let mut metadata = json!({"metadataType": kind});
        let song = self.song.clone().unwrap_or_default();
        for (name, text) in [
            ("title", &self.title),
            ("artist", &song.artist),
            ("albumName", &song.album),
            ("albumArtist", &song.album_artist),
        ] {
            if let Some(text) = text {
                metadata[name] = text.as_str().into();
            }
        }
        if let Some(cover) = &self.cover {
            metadata["images"] = json!([cover.json()]);
        }
        media.insert("metadata".into(), metadata);
        if let Some(duration) = self.duration {
            media.insert("duration".into(), duration.into());
        }
        if let Some(segments) = self.hls_segments {
            let (audio, video) = match segments {
                HlsSegments::Ts => ("ts", "mpeg2_ts"),
                HlsSegments::Fmp4 => ("fmp4", "fmp4"),
            };
            media.insert("hlsSegmentFormat".into(), audio.into());
            media.insert("hlsVideoSegmentFormat".into(), video.into());
        }
        if !self.text_tracks.is_empty() {
            let tracks = self
                .text_tracks
                .iter()
                .map(|track| {
                    let mut json = json!({
                        "trackId": track.id,
                        "type": "TEXT",
                        "subtype": "SUBTITLES",
                        "trackContentId": track.url,
                        "trackContentType": track.content_type,
                        "name": track.name,
                    });
                    if let Some(language) = &track.language {
                        json["language"] = language.as_str().into();
                    }
                    json
                })
                .collect();
            media.insert("tracks".into(), Value::Array(tracks));
        }
        if let Some(style) = style {
            media.insert("textTrackStyle".into(), style.json());
        }
        Value::Object(media)
    }
}

/// The status of the media on a device.
#[derive(Clone, PartialEq, Debug)]
pub struct MediaStatus {
    /// The state of the player.
    pub state: PlayerState,
    /// The position in seconds.
    pub position: f64,
    /// The duration in seconds. It is `None` for a live stream, and until the
    /// device knows it.
    pub duration: Option<f64>,
    /// The ids of the text tracks that are shown.
    pub active_tracks: Vec<u32>,
    /// The number of the media session. It changes with each load.
    pub media_session: u64,
    /// The address of the media, if the device reports it.
    pub url: Option<String>,
    /// The number of the item in the queue, if the device reports it.
    pub item: Option<u64>,
}

/// The state of the player on a device.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlayerState {
    /// Nothing plays. Contains the reason, if the device reports it.
    Idle(Option<IdleReason>),
    /// The device loads the media, or waits for more data.
    Buffering,
    /// The media is playing.
    Playing,
    /// The media is paused.
    Paused,
}

/// The reason that a player is idle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IdleReason {
    /// The media played to its end.
    Finished,
    /// A sender stopped the media.
    Cancelled,
    /// Another sender loaded different media.
    Interrupted,
    /// The device cannot play the media.
    Error,
}

impl PlayerState {
    /// What MEDIA_STATUS calls `state`, idle for `reason`.
    pub(crate) fn named(state: &str, reason: Option<&str>) -> Self {
        match state {
            "PLAYING" => Self::Playing,
            "PAUSED" => Self::Paused,
            "BUFFERING" | "LOADING" => Self::Buffering,
            _ => Self::Idle(match reason {
                Some("FINISHED") => Some(IdleReason::Finished),
                Some("CANCELLED") => Some(IdleReason::Cancelled),
                Some("INTERRUPTED") => Some(IdleReason::Interrupted),
                Some("ERROR") => Some(IdleReason::Error),
                _ => None,
            }),
        }
    }

    /// What MEDIA_STATUS calls it, and why it's idle.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn names(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Playing => ("PLAYING", None),
            Self::Paused => ("PAUSED", None),
            Self::Buffering => ("BUFFERING", None),
            Self::Idle(why) => (
                "IDLE",
                why.map(|why| match why {
                    IdleReason::Finished => "FINISHED",
                    IdleReason::Cancelled => "CANCELLED",
                    IdleReason::Interrupted => "INTERRUPTED",
                    IdleReason::Error => "ERROR",
                }),
            ),
        }
    }
}

impl MediaStatus {
    /// One entry of MEDIA_STATUS's `status`.
    pub(crate) fn read(status: &Value) -> Option<Self> {
        let media_session = status["mediaSessionId"].as_u64()?;
        let mut state = PlayerState::named(
            status["playerState"].as_str()?,
            status["idleReason"].as_str(),
        );
        // Between two items: it gets the next.
        if state == PlayerState::Idle(Some(IdleReason::Finished))
            && status["loadingItemId"].is_u64()
        {
            state = PlayerState::Buffering;
        }
        Some(Self {
            state,
            position: status["currentTime"].as_f64().unwrap_or(0.0),
            duration: status["media"]["duration"]
                .as_f64()
                .filter(|duration| *duration > 0.0),
            active_tracks: status["activeTrackIds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| u32::try_from(id.as_u64()?).ok())
                .collect(),
            media_session,
            url: Self::url_of(&status["media"]),
            item: status["currentItemId"].as_u64(),
        })
    }

    /// The URL a status's `media` was given by.
    pub(crate) fn url_of(media: &Value) -> Option<String> {
        let url = media["contentId"]
            .as_str()
            .or(media["contentUrl"].as_str())?;
        Some(url.to_owned())
    }
}

/// The volume of a device or of its media.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Volume {
    /// The level, from 0.0 to 1.0.
    pub level: f32,
    /// Whether the sound is muted.
    pub muted: bool,
}

impl Volume {
    /// RECEIVER_STATUS's `status.volume`.
    pub(crate) fn read(volume: &Value) -> Option<Self> {
        Some(Self {
            level: volume["level"].as_f64()? as f32,
            muted: volume["muted"].as_bool().unwrap_or(false),
        })
    }
}

#[cfg(test)]
#[path = "tests/media_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/media.rs"]
mod tests;
