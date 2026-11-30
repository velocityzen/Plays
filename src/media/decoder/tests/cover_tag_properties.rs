use std::io::Cursor;

use hegel::TestCase;
use hegel::generators as gs;
use subtitles::testing::mp4_box;

use super::tests::{data, ilst, meta, mp4, tagged};
use super::*;

/// A picture of each kind a `covr` tag holds: its first bytes, and any
/// after them, with what decodes it.
#[hegel::composite]
fn picture(tc: &TestCase) -> (codec::Id, Vec<u8>) {
    let (start, codec) = tc.draw(gs::sampled_from(vec![
        (&b"\xff\xd8\xff"[..], codec::Id::MJPEG),
        (b"\x89PNG\r\n\x1a\n", codec::Id::PNG),
        (b"BM", codec::Id::BMP),
    ]));
    let rest = tc.draw(gs::binary().max_size(64));
    (codec, [start, &rest].concat())
}

/// What a `covr` tag holds before its picture: values of no picture.
#[hegel::composite]
fn not_pictures(tc: &TestCase) -> Vec<u8> {
    let values = tc.draw(gs::vecs(gs::binary().max_size(16)).max_size(3));
    values
        .iter()
        .filter(|value| codec_of(value).is_none())
        .flat_map(|value| data(1, value))
        .collect()
}

/// An MP4 file tagged with `covr`, its tags where a movie keeps them: in
/// its user data, as MP4 or QuickTime has them, or in its own.
#[hegel::composite]
fn tagged_anywhere(tc: &TestCase, covr: Vec<u8>) -> Vec<u8> {
    match tc.draw(gs::integers::<u8>().max_value(2)) {
        0 => tagged(&covr),
        1 => {
            let handler = mp4_box(b"hdlr", &[0; 24]);
            let quicktime = mp4_box(b"meta", &[handler, ilst(&covr)].concat());
            mp4(&mp4_box(b"udta", &quicktime))
        }
        _ => mp4(&meta(&ilst(&covr))),
    }
}

#[hegel::test]
fn a_picture_in_its_tags_reads_back_as_written(tc: TestCase) {
    let (codec, picture) = tc.draw(picture());
    let kind = tc.draw(gs::integers::<u32>());
    let covr = [tc.draw(not_pictures()), data(kind, &picture)].concat();
    let file = tc.draw(tagged_anywhere(covr));
    assert_eq!(read(&mut Cursor::new(file)), Some((codec, picture)));
}

/// Whether `part` is a run of `bytes`.
fn within(bytes: &[u8], part: &[u8]) -> bool {
    part.is_empty() || bytes.windows(part.len()).any(|window| window == part)
}

#[hegel::test]
fn a_tagged_file_cut_or_changed_anywhere_reads_a_picture_it_holds_or_none(tc: TestCase) {
    let (_, picture) = tc.draw(picture());
    let covr = [tc.draw(not_pictures()), data(0, &picture)].concat();
    let mut file = tc.draw(tagged_anywhere(covr));
    let changes = tc.draw(gs::vecs(gs::integers::<usize>()).max_size(4));
    for at in changes {
        let at = at % file.len();
        file[at] = tc.draw(gs::integers::<u8>());
    }
    let cut = tc.draw(gs::integers::<usize>().max_value(file.len()));
    file.truncate(cut);
    if let Some((codec, read)) = read(&mut Cursor::new(&file)) {
        assert_eq!(codec_of(&read), Some(codec));
        assert!(within(&file, &read), "{read:?} isn't in the file");
    }
}

#[hegel::test]
fn any_bytes_are_at_most_a_picture_within_them(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(300));
    if let Some((codec, read)) = read(&mut Cursor::new(&bytes)) {
        assert_eq!(codec_of(&read), Some(codec));
        assert!(within(&bytes, &read), "{read:?} isn't in {bytes:?}");
    }
}
