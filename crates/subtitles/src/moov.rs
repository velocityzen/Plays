//! Reads the description of the text tracks in an MP4 file.
//!
//! The description is in the `moov` box of the file. FFmpeg does not give all
//! of it: it drops the header of a WebVTT track, and the position of a timed
//! text track on the picture.
//!
//! Only the headers of the tracks and the descriptions of their samples are
//! read. The media itself is skipped.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::mp4::{each_box, read_span};

/// Codes of the tracks that are read: WebVTT and timed text.
pub const CODES: [[u8; 4]; 2] = [*b"wvtt", *b"tx3g"];
/// The most of a track's sample descriptions read; a text track's are a
/// few hundred bytes.
const MAX_DESCRIPTION_BYTES: u64 = 64 * 1024;
/// How deep in the file a box is read at most, as FFmpeg reads them: a
/// track's sample descriptions are 6 down.
pub(crate) const MAX_DEPTH: usize = 10;

/// The description of a text track.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    /// ID of the track, which is also the ID of its stream in FFmpeg.
    pub id: u32,
    /// Position and size of the track on the picture.
    pub region: Region,
    /// Code of the first sample entry, which is one of [`CODES`].
    pub code: [u8; 4],
    /// Contents of the first sample entry, without its first 8 bytes.
    ///
    /// For timed text, it is the same data as the extradata that FFmpeg gives.
    /// For WebVTT, it is a list of boxes.
    pub entry: Vec<u8>,
}

/// The position and the size of a track, in pixels of the movie.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Region {
    /// Distance from the left of the picture.
    pub x: f64,
    /// Distance from the top of the picture.
    pub y: f64,
    /// Width of the track.
    pub width: f64,
    /// Height of the track.
    pub height: f64,
}

/// The size and the text tracks of an MP4 file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Movie {
    /// Width and height of the picture, in pixels of the movie.
    ///
    /// It is the size of the largest track that is not a text track. `None` if
    /// no such track has a size.
    pub size: Option<(f64, f64)>,
    /// Text tracks whose code is one of [`CODES`].
    pub tracks: Vec<Track>,
}

impl Movie {
    /// Returns the text track with the given ID, or `None` if there is none.
    pub fn track(&self, id: i32) -> Option<&Track> {
        let id = u32::try_from(id).ok()?;
        self.tracks.iter().find(|track| track.id == id)
    }
}

/// A track, as its `trak` describes it.
enum Trak {
    Text(Track),
    /// Another, and where it is.
    Other(Region),
}

/// Reads the description from the MP4 file at `path`.
///
/// Returns an empty [`Movie`] if the file cannot be opened.
pub fn read_file(path: &Path) -> Movie {
    File::open(path).map_or_else(|_| Movie::default(), |mut file| read(&mut file))
}

/// Reads the description from an open MP4 file.
///
/// Only the first `moov` box is read. If it is damaged, the result has the
/// part that can be read.
pub fn read(file: &mut (impl Read + Seek)) -> Movie {
    let mut movie = Movie::default();
    let Ok(end) = file.seek(SeekFrom::End(0)) else {
        return movie;
    };
    let mut read_moov = false;
    each_box(file, (0, end), &mut |file, kind, span| {
        if kind == *b"moov" && !read_moov {
            read_moov = true;
            each_box(
                file,
                span,
                &mut |file, kind, span| match trak(file, kind, span) {
                    Some(Trak::Text(track)) => movie.tracks.push(track),
                    Some(Trak::Other(Region { width, height, .. })) => {
                        let area = |(width, height): (f64, f64)| width * height;
                        if area((width, height)) > movie.size.map_or(0.0, area) {
                            movie.size = Some((width, height));
                        }
                    }
                    None => {}
                },
            );
        }
    });
    movie
}

/// The track a `trak` box from `span` describes; none if it's another box
/// or has no header.
fn trak<F: Read + Seek>(file: &mut F, kind: [u8; 4], span: (u64, u64)) -> Option<Trak> {
    if kind != *b"trak" {
        return None;
    }
    let mut header = None;
    let mut entry = None;
    each_box(file, span, &mut |file, kind, span| match &kind {
        b"tkhd" => header = header.or_else(|| read_header(file, span)),
        b"mdia" if entry.is_none() => entry = sample_entry(file, span, 4),
        _ => {}
    });
    let (id, region) = header?;
    Some(match entry {
        Some((code, entry)) => Trak::Text(Track {
            id,
            region,
            code,
            entry,
        }),
        None => Trak::Other(region),
    })
}

/// A track header's track ID and region, from `span`.
fn read_header<F: Read + Seek>(file: &mut F, (start, end): (u64, u64)) -> Option<(u32, Region)> {
    let mut header = [0; 96];
    let header = read_span(file, (start, end), &mut header)?;
    // Its two times, before its ID, and its duration, after, are 8 bytes
    // long in version 1, else 4.
    let wide = usize::from(*header.first()? == 1) * 4;
    let id = header.get(12 + 2 * wide..)?.first_chunk::<4>()?;
    // 16.16: the matrix's translation either way, the size not less than
    // none.
    let bytes = |at: usize| header.get(at + 3 * wide..)?.first_chunk::<4>().copied();
    let place = |at: usize| Some(f64::from(i32::from_be_bytes(bytes(at)?)) / 65_536.0);
    let size = |at: usize| Some(f64::from(u32::from_be_bytes(bytes(at)?)) / 65_536.0);
    // Past its layer, group, volume and matrix's first six entries.
    Some((
        u32::from_be_bytes(*id),
        Region {
            x: place(64)?,
            y: place(68)?,
            width: size(76)?,
            height: size(80)?,
        },
    ))
}

/// A media box's first sample entry, from `span`, whose boxes are `depth`
/// down in the file, if it's one of `CODES`: its code, and what it holds
/// after its own 8 bytes. None deeper than `MAX_DEPTH` is read.
fn sample_entry<F: Read + Seek>(
    file: &mut F,
    span: (u64, u64),
    depth: usize,
) -> Option<([u8; 4], Vec<u8>)> {
    let mut found = None;
    each_box(file, span, &mut |file, kind, span| match &kind {
        b"minf" | b"stbl" if found.is_none() && depth < MAX_DEPTH => {
            found = sample_entry(file, span, depth + 1);
        }
        b"stsd" if found.is_none() => found = first_entry(file, span),
        _ => {}
    });
    found
}

/// The first of the sample descriptions from `span`, if it's one of
/// `CODES`, and no longer than `MOST`.
fn first_entry<F: Read + Seek>(
    file: &mut F,
    (start, end): (u64, u64),
) -> Option<([u8; 4], Vec<u8>)> {
    // Its version, flags and count, then the entry's size and code.
    let mut header = [0; 16];
    let header = read_span(file, (start, end), &mut header)?;
    let size = header.get(8..)?.first_chunk::<4>()?;
    let code = *header.get(12..)?.first_chunk::<4>()?;
    // Past its own 8 bytes.
    let length = u64::from(u32::from_be_bytes(*size)).checked_sub(16)?;
    let content = start + 24;
    if !CODES.contains(&code) || length > MAX_DESCRIPTION_BYTES || content + length > end {
        return None;
    }
    let mut entry = vec![0; usize::try_from(length).ok()?];
    read_span(file, (content, content + length), &mut entry)?;
    Some((code, entry))
}

#[cfg(test)]
#[path = "tests/moov.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/moov_properties.rs"]
mod properties;
