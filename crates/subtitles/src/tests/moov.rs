use std::io::Cursor;

use super::*;

/// The text tracks `file` has.
fn text_tracks(file: &mut Cursor<impl AsRef<[u8]>>) -> Vec<Track> {
    read(file).tracks
}

/// A box of `kind` holding `content`.
fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let size = u32::try_from(content.len() + 8).unwrap();
    [&size.to_be_bytes()[..], kind, content].concat()
}

/// A track header of `version`: track `id`, moved to `(x, y)`, `size`
/// big, 16.16.
fn tkhd(version: u8, id: u32, (x, y): (i32, i32), (width, height): (u32, u32)) -> Vec<u8> {
    let wide = usize::from(version == 1) * 4;
    let mut header = vec![version, 0, 0, 1];
    header.resize(4 + 8 + 2 * wide, 0);
    header.extend(id.to_be_bytes());
    header.resize(header.len() + 4 + 4 + wide + 8 + 8, 0);
    for entry in [
        0x1_0000,
        0,
        0,
        0,
        0x1_0000,
        0,
        x * 0x1_0000,
        y * 0x1_0000,
        0x4000_0000,
    ] {
        header.extend(i32::to_be_bytes(entry));
    }
    header.extend((width * 0x1_0000).to_be_bytes());
    header.extend((height * 0x1_0000).to_be_bytes());
    boxed(b"tkhd", &header)
}

/// A track whose header is `header`, its one sample entry coded `code`
/// holding `fields` after its own 8 bytes.
fn trak(header: &[u8], code: &[u8; 4], fields: &[u8]) -> Vec<u8> {
    boxed(b"trak", &[header, &mdia(&stsd(code, fields))].concat())
}

/// Sample descriptions of one entry, coded `code`, holding `fields` after
/// its own 8 bytes.
fn stsd(code: &[u8; 4], fields: &[u8]) -> Vec<u8> {
    let entry = boxed(code, &[&[0, 0, 0, 0, 0, 0, 0, 1][..], fields].concat());
    boxed(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1][..], &entry].concat())
}

/// A media box whose sample table holds `descriptions`.
fn mdia(descriptions: &[u8]) -> Vec<u8> {
    let stbl = boxed(
        b"stbl",
        &[&boxed(b"stts", &[0; 8])[..], descriptions].concat(),
    );
    let minf = boxed(b"minf", &[boxed(b"nmhd", &[0; 4]), stbl].concat());
    boxed(b"mdia", &[boxed(b"mdhd", &[0; 24]), minf].concat())
}

/// WebVTT's config, after an entry's own fields.
fn vttc() -> Vec<u8> {
    boxed(b"vttC", b"WEBVTT\n\nSTYLE\n::cue { color: red }\n")
}

fn webvtt() -> Track {
    Track {
        id: 2,
        region: Region {
            x: 10.0,
            y: 400.0,
            width: 640.0,
            height: 80.0,
        },
        code: *b"wvtt",
        entry: vttc(),
    }
}

fn timed_text() -> Track {
    Track {
        id: 3,
        region: Region {
            x: -4.0,
            y: 0.0,
            width: 320.0,
            height: 60.0,
        },
        code: *b"tx3g",
        entry: b"fields".to_vec(),
    }
}

/// A movie of a video, `webvtt()` and `timed_text()`, its media first.
fn movie() -> Vec<u8> {
    let moov = [
        boxed(b"mvhd", &[0; 100]),
        trak(&tkhd(0, 1, (0, 0), (720, 480)), b"avc1", &[0; 70]),
        trak(&tkhd(0, 2, (10, 400), (640, 80)), b"wvtt", &vttc()),
        trak(&tkhd(1, 3, (-4, 0), (320, 60)), b"tx3g", b"fields"),
    ]
    .concat();
    [
        boxed(b"ftyp", b"isom\0\0\0\0"),
        boxed(b"mdat", &[0xAB; 1000]),
        boxed(b"moov", &moov),
    ]
    .concat()
}

#[test]
fn a_movies_text_tracks_are_read_from_its_moov_wherever_it_is() {
    assert_eq!(
        text_tracks(&mut Cursor::new(movie())),
        [webvtt(), timed_text()],
        "after its media, version 1's header too"
    );
    // Before its media, which runs to the end, and with a size of 64 bits.
    let moov = boxed(
        b"moov",
        &trak(&tkhd(0, 2, (10, 400), (640, 80)), b"wvtt", &vttc()),
    );
    let large = [
        &1_u32.to_be_bytes()[..],
        b"moov",
        &u64::try_from(moov.len() + 8).unwrap().to_be_bytes(),
        &moov[8..],
    ]
    .concat();
    for moov in [moov, large] {
        let file = [&moov[..], &0_u32.to_be_bytes(), b"mdat", &[0xAB; 100]].concat();
        assert_eq!(text_tracks(&mut Cursor::new(file)), [webvtt()]);
    }
}

#[test]
fn a_movie_cut_short_has_its_text_tracks_once_its_moov_is_whole() {
    let movie = movie();
    for length in 0..movie.len() {
        assert_eq!(
            text_tracks(&mut Cursor::new(&movie[..length])),
            [],
            "{length}"
        );
    }
    // Its moov first, its media cut short.
    let moov = &movie[16 + 1008..];
    let fast = [moov, &boxed(b"mdat", &[0xAB; 100])[..50]].concat();
    assert_eq!(
        text_tracks(&mut Cursor::new(fast)),
        [webvtt(), timed_text()]
    );
}

