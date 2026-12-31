use std::io::Cursor;

use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{matroska_of_half, mp4_of_half};
use super::*;

/// What `bytes` say, read as both kinds of file.
fn read(bytes: &[u8]) -> Vec<Option<Spherical>> {
    let mut file = Cursor::new(bytes);
    [in_mp4(&mut file), in_matroska(&mut file)].concat()
}

#[hegel::test]
fn a_file_cut_or_changed_anywhere_says_something_or_nothing(tc: TestCase) {
    let is_mp4 = tc.draw(gs::booleans());
    let mut file = if is_mp4 {
        mp4_of_half()
    } else {
        matroska_of_half()
    };
    let changes = tc.draw(gs::vecs(gs::integers::<usize>()).max_size(6));
    for at in changes {
        // Most changes are among the headers, before the mesh.
        let at = at % file.len().min(400);
        file[at] = tc.draw(gs::integers::<u8>());
    }
    let cut = tc.draw(gs::integers::<usize>().max_value(file.len()));
    file.truncate(cut);
    assert!(read(&file).len() <= 1);
}

#[hegel::test]
fn any_bytes_say_nothing(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(300));
    assert!(read(&bytes).into_iter().flatten().next().is_none());
}
