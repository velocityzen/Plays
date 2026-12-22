//! Why a playlist is not read.

use std::fmt;

/// Why a playlist is not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// It does not start with `#EXTM3U`.
    NotAPlaylist,
    /// A master playlist that lists no variant.
    NoVariant,
    /// A master playlist, where a media one was read.
    NotMedia,
    /// A tag whose value does not read, as written.
    BadTag(String),
    /// A segment with no length or no address, as written.
    BadSegment(String),
    /// An address that is not one.
    BadUri(String),
    /// An `EXT-X-DEFINE` that defines no variable, or one again.
    BadDefine(String),
    /// A variable used, imported or taken from the address, that is not
    /// there.
    Undefined(String),
    /// Variables whose values make a line or the playlist too long: the
    /// one that does.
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
