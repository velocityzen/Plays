use std::io::Cursor;

use ffmpeg::format::stream::Disposition;
use subtitles::testing::mp4_box;

use super::*;
use crate::media::source::Source;
use crate::ui::testing::ignored;

/// The first bytes of a JPEG, a PNG and a BMP.
const JPEG: &[u8] = b"\xff\xd8\xff\xe0\0\x10JFIF\0";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR";
const BMP: &[u8] = b"BM\x36\0\0\0\0\0";

/// A `data` box whose type says `kind`, holding `value`.
pub(super) fn data(kind: u32, value: &[u8]) -> Vec<u8> {
    mp4_box(b"data", &[&kind.to_be_bytes()[..], &[0; 4], value].concat())
}

/// An MP4 `meta` box, of a version and flags, holding its handler and
/// `boxes`.
pub(super) fn meta(boxes: &[u8]) -> Vec<u8> {
    let handler = mp4_box(b"hdlr", &[&[0; 8][..], b"mdirappl", &[0; 13]].concat());
    mp4_box(b"meta", &[&[0; 4][..], &handler, boxes].concat())
}

/// A tag list of a title and a `covr` tag holding `covr`.
pub(super) fn ilst(covr: &[u8]) -> Vec<u8> {
    let title = mp4_box(b"\xa9nam", &data(1, b"Song"));
    mp4_box(b"ilst", &[title, mp4_box(b"covr", covr)].concat())
}

/// An M4A's file type.
fn ftyp() -> Vec<u8> {
    mp4_box(b"ftyp", b"M4A \0\0\0\0M4A mp42isom")
}

/// A movie, its header and `movie`.
fn moov(movie: &[u8]) -> Vec<u8> {
    let mvhd = mp4_box(b"mvhd", &[0; 100]);
    mp4_box(b"moov", &[&mvhd[..], movie].concat())
}

/// Its media.
fn mdat() -> Vec<u8> {
    mp4_box(b"mdat", &[0; 32])
}

/// An MP4 file of a movie holding `movie`, its media after it.
pub(super) fn mp4(movie: &[u8]) -> Vec<u8> {
    [ftyp(), moov(movie), mdat()].concat()
}

/// An MP4 file whose user data's tags hold `covr` in a `covr` tag.
pub(super) fn tagged(covr: &[u8]) -> Vec<u8> {
    mp4(&mp4_box(b"udta", &meta(&ilst(covr))))
}

fn read_bytes(file: &[u8]) -> Option<(codec::Id, Vec<u8>)> {
    read(&mut Cursor::new(file))
}

#[test]
fn a_picture_is_told_by_its_first_bytes_whatever_its_type_says() {
    for (start, codec) in [
        (JPEG, codec::Id::MJPEG),
        (PNG, codec::Id::PNG),
        (BMP, codec::Id::BMP),
    ] {
        let picture = [start, b"and the rest"].concat();
        // Nothing, as FFmpeg passes over, and JPEG's, PNG's and BMP's, as
        // it reads, and text.
        for kind in [0, 0xd, 0xe, 0x1b, 1] {
            assert_eq!(
                read_bytes(&tagged(&data(kind, &picture))),
                Some((codec, picture.clone())),
                "{codec:?} typed {kind:#x}"
            );
        }
    }
}

#[test]
fn bytes_of_no_kind_a_covr_tag_holds_are_no_picture() {
    for value in [
        &b"GIF89a"[..],
        b"RIFF\0\0\0\0WEBP",
        b"\xff\xd8",
        b"\x89PNG",
        b"B",
        b"",
    ] {
        assert_eq!(read_bytes(&tagged(&data(0, value))), None, "{value:?}");
    }
    // A box of another kind in it, and none at all.
    let other = mp4_box(b"name", &[JPEG, b"x"].concat());
    assert_eq!(read_bytes(&tagged(&other)), None);
    assert_eq!(read_bytes(&tagged(b"")), None);
}

#[test]
fn the_first_picture_in_a_covr_tag_is_read() {
    let png = [PNG, b"x"].concat();
    let jpeg = [JPEG, b"y"].concat();
    let covr = [data(1, b"no picture"), data(0, &png), data(0, &jpeg)].concat();
    assert_eq!(read_bytes(&tagged(&covr)), Some((codec::Id::PNG, png)));
}

