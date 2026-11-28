//! What an MP4 file's `moov` says of its text tracks that FFmpeg passes
//! over, read from the file: a WebVTT track's sample entry, whose `vttC`
//! header it drops, and where a timed text track's header places it on
//! the picture, whose translation it drops, and how big the picture is
//! in the same pixels.
//!
//! Only each track's header (`tkhd`) and sample descriptions (`stsd`) are
//! read; every other box, the media's too, is seeked past.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The sample entries read: WebVTT's and timed text's.
pub const CODES: [[u8; 4]; 2] = [*b"wvtt", *b"tx3g"];
/// The most of a track's sample descriptions read; a text track's are a
/// few hundred bytes.
const MOST: u64 = 64 * 1024;

/// A text track, as its `trak` describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    /// Its ID, as its header says, which FFmpeg gives its stream.
    pub id: u32,
    pub region: Region,
    /// Its first sample entry's code.
    pub code: [u8; 4],
    /// What its first sample entry holds after its own 8 bytes (reserved,
    /// and its data reference's index): FFmpeg's extradata for timed
    /// text, and a WebVTT track's boxes.
    pub entry: Vec<u8>,
}

/// Where a track is on the movie, in its pixels: its header's matrix's
/// translation, and its width and height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// What a movie's `moov` says of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Movie {
    /// How big its picture is, in its pixels: as big as its biggest track
    /// but its text tracks, its video, says it is; none if none says.
    pub size: Option<(f64, f64)>,
    /// Its text tracks, those whose first sample entry is one of `CODES`.
    pub tracks: Vec<Track>,
}

impl Movie {
    /// Its text track whose ID is `id`, as FFmpeg's stream has it.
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

/// The movie of the MP4 file at `path`; an empty one if it can't be
/// opened.
pub fn read_file(path: &Path) -> Movie {
    File::open(path).map_or_else(|_| Movie::default(), |mut file| read(&mut file))
}

/// The MP4 file `file`'s movie, as far as it's whole and can be read.
pub fn read(file: &mut (impl Read + Seek)) -> Movie {
    let mut movie = Movie::default();
    let Ok(end) = file.seek(SeekFrom::End(0)) else {
        return movie;
    };
    each_box(file, (0, end), &mut |file, kind, span| {
        if kind == *b"moov" {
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
        b"mdia" if entry.is_none() => entry = sample_entry(file, span),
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
    // 16.16.
    let fixed = |at: usize| -> Option<f64> {
        let bytes = header.get(at + 3 * wide..)?.first_chunk::<4>()?;
        Some(f64::from(i32::from_be_bytes(*bytes)) / 65_536.0)
    };
    // Past its layer, group, volume and matrix's first six entries.
    Some((
        u32::from_be_bytes(*id),
        Region {
            x: fixed(64)?,
            y: fixed(68)?,
            width: fixed(76)?,
            height: fixed(80)?,
        },
    ))
}

/// A media box's first sample entry, from `span`, if it's one of `CODES`:
/// its code, and what it holds after its own 8 bytes.
fn sample_entry<F: Read + Seek>(file: &mut F, span: (u64, u64)) -> Option<([u8; 4], Vec<u8>)> {
    let mut found = None;
    each_box(file, span, &mut |file, kind, span| match &kind {
        b"minf" | b"stbl" if found.is_none() => found = sample_entry(file, span),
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
    if !CODES.contains(&code) || length > MOST || content + length > end {
        return None;
    }
    let mut entry = vec![0; usize::try_from(length).ok()?];
    read_span(file, (content, content + length), &mut entry)?;
    Some((code, entry))
}

/// Into `buffer`, as much of `span` as it holds; none if it can't be read.
fn read_span<'a, F: Read + Seek>(
    file: &mut F,
    (start, end): (u64, u64),
    buffer: &'a mut [u8],
) -> Option<&'a [u8]> {
    let length = usize::try_from(end - start).map_or(buffer.len(), |l| l.min(buffer.len()));
    file.seek(SeekFrom::Start(start)).ok()?;
    let buffer = &mut buffer[..length];
    file.read_exact(buffer).ok()?;
    Some(buffer)
}

/// `each` box from `span`'s start to its end, its type and the span of
/// its content, as far as they're whole and their headers can be read.
fn each_box<F: Read + Seek>(
    file: &mut F,
    (mut at, end): (u64, u64),
    each: &mut impl FnMut(&mut F, [u8; 4], (u64, u64)),
) {
    while at.checked_add(8).is_some_and(|after| after <= end) {
        let mut header = [0; 16];
        let Some(header) = read_span(file, (at, end), &mut header) else {
            return;
        };
        let (Some(size), Some(&kind)) = (
            header.first_chunk::<4>(),
            header.get(4..).and_then(<[u8]>::first_chunk::<4>),
        ) else {
            return;
        };
        let (content, next) = match u32::from_be_bytes(*size) {
            0 => (at + 8, Some(end)),
            1 => {
                let Some(large) = header.get(8..).and_then(<[u8]>::first_chunk::<8>) else {
                    return;
                };
                let size = u64::from_be_bytes(*large);
                (at + 16, at.checked_add(size).filter(|_| size >= 16))
            }
            size => (
                at + 8,
                at.checked_add(u64::from(size)).filter(|_| size >= 8),
            ),
        };
        let Some(next) = next.filter(|next| *next <= end) else {
            return;
        };
        each(file, kind, (content, next));
        at = next;
    }
}

#[cfg(test)]
#[path = "tests/moov.rs"]
mod tests;
