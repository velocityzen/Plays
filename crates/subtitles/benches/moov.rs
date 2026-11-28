//! A movie's text tracks, read from its `moov` as a file opens.

use std::io::Cursor;

use divan::{AllocProfiler, Bencher, black_box};
use subtitles::moov;

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

/// An MP4 box of `kind` holding `content`.
fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let size = u32::try_from(content.len() + 8).expect("a small box");
    [&size.to_be_bytes()[..], kind, content].concat()
}

/// A track `id`, its one sample entry coded `code` holding `fields`, and
/// `samples` samples.
fn trak(id: u32, code: &[u8; 4], fields: &[u8], samples: usize) -> Vec<u8> {
    let mut header = vec![0; 84];
    header[12..16].copy_from_slice(&id.to_be_bytes());
    let entry = boxed(code, &[&[0; 8][..], fields].concat());
    let stsd = boxed(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1][..], &entry].concat());
    let stsz = boxed(b"stsz", &vec![0; 12 + 4 * samples]);
    let stbl = boxed(b"stbl", &[stsd, stsz].concat());
    let minf = boxed(b"minf", &stbl);
    let mdia = boxed(b"mdia", &[boxed(b"mdhd", &[0; 24]), minf].concat());
    boxed(b"trak", &[boxed(b"tkhd", &header), mdia].concat())
}

#[divan::bench]
fn movie_read(bencher: Bencher) {
    let vttc = boxed(b"vttC", b"WEBVTT\n\nSTYLE\n::cue { color: yellow }\n");
    let moov = [
        boxed(b"mvhd", &[0; 100]),
        trak(1, b"avc1", &[0; 70], 100_000),
        trak(2, b"mp4a", &[0; 28], 200_000),
        trak(3, b"wvtt", &vttc, 1000),
    ]
    .concat();
    let movie = [
        boxed(b"ftyp", b"isom\0\0\0\0"),
        boxed(b"mdat", &[0; 4096]),
        boxed(b"moov", &moov),
    ]
    .concat();
    bencher.bench_local(|| moov::read(&mut Cursor::new(black_box(&movie))).tracks.len());
}
