//! A video's packets read for their CEA-608 captions, and their pictures'
//! pairs put in the order they show, as a player reads each packet.

use divan::{AllocProfiler, Bencher, black_box};
use subtitles::captions::{Captions, Ordered, Video};

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

/// An H.264 packet of an avcC stream, NAL units after four bytes of their
/// length: an SEI of A/53's captions, a pair, then a slice of 4 KB.
fn packet() -> Vec<u8> {
    let sei = [
        0x06, 4, 14, 0xB5, 0x00, 0x31, b'G', b'A', b'9', b'4', 3, 0x41, 0xFF, 0xFC, 0x94, 0x20,
        0xFF, 0x80,
    ];
    let slice: Vec<u8> = std::iter::once(0x41)
        .chain((0..4096).map(|i| (i % 251) as u8 | 1))
        .collect();
    [sei.as_slice(), &slice]
        .iter()
        .flat_map(|unit| {
            (unit.len() as u32)
                .to_be_bytes()
                .into_iter()
                .chain(unit.iter().copied())
        })
        .collect()
}

/// An avcC record that says lengths take four bytes.
const AVCC: [u8; 7] = [1, 0x64, 0, 0x1F, 0xFF, 0xE1, 0];

#[divan::bench]
fn packet_read(bencher: Bencher) {
    let packet = packet();
    let mut captions = Captions::new(Video::H264, &AVCC);
    let mut pairs = Vec::with_capacity(96);
    bencher.bench_local(|| {
        pairs.clear();
        captions.read(black_box(&packet), &mut pairs);
        pairs.len()
    });
}

#[divan::bench]
fn pictures_ordered(bencher: Bencher) {
    // I, P, B, B, as they're decoded, over and over.
    let mut ordered = Ordered::default();
    let mut picture = 0i64;
    bencher.bench_local(|| {
        let group = picture / 4 * 4;
        let pts = group + [0, 3, 1, 2][(picture % 4) as usize];
        let mut given = 0;
        ordered.push(
            (Some(pts + 1), Some(picture)),
            &[0xFC, 0x94, 0x20],
            |_, pairs| {
                given += pairs.len();
            },
        );
        picture += 1;
        given
    });
}