#[test]
fn a_movies_tags_are_read_in_its_user_data_or_its_own() {
    let jpeg = [JPEG, b"x"].concat();
    let tags = ilst(&data(0, &jpeg));
    let found = Some((codec::Id::MJPEG, jpeg.clone()));
    // Its own, of a version and flags.
    assert_eq!(read_bytes(&mp4(&meta(&tags))), found);
    // As QuickTime has it: no version and flags, its handler first.
    let handler = mp4_box(b"hdlr", &[0; 24]);
    let quicktime = mp4_box(b"meta", &[handler, tags.clone()].concat());
    assert_eq!(
        read_bytes(&mp4(&mp4_box(b"udta", &quicktime))),
        found.clone()
    );
    // Past others in its user data.
    let udta = [mp4_box(b"\xa9cmt", b"hi"), meta(&tags)].concat();
    assert_eq!(read_bytes(&mp4(&mp4_box(b"udta", &udta))), found.clone());
    // Its tags nowhere else: not in a track's, nor in the file's own.
    let trak = mp4_box(b"trak", &mp4_box(b"udta", &meta(&tags)));
    assert_eq!(read_bytes(&mp4(&trak)), None);
    assert_eq!(read_bytes(&[meta(&tags), mp4(b"")].concat()), None);
}

#[test]
fn a_movie_after_its_media_is_read() {
    let jpeg = [JPEG, b"x"].concat();
    let movie = moov(&mp4_box(b"udta", &meta(&ilst(&data(0, &jpeg)))));
    let file = [ftyp(), mdat(), movie].concat();
    assert_eq!(read_bytes(&file), Some((codec::Id::MJPEG, jpeg)));
}

#[test]
fn a_picture_longer_than_most_is_none() {
    let most = usize::try_from(MOST).unwrap();
    let mut picture = vec![0; most];
    picture[..JPEG.len()].copy_from_slice(JPEG);
    let file = |picture: &[u8]| {
        // `mp4_box`'s 32 bits are enough.
        tagged(&data(0, picture))
    };
    assert_eq!(
        read_bytes(&file(&picture)).map(|(codec, read)| (codec, read.len())),
        Some((codec::Id::MJPEG, most))
    );
    picture.push(0);
    assert_eq!(read_bytes(&file(&picture)), None);
}

#[test]
fn a_cut_tag_is_none() {
    let file = tagged(&data(0, &[JPEG, b"and the rest"].concat()));
    // Cut within the picture, the movie says it's longer than the file.
    let cut = &file[..file.len() - mdat().len() - 5];
    assert_eq!(read_bytes(cut), None);
    assert_eq!(read_bytes(b""), None);
    assert_eq!(read_bytes(b"ID3\x04\0\0\0\0\0\0"), None);
}

#[test]
fn ffmpegs_mp4_format_is_mp4() {
    assert!(is_mp4("mov,mp4,m4a,3gp,3g2,mj2"));
    for other in ["matroska,webm", "mp3", "flac", "ogg", "mpegts", "mp4a", ""] {
        assert!(!is_mp4(other), "{other}");
    }
}

#[test]
fn a_picture_that_doesnt_decode_is_an_error() {
    assert!(decode(codec::Id::MJPEG, JPEG, None).is_err());
    assert!(decode(codec::Id::PNG, PNG, None).is_err());
}

/// An M4A whose JPEG cover, 500 by 500, is tagged as of type 0.
fn sound_tagged_with_a_jpeg_typed_0() -> Option<std::path::PathBuf> {
    ignored("01 Рэп больше не кал.m4a")
}

#[test]
fn an_m4as_cover_that_ffmpeg_passes_over_is_read_and_decoded() {
    let Some(path) = sound_tagged_with_a_jpeg_typed_0() else {
        return;
    };
    // FFmpeg makes no stream of it.
    let input = super::super::open_input(&Source::File(path.clone()), None, || false).unwrap();
    assert!(is_mp4(input.format().name()));
    assert!(
        input
            .streams()
            .all(|stream| !stream.disposition().contains(Disposition::ATTACHED_PIC))
    );

    let (codec, picture) = read(&mut File::open(&path).unwrap()).unwrap();
    assert_eq!((codec, picture.len()), (codec::Id::MJPEG, 162_792));
    let size = |cover: Arc<RenderImage>| {
        let size = cover.size(0);
        (size.width.0, size.height.0)
    };
    let cover = open(&path, None).unwrap().unwrap();
    assert_eq!(size(cover), (500, 500));
    // Scaled down as video is.
    let cover = open(&path, Some(100)).unwrap().unwrap();
    assert_eq!(size(cover), (100, 100));
}