#[test]
fn a_box_bigger_than_what_holds_it_or_than_its_own_header_ends_it() {
    let movie = movie();
    let traks: Vec<usize> = movie
        .windows(4)
        .enumerate()
        .filter(|(_, kind)| *kind == b"trak")
        .map(|(at, _)| at - 4)
        .collect();
    assert_eq!(traks.len(), 3);
    for size in [u32::MAX, 7] {
        let mut wrong = movie.clone();
        wrong[traks[2]..traks[2] + 4].copy_from_slice(&size.to_be_bytes());
        assert_eq!(text_tracks(&mut Cursor::new(wrong)), [webvtt()], "{size}");
    }
    // Its moov's, bigger than the movie, or holding none.
    for size in [u32::MAX, 7, 15] {
        let mut wrong = movie.clone();
        let moov = 16 + 1008;
        wrong[moov..moov + 4].copy_from_slice(&size.to_be_bytes());
        assert_eq!(text_tracks(&mut Cursor::new(wrong)), [], "{size}");
    }
    // One shorter than its own header, though a moov follows it.
    let short = [&4_u32.to_be_bytes()[..], &movie[16 + 1008..]].concat();
    assert_eq!(text_tracks(&mut Cursor::new(short)), []);
}

#[test]
fn boxes_as_short_as_their_headers_and_one_to_the_files_end_are_read() {
    let movie = movie();
    let to_end = [&0_u32.to_be_bytes()[..], &movie[16 + 1008 + 4..]].concat();
    let large = [&1_u32.to_be_bytes()[..], b"skip", &16_u64.to_be_bytes()].concat();
    let file = [&boxed(b"free", &[])[..], &large, &to_end].concat();
    assert_eq!(
        text_tracks(&mut Cursor::new(file)),
        [webvtt(), timed_text()]
    );
}

#[test]
fn only_a_tracks_first_media_and_sample_descriptions_are_read() {
    let header = tkhd(0, 2, (10, 400), (640, 80));
    let only = |traks: &[u8]| text_tracks(&mut Cursor::new(boxed(b"moov", traks)));
    let text = stsd(b"wvtt", &vttc());
    let sound = stsd(b"mp4a", &[0; 20]);
    let twice = mdia(&[&text[..], &sound].concat());
    assert_eq!(
        only(&boxed(b"trak", &[&header[..], &twice].concat())),
        [webvtt()],
        "its first descriptions"
    );
    let twice = [&header[..], &mdia(&text), &mdia(&sound)].concat();
    assert_eq!(only(&boxed(b"trak", &twice)), [webvtt()], "its first media");
    // An entry longer than its descriptions, though more follows them.
    let mut long = text;
    let size = u32::from_be_bytes(*long[16..].first_chunk::<4>().unwrap()) + 8;
    long[16..20].copy_from_slice(&size.to_be_bytes());
    let long = boxed(b"trak", &[&header[..], &mdia(&long)].concat());
    let video = trak(&tkhd(0, 1, (0, 0), (720, 480)), b"avc1", &[0; 70]);
    assert_eq!(only(&[long, video].concat()), []);
}

#[test]
fn only_text_tracks_entries_are_read_as_long_as_they_are_short() {
    let only = |trak: Vec<u8>| text_tracks(&mut Cursor::new(boxed(b"moov", &trak)));
    let header = tkhd(0, 2, (10, 400), (640, 80));
    assert_eq!(only(trak(&header, b"mp4a", &[0; 20])), []);
    assert_eq!(only(trak(&header, b"wvtt", &[])).len(), 1, "empty");
    let long = vec![0; usize::try_from(MOST).unwrap()];
    assert_eq!(
        only(trak(&header, b"tx3g", &long)).len(),
        1,
        "as long as can be"
    );
    let longer = [&long[..], &[0]].concat();
    assert_eq!(only(trak(&header, b"tx3g", &longer)), [], "longer");
    // With no header, it can't be known by its stream.
    let headless = trak(&[], b"wvtt", &vttc());
    assert_eq!(only(headless), []);
    let short = boxed(b"tkhd", &[0; 83]);
    assert_eq!(
        only(trak(&short, b"wvtt", &vttc())),
        [],
        "a header cut short"
    );
}

#[test]
fn a_movies_picture_is_as_big_as_its_biggest_other_track() {
    assert_eq!(read(&mut Cursor::new(movie())).size, Some((720.0, 480.0)));
    let moov = [
        trak(&tkhd(0, 1, (0, 0), (0, 0)), b"mp4a", &[0; 28]),
        trak(&tkhd(0, 2, (0, 0), (160, 120)), b"jpeg", &[0; 70]),
        trak(&tkhd(0, 3, (0, 0), (1920, 1080)), b"hvc1", &[0; 70]),
        trak(&tkhd(0, 4, (0, 0), (640, 360)), b"avc1", &[0; 70]),
        trak(&tkhd(0, 5, (0, 0), (3840, 2160)), b"tx3g", &[]),
    ]
    .concat();
    let movie = read(&mut Cursor::new(boxed(b"moov", &moov)));
    assert_eq!(movie.size, Some((1920.0, 1080.0)), "not its text's");
    assert_eq!(movie.tracks.len(), 1);
    let sound = boxed(
        b"moov",
        &trak(&tkhd(0, 1, (0, 0), (0, 0)), b"mp4a", &[0; 28]),
    );
    assert_eq!(read(&mut Cursor::new(sound)).size, None);
}

#[test]
fn a_track_is_found_by_its_streams_id_in_a_file() {
    let folder = std::env::temp_dir().join("subtitles-tests/moov");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("movie.mp4");
    std::fs::write(&path, movie()).unwrap();
    let movie = read_file(&path);
    assert_eq!(movie.track(3), Some(&timed_text()));
    assert_eq!(movie.track(2), Some(&webvtt()));
    for other in [1, 4, -1] {
        assert_eq!(movie.track(other), None, "{other}");
    }
    assert_eq!(read_file(&folder.join("none.mp4")), Movie::default());
}
