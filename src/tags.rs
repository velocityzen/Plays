//! What a file says of itself in its tags, for what shows it: the block,
//! the devices it casts to, and the speakers it plays through.

use media::decoder::MediaInfo;

/// A file's title, who made it, and for a song, the album it's on and
/// whose that is, each there only if the file says.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
}

impl Tags {
    /// The file's, but those of nothing but space.
    pub fn of(info: &MediaInfo) -> Self {
        let given = |tag: &Option<String>| tag.clone().filter(|tag| !tag.trim().is_empty());
        Self {
            title: given(&info.title),
            artist: given(&info.artist),
            album: given(&info.album),
            album_artist: given(&info.album_artist),
        }
    }

    /// A title alone.
    #[cfg(test)]
    pub fn titled(title: &str) -> Self {
        Self {
            title: Some(title.to_owned()),
            ..Self::default()
        }
    }

    /// With those of `others` it doesn't say itself.
    pub fn or(self, others: &Self) -> Self {
        let either = |own: Option<String>, other: &Option<String>| own.or_else(|| other.clone());
        Self {
            title: either(self.title, &others.title),
            artist: either(self.artist, &others.artist),
            album: either(self.album, &others.album),
            album_artist: either(self.album_artist, &others.album_artist),
        }
    }

    /// Who made it, as it's shown where there's room for one: the artist,
    /// or the album's if it has none.
    pub fn by(&self) -> Option<&str> {
        self.artist.as_deref().or(self.album_artist.as_deref())
    }
}

#[cfg(test)]
#[path = "tests/tags.rs"]
mod tests;
