//! What a file says of itself in its tags, for what shows it: a block and
//! its playlist, the devices it casts to, and the speakers it plays
//! through.

use std::ffi::CStr;
use std::path::Path;

use anyhow::{Context as _, Result};
use ffmpeg::format::context::Input;
use ffmpeg::format::stream::Disposition;
use ffmpeg_next as ffmpeg;

use super::decoder;

/// A file's title, who made it and when, and for a song, the album it's
/// on, whose that is, and where on it, each there only if the file says.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    /// Its place on its disc, and its disc's among the album's, from 1.
    pub track: Option<u32>,
    pub disc: Option<u32>,
    pub year: Option<u32>,
}

impl Tags {
    /// Those of the file at `path`, as `MediaInfo` has them of one that
    /// plays, read without playing it.
    ///
    /// Reads the disk, so not for the UI thread.
    pub fn read(path: &Path) -> Result<Self> {
        let input = ffmpeg_safe::input_file(path)
            .with_context(|| format!("could not read the tags of {}", path.display()))?;
        let streams = input.streams();
        let video = decoder::best_video(&input)
            .is_some_and(|video| !video.disposition().contains(Disposition::ATTACHED_PIC));
        let sound = (!video)
            .then(|| streams.best(ffmpeg::media::Type::Audio))
            .flatten()
            .map(|sound| sound.index());
        Ok(Self::of(&input, sound))
    }

    /// Those of `input`: the file's, or, where it has none, those of its
    /// stream `sound`, as a file with only sound may keep them there, which
    /// Ogg does.
    pub(crate) fn of(input: &Input, sound: Option<usize>) -> Self {
        let tag = |key: &CStr| {
            ffmpeg_safe::tag(&input.metadata(), key).or_else(|| {
                let stream = input.stream(sound?)?;
                ffmpeg_safe::tag(&stream.metadata(), key)
            })
        };
        Self {
            title: tag(c"title"),
            artist: tag(c"artist"),
            album: tag(c"album"),
            album_artist: tag(c"album_artist"),
            track: tag(c"track").as_deref().and_then(place),
            disc: tag(c"disc").as_deref().and_then(place),
            // As Matroska has it, for a film.
            year: (tag(c"date").as_deref().and_then(year))
                .or_else(|| tag(c"date_released").as_deref().and_then(year)),
        }
    }

    /// A title alone.
    #[cfg(any(test, feature = "testing"))]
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
            track: self.track.or(others.track),
            disc: self.disc.or(others.disc),
            year: self.year.or(others.year),
        }
    }

    /// Who made it, as it's shown where there's room for one: the artist,
    /// or the album's if it has none.
    pub fn by(&self) -> Option<&str> {
        self.artist.as_deref().or(self.album_artist.as_deref())
    }
}

/// The place a track's or a disc's tag says: "3", "03" or "3/12". None for
/// 0, which stands for none.
fn place(tag: &str) -> Option<u32> {
    let place = tag.split('/').next()?.trim().parse().ok()?;
    (place > 0).then_some(place)
}

/// The year a date's tag starts with: "1998", or "1998-04-20T07:00:00Z".
/// None for one of zeros, which stands for none.
fn year(tag: &str) -> Option<u32> {
    let digits = tag.bytes().take_while(u8::is_ascii_digit).count();
    // A date with no dashes, "19980420", is a year first too.
    let year = tag.get(..4).filter(|_| matches!(digits, 4 | 8))?;
    year.parse().ok().filter(|&year| year > 0)
}

#[cfg(test)]
#[path = "tests/tags.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/tags_properties.rs"]
mod properties;
