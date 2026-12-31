use std::io::Write;

use flate2::Compression;
use flate2::write::DeflateEncoder;
use subtitles::testing::mp4_box;

use super::*;

/// The half of the sphere in front, as `covers` has it.
pub(crate) const HALF: [f32; 4] = [0.25, 0., 0.5, 1.];

/// How many steps a mesh has across and down.
const STEPS: usize = 16;

/// The points of an equirectangular picture that covers this part of the
/// sphere, in rows.
fn grid([left, top, width, height]: [f32; 4]) -> Vec<Point> {
    let step = |at: usize| at as f64 / STEPS as f64;
    (0..=STEPS)
        .flat_map(|row| (0..=STEPS).map(move |column| (step(column), step(row))))
        .map(|(across, down)| {
            let longitude = (f64::from(left) + across * f64::from(width) - 0.5) * TAU;
            let latitude = (0.5 - f64::from(top) - down * f64::from(height)) * PI;
            let level = latitude.cos();
            let place = [
                longitude.sin() * level,
                latitude.sin(),
                -longitude.cos() * level,
            ];
            [place[0], place[1], place[2], across, 1. - down].map(|number| number as f32)
        })
        .collect()
}

/// A `mesh` box of `points`, with one list of triangles after them.
fn mesh_box(points: &[Point]) -> Vec<u8> {
    let mut coordinates: Vec<f32> = points.iter().flatten().copied().collect();
    coordinates.sort_by(f32::total_cmp);
    coordinates.dedup_by_key(|number| number.to_bits());
    let place = |number: &f32| {
        coordinates
            .binary_search_by(|other| other.total_cmp(number))
            .unwrap() as i64
    };
    let width = (2 * coordinates.len()).next_power_of_two().ilog2();
    let mut bits = Vec::new();
    let mut last = [0; 5];
    for point in points {
        for (last, number) in last.iter_mut().zip(point) {
            let step = place(number) - *last;
            *last += step;
            let packed = step << 1 ^ step >> 63;
            bits.extend((0..width).rev().map(|bit| packed >> bit & 1 == 1));
        }
    }
    let packed: Vec<u8> = bits
        .chunks(8)
        .map(|bits| {
            (bits.iter().enumerate()).fold(0, |byte, (i, on)| byte | u8::from(*on) << (7 - i))
        })
        .collect();
    let count = |count: usize| (count as u32).to_be_bytes();
    let numbers: Vec<u8> = coordinates.iter().flat_map(|n| n.to_be_bytes()).collect();
    let content = [
        &count(coordinates.len())[..],
        &numbers,
        &count(points.len()),
        &packed,
        &[0, 0, 0, 1, 0, 1, 0, 0, 0, 0],
    ];
    mp4_box(b"mesh", &content.concat())
}

/// What an `mshp` box holds: `meshes`, packed as `packing` says.
fn projection(packing: &[u8; 4], meshes: &[u8]) -> Vec<u8> {
    let mut packed = meshes.to_vec();
    if packing == b"dfl8" {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(meshes).unwrap();
        packed = encoder.finish().unwrap();
    }
    [&[0; 8][..], packing, &packed].concat()
}

/// What an `mshp` box holds for an equirectangular picture that covers this
/// part of the sphere.
pub(crate) fn covering(part: [f32; 4]) -> Vec<u8> {
    projection(b"dfl8", &mesh_box(&grid(part)))
}

/// What `covers` finds for one mesh of `points`.
fn found(points: &[Point]) -> Option<[f32; 4]> {
    covers(&projection(b"raw ", &mesh_box(points)))
}

#[test]
fn a_mesh_says_which_part_of_the_sphere_its_picture_covers() {
    for part in [
        [0., 0., 1., 1.],
        HALF,
        // A lens of 207.5°.
        [0.2118, 0., 0.5764, 1.],
        [0.1, 0.2, 0.3, 0.4],
        [0., 0.25, 1., 0.5],
    ] {
        for packing in [b"raw ", b"dfl8"] {
            let mesh = projection(packing, &mesh_box(&grid(part)));
            assert_eq!(covers(&mesh), Some(part), "{part:?}");
        }
    }
}

