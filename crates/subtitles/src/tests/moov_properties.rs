use std::io::Cursor;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::testing::{Placed, mov_text_entry, mov_text_mp4_on, mov_text_sample};

/// A timed text track's region on a picture of any size.
#[hegel::composite]
fn placed(tc: &TestCase) -> Placed {
    // As far as a header's 16.16 numbers hold: its size unsigned, its
    // place either way.
    let side = || gs::integers::<u32>().min_value(1).max_value(0xFFFF);
    let at = || gs::integers::<i32>().min_value(-0x8000).max_value(0x7FFF);
    let length = || gs::integers::<i32>().min_value(0).max_value(0xFFFF);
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

/// A track header of either version, its ID and region any, read from a
/// box as long as any part of it: as far as its size, its ID and region;
/// short of it, none.
#[hegel::test]
fn a_track_header_is_none_short_of_its_size(tc: TestCase) {
    let version = tc.draw(gs::integers::<u8>().max_value(1));
    let id = tc.draw(gs::integers::<u32>());
    let [x, y] = [(); 2].map(|()| tc.draw(gs::integers::<i32>()));
    let [width, height] = [(); 2].map(|()| tc.draw(gs::integers::<u32>()));
    // Its times and duration 8 bytes long in version 1, else 4.
    let time = if version == 1 { 8 } else { 4 };
    let mut header = vec![version, 0, 0, 0];
    header.extend(vec![0xAB; 2 * time]);
    header.extend(id.to_be_bytes());
    header.extend([0xAB; 4]);
    header.extend(vec![0xAB; time]);
    // Its reserved bytes, layer, group, volume, and its matrix's first
    // six entries, then its translation.
    header.extend([0xAB; 8 + 8 + 24]);
    header.extend(x.to_be_bytes());
    header.extend(y.to_be_bytes());
    header.extend([0xAB; 4]);
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    let whole = header.len();
    let length = tc.draw(hegel::one_of!(
        gs::integers::<usize>().max_value(whole + 8),
        gs::integers::<usize>()
            .min_value(whole - 8)
            .max_value(whole)
    ));
    let mut file = header.clone();
    file.resize(length, 0xAB);
    let read = read_header(&mut Cursor::new(&file), (0, length as u64));
    if length < whole {
        assert_eq!(read, None, "{length} of {whole}");
    } else {
        let region = Region {
            x: f64::from(x) / 65_536.0,
            y: f64::from(y) / 65_536.0,
            width: f64::from(width) / 65_536.0,
            height: f64::from(height) / 65_536.0,
        };
        assert_eq!(read, Some((id, region)));
    }
}

#[hegel::test]
fn a_movie_cut_or_changed_anywhere_reads_as_far_as_its_whole(tc: TestCase) {
    let placed = tc.draw(placed());
    let entry = mov_text_entry(0, [0, 0]);
    let whole = mov_text_mp4_on(&entry, &[(1000, mov_text_sample("Hi", &[]))], placed);
    let mut file = whole.clone();
    let changes = tc.draw(gs::vecs(gs::integers::<usize>()).max_size(4));
    let changed = !changes.is_empty();
    for at in changes {
        let at = at % file.len();
        file[at] = tc.draw(gs::integers::<u8>());
    }
    // Cut anywhere, or not at all.
    let cut = tc.draw(hegel::one_of!(
        gs::just(file.len()),
        gs::integers::<usize>().max_value(file.len())
    ));
    file.truncate(cut);
    let movie = read(&mut Cursor::new(file));
    // Only cut, it reads its whole's track or none, and its picture's size
    // or none; whole, as they were written.
    if !changed {
        let ((width, height), [x, y, wide, high]) = placed;
        let size = Some((f64::from(width), f64::from(height)));
        assert!(movie.size.is_none() || movie.size == size, "{movie:?}");
        let written = [x, y, wide, high].map(f64::from);
        for track in &movie.tracks {
            let region = [
                track.region.x,
                track.region.y,
                track.region.width,
                track.region.height,
            ];
            assert_eq!(region, written);
            assert_eq!((track.id, track.code), (1, *b"tx3g"));
        }
        if cut == whole.len() {
            assert_eq!(movie.size, size);
            assert_eq!(movie.tracks.len(), 1);
        }
    }
    assert!(movie.tracks.len() <= 1);
    for track in &movie.tracks {
        assert!(CODES.contains(&track.code));
        assert!(track.entry.len() as u64 <= MAX_DESCRIPTION_BYTES);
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

#[hegel::test]
fn sample_descriptions_however_deep_are_read_only_as_deep_as_ffmpeg_reads(tc: TestCase) {
    use crate::testing::{mp4_box, mp4_tkhd};
    let wrappers = tc.draw(gs::vecs(gs::booleans()).max_size(40));
    let entry = mp4_box(b"tx3g", &[0, 0, 0, 0, 0, 0, 0, 1]);
    let stsd = mp4_box(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1][..], &entry].concat());
    let descriptions = wrappers.iter().fold(stsd, |inner, &minf| {
        mp4_box(if minf { b"minf" } else { b"stbl" }, &inner)
    });
    let trak = mp4_box(
        b"trak",
        &[
            &mp4_tkhd(0, 1, 0, (0, 0), (10, 10))[..],
            &mp4_box(b"mdia", &descriptions),
        ]
        .concat(),
    );
    let movie = read(&mut Cursor::new(mp4_box(b"moov", &trak)));
    // Below moov, trak and mdia.
    assert_eq!(
        movie.tracks.len(),
        usize::from(wrappers.len() + 4 <= MAX_DEPTH)
    );
}
