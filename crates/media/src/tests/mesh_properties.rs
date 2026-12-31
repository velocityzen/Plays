use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{HALF, covering};
use super::*;

/// A start and a length within the whole, in steps of `STEP`.
#[hegel::composite]
fn part(tc: &TestCase) -> (f32, f32) {
    let length = tc.draw(gs::integers::<u32>().min_value(100).max_value(10_000));
    let start = tc.draw(gs::integers::<u32>().max_value(10_000 - length));
    let of_whole = |steps: u32| (f64::from(steps) * STEP) as f32;
    (of_whole(start), of_whole(length))
}

#[hegel::test]
fn any_part_of_the_sphere_reads_back_as_written(tc: TestCase) {
    let (left, width) = tc.draw(part());
    let (top, height) = tc.draw(part());
    let written = [left, top, width, height];
    let read = covers(&covering(written)).expect("a part");
    for (read, written) in read.into_iter().zip(written) {
        assert!((read - written).abs() < 1.5 * STEP as f32, "{read:?}");
    }
}

#[hegel::test]
fn a_mesh_cut_or_changed_anywhere_covers_a_part_of_the_sphere_or_nothing(tc: TestCase) {
    let mut mesh = covering(HALF);
    if tc.draw(gs::booleans()) {
        // Not packed, so that a change gets to the points.
        let mut unpacked = Vec::new();
        DeflateDecoder::new(&mesh[12..])
            .read_to_end(&mut unpacked)
            .unwrap();
        mesh = [&mesh[..8], b"raw ", &unpacked].concat();
    }
    let changes = tc.draw(gs::vecs(gs::integers::<usize>()).max_size(4));
    for at in changes {
        let at = at % mesh.len();
        mesh[at] = tc.draw(gs::integers::<u8>());
    }
    let cut = tc.draw(gs::integers::<usize>().max_value(mesh.len()));
    mesh.truncate(cut);
    if let Some([left, top, width, height]) = covers(&mesh) {
        assert!(left >= 0. && top >= 0. && width > 0. && height > 0.);
        assert!(left + width < 1.001 && top + height < 1.001);
    }
}
