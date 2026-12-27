//! The error type for playlists that cannot be read.

use std::fmt;

/// The reason that a playlist cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The text does not start with `#EXTM3U`, so it is not an HLS playlist.
    NotAPlaylist,
    /// The master playlist lists no variants.
    NoVariant,
    /// The text is a master playlist, but a media playlist was expected.
    NotMedia,
    /// A tag has a value that cannot be read. Contains the tag.
    BadTag(String),
    /// A segment has no duration, no address or no known position in its file.
    /// Contains the line where the problem is.
    BadSegment(String),
    /// An address is not a valid URL. Contains the address.
    BadUri(String),
    /// An `EXT-X-DEFINE` tag names no variable, or names one that already
    /// exists. Contains the attributes of the tag.
    BadDefine(String),
    /// The playlist refers to a variable that has no value. Contains the name
    /// of the variable.
    ///
    /// The same error is returned when a variable is missing from the master
    /// playlist that it is imported from, or from the query string that it is
    /// read from.
    Undefined(String),
    /// The values of variables make a line or the whole playlist too long.
    /// Contains the name of the variable that passed the limit.
    TooLong(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAPlaylist => write!(f, "not an HLS playlist"),
            Self::NoVariant => write!(f, "a master playlist with no variant to play"),
            Self::NotMedia => write!(f, "a master playlist, not a media one"),
            Self::BadTag(line) => write!(f, "a tag that does not read: {line}"),
            Self::BadSegment(line) => write!(f, "a segment that is not one: {line}"),
            Self::BadUri(uri) => write!(f, "an address that is not one: {uri}"),
            Self::BadDefine(list) => write!(f, "a variable defined wrongly: {list}"),
            Self::Undefined(name) => write!(f, "a variable that is not defined: {name}"),
            Self::TooLong(name) => write!(f, "a variable that makes it too long: {name}"),
        }
    }
}

impl std::error::Error for Error {}
