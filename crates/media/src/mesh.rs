//! Reads the mesh with which a file describes how its picture covers a sphere.
//!
//! A mesh is a list of points. Each point has a place around the viewer, and
//! the place in the picture that shows there. VR180 files have one, in the
//! `mshp` box of Google's Spherical Video V2 specification. FFmpeg does not
//! read it.
//!
//! Plays does not draw meshes. [`covers`] finds the meshes that are the same as
//! an equirectangular picture, which Plays draws, with longitude across and
//! latitude down.

use std::borrow::Cow;
use std::f64::consts::{PI, TAU};
use std::io::Read;

use flate2::read::DeflateDecoder;
use subtitles::mp4::boxes;

/// The most bytes of meshes read. The mesh of a VR180 file has 20 KB.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// The most coordinates or points that a mesh has.
const MAX_COUNT: u32 = 1 << 16;

/// How far a point can be from where an equirectangular picture has it, in
/// fractions of the way around. It is half a degree.
const CLOSE: f64 = 1. / 720.;

/// The steps in which a part of the sphere is given, in fractions of it, so
/// that the whole sphere is exactly that.
const STEP: f64 = 1e-4;

/// The place of a point, `x` to the right, `y` up and `z` to the back, and
/// where it is in the picture, `u` from its left and `v` from its bottom.
type Point = [f32; 5];

/// Returns the part of the sphere that the picture of a mesh covers.
///
/// `projection` is the content of the `mshp` box, from its version on, which
/// is also what a Matroska file has. The result is `[left, top, width,
/// height]` in fractions of the whole sphere. If there are two meshes, it is
/// the part of the first one, which is for the left eye.
///
/// Returns `None` if the mesh is not an equirectangular picture, or if it is
/// damaged.
pub(crate) fn covers(projection: &[u8]) -> Option<[f32; 4]> {
    // A version and flags, a checksum, and how the rest is packed.
    let (header, packed) = projection.split_first_chunk::<12>()?;
    if header[0] != 0 {
        return None;
    }
    let meshes = match &header[8..] {
        b"raw " => Cow::Borrowed(packed),
        b"dfl8" => {
            let mut meshes = Vec::new();
            // What comes before damage, or before the limit, can have the
            // first mesh.
            let _ = DeflateDecoder::new(packed)
                .take(MAX_BYTES)
                .read_to_end(&mut meshes);
            Cow::Owned(meshes)
        }
        _ => return None,
    };
    let (_, mesh) = boxes(&meshes).find(|(kind, _)| kind == b"mesh")?;
    equirectangular(&points(mesh)?)
}

/// The points of a `mesh` box. The triangles between them come after them,
/// and aren't read.
fn points(mesh: &[u8]) -> Option<Vec<Point>> {
    let (count, rest) = counted(mesh)?;
    let (coordinates, rest) = rest.split_at_checked(count * 4)?;
    let (coordinates, _) = coordinates.as_chunks::<4>();
    let (count, rest) = counted(rest)?;
    // Each number of a point is a coordinate, told by how many it is after the
    // one of the point before.
    let mut bits = Bits { bytes: rest, at: 0 };
    let width = (2 * coordinates.len()).next_power_of_two().ilog2();
    let mut at = [0; 5];
    (0..count)
        .map(|_| {
            let mut point = [0.; 5];
            for (at, number) in at.iter_mut().zip(&mut point) {
                let step = bits.take(width)?;
                // 0, -1, 1, -2, 2 and so on.
                *at += (step >> 1) ^ -(step & 1);
                let coordinate = coordinates.get(usize::try_from(*at).ok()?)?;
                *number = f32::from_be_bytes(*coordinate);
            }
            Some(point)
        })
        .collect()
}

/// The count that `bytes` start with, and what comes after it.
fn counted(bytes: &[u8]) -> Option<(usize, &[u8])> {
    let (count, rest) = bytes.split_first_chunk::<4>()?;
    let count = u32::from_be_bytes(*count);
    (count <= MAX_COUNT).then_some((count as usize, rest))
}

/// Numbers of any width in bits, one after the other.
struct Bits<'a> {
    bytes: &'a [u8],
    /// How many bits are taken.
    at: usize,
}

impl Bits<'_> {
    /// The next number, `width` bits wide.
    fn take(&mut self, width: u32) -> Option<i64> {
        let mut number = 0;
        for _ in 0..width {
            let byte = self.bytes.get(self.at / 8)?;
            number = number << 1 | i64::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(number)
    }
}

/// The part of the sphere that `points` cover, if longitude goes across their
/// picture and latitude down, both evenly.
fn equirectangular(points: &[Point]) -> Option<[f32; 4]> {
    // Of each point, where it is in the picture and on the sphere, in fractions
    // of each.
    let (mut across, mut down) = (Vec::new(), Vec::new());
    for point in points {
        let [x, y, z, u, v] = point.map(f64::from);
        let level = x.hypot(z);
        let far = level.hypot(y);
        if !(far.is_finite() && far > 1e-3 && u.is_finite() && v.is_finite()) {
            return None;
        }
        down.push((1. - v, 0.5 - y.atan2(level) / PI));
        // All longitudes meet straight up and straight down.
        if level > 0.02 * far {
            across.push((u, x.atan2(-z) / TAU + 0.5));
        }
    }
    across.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Behind the viewer, longitude starts again.
    let mut last = across.first()?.1;
    for (_, longitude) in &mut across {
        *longitude += (last - *longitude).round();
        last = *longitude;
    }
    let (left, width) = line(&across)?;
    let (top, height) = line(&down)?;
    // The middle of the picture is within the sphere.
    let left = left - (left + width / 2. - 0.5).round();
    let [left, top, width, height] =
        [left, top, width, height].map(|part| (part / STEP).round() * STEP);
    let is_part = |start: f64, length: f64| {
        length > STEP && start > -STEP / 2. && start + length < 1. + STEP / 2.
    };
    (is_part(left, width) && is_part(top, height))
        .then(|| [left, top, width, height].map(|part| part as f32))
}

/// Where the line through `points` starts, at 0, and how far it goes up to 1.
/// `None` if a point is not close to it.
fn line(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let first = points.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    let last = points.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let length = (last.1 - first.1) / (last.0 - first.0);
    let start = first.1 - first.0 * length;
    let is_close = |&(at, value): &(f64, f64)| (start + at * length - value).abs() < CLOSE;
    points.iter().all(is_close).then_some((start, length))
}

#[cfg(test)]
#[path = "tests/mesh.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "tests/mesh_properties.rs"]
mod properties;
