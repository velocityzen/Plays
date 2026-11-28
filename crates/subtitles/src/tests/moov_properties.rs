use std::io::Cursor;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::testing::{Placed, mov_text_entry, mov_text_mp4_on, mov_text_sample};

/// A timed text track's region on a picture of any size.
#[hegel::composite]
fn placed(tc: &TestCase) -> Placed {
    let side = || gs::integers::<u32>().min_value(1).max_value(8000);
    let at = || gs::integers::<i32>().min_value(-2000).max_value(2000);
    let length = || gs::integers::<i32>().min_value(0).max_value(8000);
    (
        (tc.draw(side()), tc.draw(side())),
        [
            tc.draw(at()),
            tc.draw(at()),
            tc.draw(length()),
            tc.draw(length()),
        ],
    )
}

#[hegel::test]
fn a_text_tracks_region_and_its_movies_picture_read_back_as_written(tc: TestCase) {
    let placed @ ((width, height), [x, y, wide, high]) = tc.draw(placed());
    let entry = mov_text_entry(tc.draw(gs::integers::<u32>()), [0, 0]);
    let file = mov_text_mp4_on(&entry, &[(1000, mov_text_sample("Hi", &[]))], placed);
    let movie = read(&mut Cursor::new(file));
    assert_eq!(movie.size, Some((f64::from(width), f64::from(height))));
    let [track] = &movie.tracks[..] else {
        panic!("one text track, not {}", movie.tracks.len());
    };
    assert_eq!((track.id, track.code), (1, *b"tx3g"));
    assert_eq!(track.entry, [&[0; 6][..], &[0, 1], &entry].concat()[8..]);
    let region = [x, y, wide, high].map(f64::from);
    assert_eq!(
        [
            track.region.x,
            track.region.y,
            track.region.width,
            track.region.height
        ],
        region
    );
    assert_eq!(movie.track(1).map(|track| track.id), Some(1));
    assert_eq!(movie.track(2), None);
}

#[hegel::test]
fn a_movie_cut_or_changed_anywhere_reads_as_far_as_its_whole(tc: TestCase) {
    let placed = tc.draw(placed());
    let entry = mov_text_entry(0, [0, 0]);
    let mut file = mov_text_mp4_on(&entry, &[(1000, mov_text_sample("Hi", &[]))], placed);
    let changes = tc.draw(gs::vecs(gs::integers::<usize>()).max_size(4));
    for at in changes {
        let at = at % file.len();
        file[at] = tc.draw(gs::integers::<u8>());
    }
    let cut = tc.draw(gs::integers::<usize>().max_value(file.len()));
    file.truncate(cut);
    let movie = read(&mut Cursor::new(file));
    assert!(movie.tracks.len() <= 1);
    for track in &movie.tracks {
        assert!(CODES.contains(&track.code));
        assert!(track.entry.len() as u64 <= MOST);
    }
}

#[hegel::test]
fn any_bytes_are_a_movie_of_text_tracks_alone(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(200));
    let movie = read(&mut Cursor::new(&bytes));
    for track in &movie.tracks {
        assert!(CODES.contains(&track.code));
        assert!(track.entry.len() <= bytes.len());
    }
}
