//! Finds the meshes of 360° and 180° video in a file.
//!
//! A mesh is one way to describe how a picture covers the sphere around the
//! viewer. FFmpeg reads the others ([`Spherical::of`]) and passes over
//! meshes. This module reads them from the description of the video tracks of
//! an MP4, QuickTime, Matroska or WebM file. [`mesh`] says what a mesh means.
//!
//! Only the headers of the file are read. The media data is skipped.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use ffmpeg_next::format::context::Input;
use ffmpeg_next::format::stream::Disposition;
use ffmpeg_next::media;
use ffmpeg_safe::{Spherical, SphericalProjection};
use subtitles::mp4::{boxes, each_box, read_span};

use super::{StreamInfo, cover_tag};
use crate::mesh;

/// The most bytes read of the description of a track in MP4, or of all tracks
/// in Matroska.
const MAX_DESCRIPTION_BYTES: u64 = 4 * 1024 * 1024;

/// The length of the fields of a video track's description in MP4, before the
/// boxes in it.
const VIDEO_FIELDS: usize = 78;

/// The IDs of the elements in Matroska.
mod id {
    pub(super) const SEGMENT: u32 = 0x1853_8067;
    pub(super) const TRACKS: u32 = 0x1654_AE6B;
    pub(super) const CLUSTER: u32 = 0x1F43_B675;
    pub(super) const TRACK: u32 = 0xAE;
    pub(super) const VIDEO: u32 = 0xE0;
    pub(super) const PROJECTION: u32 = 0x7670;
    pub(super) const PROJECTION_TYPE: u32 = 0x7671;
    pub(super) const PROJECTION_PRIVATE: u32 = 0x7672;
    /// Yaw, pitch and roll.
    pub(super) const POSE: [u32; 3] = [0x7673, 0x7674, 0x7675];
}

/// The number of the projection in Matroska that is a mesh.
const MESH: u8 = 3;

/// Adds to `streams`, those of `input`, what the file at `path` says about
/// its projection in a mesh.
pub(super) fn add_meshes(path: &Path, input: &Input, streams: &mut [StreamInfo]) {
    let videos: Vec<usize> = input
        .streams()
        .filter(|stream| {
            stream.parameters().medium() == media::Type::Video
                && !stream.disposition().contains(Disposition::ATTACHED_PIC)
        })
        .map(|stream| stream.index())
        .collect();
    if (videos.iter()).all(|&index| streams[index].immersive.spherical.is_some()) {
        return;
    }
    let Ok(mut file) = File::open(path) else {
        return;
    };
    let format = input.format();
    let found = if cover_tag::is_mp4(format.name()) {
        in_mp4(&mut file)
    } else if format.name().split(',').any(|name| name == "matroska") {
        in_matroska(&mut file)
    } else {
        return;
    };
    // Matroska's streams have no ID to tell them by, but the order is the same.
    if found.len() == videos.len() {
        for (index, spherical) in videos.into_iter().zip(found) {
            let immersive = &mut streams[index].immersive;
            immersive.spherical = immersive.spherical.or(spherical);
        }
    }
}

/// How a picture covers the sphere: as the mesh in `projection` says, turned
/// by the yaw, pitch and roll of `pose`.
fn spherical(projection: &[u8], pose: [f32; 3]) -> Option<Spherical> {
    let covers = mesh::covers(projection)?;
    Some(Spherical {
        projection: SphericalProjection::Equirectangular { covers },
        turned: pose,
    })
}

/// What each video track of an MP4 file says in a mesh.
fn in_mp4(file: &mut (impl Read + Seek)) -> Vec<Option<Spherical>> {
    let mut found = Vec::new();
    let Ok(end) = file.seek(SeekFrom::End(0)) else {
        return found;
    };
    let mut read_moov = false;
    each_box(file, (0, end), &mut |file, kind, span| {
        if kind == *b"moov" && !read_moov {
            read_moov = true;
            each_box(file, span, &mut |file, kind, span| {
                if kind == *b"trak" {
                    let mut track = Track::default();
                    track.read(file, span, 0);
                    if track.is_video {
                        found.push(track.spherical);
                    }
                }
            });
        }
    });
    found
}

/// A track of an MP4 file.
#[derive(Default)]
struct Track {
    is_video: bool,
    spherical: Option<Spherical>,
}

impl Track {
    /// Reads the boxes from `span`, which are `depth` down in the track.
    fn read<F: Read + Seek>(&mut self, file: &mut F, span: (u64, u64), depth: usize) {
        each_box(file, span, &mut |file, kind, span| match (depth, &kind) {
            (0, b"mdia") | (1, b"minf") | (2, b"stbl") => self.read(file, span, depth + 1),
            (1, b"hdlr") => {
                let mut handler = [0; 12];
                let handler = read_span(file, span, &mut handler);
                self.is_video = handler.is_some_and(|handler| handler.ends_with(b"vide"));
            }
            (3, b"stsd") => {
                let description = whole(file, span);
                self.spherical = description.and_then(|bytes| in_description(&bytes));
            }
            _ => {}
        });
    }
}