#[test]
fn the_first_of_two_meshes_is_for_the_left_eye() {
    let two = [mesh_box(&grid(HALF)), mesh_box(&grid([0., 0., 1., 1.]))].concat();
    assert_eq!(covers(&projection(b"dfl8", &two)), Some(HALF));
    // The boxes between and after them are passed over.
    let others = [mp4_box(b"skip", b"any"), two].concat();
    assert_eq!(covers(&projection(b"raw ", &others)), Some(HALF));
}

#[test]
fn how_far_away_its_points_are_does_not_matter() {
    let far = |[x, y, z, u, v]: Point| [x * 50., y * 50., z * 50., u, v];
    let points: Vec<_> = grid(HALF).into_iter().map(far).collect();
    assert_eq!(found(&points), Some(HALF));
}

#[test]
fn a_mesh_that_is_no_equirectangular_picture_covers_nothing_known() {
    let changed =
        |change: fn(Point) -> Point| -> Vec<_> { grid(HALF).into_iter().map(change).collect() };
    for (what, points) in [
        ("mirrored", changed(|[x, y, z, u, v]| [-x, y, z, u, v])),
        ("upside down", changed(|[x, y, z, u, v]| [x, -y, z, u, v])),
        // The half of a frame with both eyes.
        ("half", changed(|[x, y, z, u, v]| [x, y, z, u / 2., v])),
        ("uneven", changed(|[x, y, z, u, v]| [x, y, z, u * u, v])),
        // A flat picture in front, and the view of a fisheye lens.
        (
            "flat",
            changed(|[_, _, _, u, v]| [u - 0.5, v - 0.5, -1., u, v]),
        ),
        (
            "fisheye",
            changed(|[x, y, z, _, _]| [x, y, z, x / 2. + 0.5, y / 2. + 0.5]),
        ),
        ("nowhere", changed(|[_, _, _, u, v]| [0., 0., 0., u, v])),
        (
            "no number",
            changed(|[_, y, z, u, v]| [f32::NAN, y, z, u, v]),
        ),
        ("no picture", changed(|[x, y, z, _, _]| [x, y, z, 0.5, 0.5])),
        ("one point", grid(HALF)[..1].to_vec()),
        ("no point", Vec::new()),
    ] {
        assert_eq!(found(&points), None, "{what}");
    }
}

#[test]
fn a_damaged_or_an_unknown_mesh_covers_nothing_known() {
    let mesh = mesh_box(&grid(HALF));
    let good = projection(b"dfl8", &mesh);
    let newer = [&[1], &good[1..]].concat();
    let unknown = [&good[..8], b"zstd", &good[12..]].concat();
    for (what, bytes) in [
        ("empty", &[][..]),
        ("cut in its header", &good[..11]),
        ("cut in its points", &good[..good.len() / 2]),
        ("of a newer version", &newer),
        ("packed in an unknown way", &unknown),
        (
            "without a mesh",
            &projection(b"raw ", &mp4_box(b"skip", &mesh)),
        ),
    ] {
        assert_eq!(covers(bytes), None, "{what}");
    }
    // Counts that the box does not have, or that would take much memory.
    for (at, count) in [(8, 2_u32), (8, MAX_COUNT + 1), (8, u32::MAX), (8, 0)] {
        let mut mesh = mesh.clone();
        mesh[at..at + 4].copy_from_slice(&count.to_be_bytes());
        assert_eq!(covers(&projection(b"raw ", &mesh)), None, "{count}");
    }
}

/// A file of a few KB can hold many GB of zeros.
#[test]
fn a_mesh_that_unpacks_to_too_much_is_read_only_in_part() {
    let zeros = vec![0; usize::try_from(MAX_BYTES).unwrap()];
    let after = [mp4_box(b"skip", &zeros), mesh_box(&grid(HALF))].concat();
    assert_eq!(covers(&projection(b"dfl8", &after)), None);
    let before = [mesh_box(&grid(HALF)), mp4_box(b"skip", &zeros)].concat();
    assert_eq!(covers(&projection(b"dfl8", &before)), Some(HALF));
}