/// The bytes of `span`, if there are not too many.
fn whole<F: Read + Seek>(file: &mut F, (start, end): (u64, u64)) -> Option<Vec<u8>> {
    let length = end
        .checked_sub(start)
        .filter(|length| *length <= MAX_DESCRIPTION_BYTES)?;
    let mut bytes = vec![0; usize::try_from(length).ok()?];
    read_span(file, (start, end), &mut bytes)?;
    Some(bytes)
}

/// What the first of the descriptions in an `stsd` box says in a mesh.
fn in_description(descriptions: &[u8]) -> Option<Spherical> {
    let within = |bytes, wanted: &[u8; 4]| {
        boxes(bytes)
            .find(|(kind, _)| kind == wanted)
            .map(|(_, content)| content)
    };
    // Past their version, flags and count.
    let (_, description) = boxes(descriptions.get(8..)?).next()?;
    let video = within(description.get(VIDEO_FIELDS..)?, b"sv3d")?;
    let projection = within(video, b"proj")?;
    // YouTube has a name of its own for the same box.
    let mesh = within(projection, b"mshp").or_else(|| within(projection, b"ytmp"))?;
    let (angles, _) = within(projection, b"prhd")?.get(4..16)?.as_chunks::<4>();
    let pose = std::array::from_fn(|i| {
        let degrees = f64::from(i32::from_be_bytes(angles[i])) / 65_536.;
        degrees as f32
    });
    spherical(mesh, pose)
}

/// What each video track of a Matroska file says in a mesh.
fn in_matroska(file: &mut (impl Read + Seek)) -> Vec<Option<Spherical>> {
    let tracks = file
        .seek(SeekFrom::End(0))
        .ok()
        .and_then(|end| find(file, (0, end), id::SEGMENT))
        .and_then(|segment| find(file, segment, id::TRACKS))
        .and_then(|tracks| whole(file, tracks))
        .unwrap_or_default();
    elements(&tracks)
        .filter(|(id, _)| *id == id::TRACK)
        .filter_map(|(_, track)| child(track, id::VIDEO))
        .map(|video| in_projection(child(video, id::PROJECTION)?))
        .collect()
}

/// What a `Projection` element says in a mesh.
fn in_projection(projection: &[u8]) -> Option<Spherical> {
    if child(projection, id::PROJECTION_TYPE)?.last() != Some(&MESH) {
        return None;
    }
    let pose = id::POSE.map(|id| child(projection, id).map_or(0., float));
    spherical(child(projection, id::PROJECTION_PRIVATE)?, pose)
}

/// The content of the first element `wanted` in `bytes`.
fn child(bytes: &[u8], wanted: u32) -> Option<&[u8]> {
    let mut elements = elements(bytes);
    elements.find_map(|(id, content)| (id == wanted).then_some(content))
}

/// A number with a fraction, which is 0 if it has no bytes.
fn float(bytes: &[u8]) -> f32 {
    match (bytes.as_array(), bytes.as_array()) {
        (Some(bytes), _) => f32::from_be_bytes(*bytes),
        (_, Some(bytes)) => f64::from_be_bytes(*bytes) as f32,
        _ => 0.,
    }
}

/// The elements that `bytes` hold, each its ID and content, as far as they
/// are whole.
fn elements(mut rest: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    std::iter::from_fn(move || {
        let (id, length, size) = header(rest)?;
        let after = &rest[length..];
        let size = size.map_or(Some(after.len()), |size| usize::try_from(size).ok())?;
        let (content, next) = after.split_at_checked(size)?;
        rest = next;
        Some((id, content))
    })
}

/// Where the content of the first element `wanted` is, of those from the span
/// `(at, end)` of `file`. The media data, which is most of a file, comes after
/// all that is looked for.
fn find<F: Read + Seek>(
    file: &mut F,
    (mut at, end): (u64, u64),
    wanted: u32,
) -> Option<(u64, u64)> {
    while at < end {
        let mut bytes = [0; 12];
        let (id, length, size) = header(read_span(file, (at, end), &mut bytes)?)?;
        let start = at + length as u64;
        let next = size.map_or(Some(end), |size| start.checked_add(size))?;
        if id == wanted {
            return Some((start, next.min(end)));
        }
        if id == id::CLUSTER {
            return None;
        }
        at = next;
    }
    None
}

/// The header that `bytes` start with: the element's ID, how long the header
/// is, and how long the content is, which is `None` if it goes on to the end.
fn header(bytes: &[u8]) -> Option<(u32, usize, Option<u64>)> {
    // The bits that are 0 before the first 1 say how many more bytes there are.
    let long = |bytes: &[u8], most: usize| {
        let length = bytes.first()?.leading_zeros() as usize + 1;
        (length <= most && length <= bytes.len()).then_some(length)
    };
    let number =
        |bytes: &[u8]| (bytes.iter()).fold(0_u64, |number, byte| number << 8 | u64::from(*byte));
    let id_length = long(bytes, 4)?;
    let (id, rest) = bytes.split_at(id_length);
    let size_length = long(rest, 8)?;
    let most = (1 << (7 * size_length)) - 1;
    let size = number(&rest[..size_length]) & most;
    Some((
        u32::try_from(number(id)).ok()?,
        id_length + size_length,
        (size != most).then_some(size),
    ))
}

#[cfg(test)]
#[path = "tests/projection.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/projection_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/projection_samples.rs"]
mod samples;
