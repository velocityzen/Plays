use hegel::TestCase;
use hegel::generators::{self as gs, PrintableGenerator};

use super::*;

fn bytes(most: usize) -> impl PrintableGenerator<Vec<u8>> {
    gs::vecs(gs::integers::<u8>()).max_size(most)
}

/// Whatever the frames and the room, a packet has its own frame whole and
/// the last of the earlier ones, each where its header says, and with any
/// of them it's no longer than the room.
#[hegel::test]
fn any_packet_reads_back_as_its_frame_and_the_last_before_it(tc: TestCase) {
    let frame = tc.draw(bytes(300));
    let timestamp = tc.draw(gs::integers::<u32>());
    let frames = tc.draw(gs::integers::<u32>().min_value(1).max_value(4_096));
    let earlier = tc.draw(gs::vecs(bytes(1_100)).max_size(9));
    let room = tc.draw(gs::integers::<usize>().max_value(3_000));
    let back = |n: usize| (n as u32 + 1) * frames;
    let given = (earlier.iter().enumerate())
        .map(|(n, block)| (timestamp.wrapping_sub(back(n)), block.as_slice()));

    let (clear, blocks) = redundant(&frame, timestamp, given, room);
    let header = redundant_header(false, 1, timestamp, 2);
    let packet = [&header[..], &clear, &blocks].concat();
    let (length, carried) = receiver::redundant(&packet).expect("headers that end");
    assert_eq!(length, clear.len());
    let mut rest = &blocks[..];
    for (n, (from, length)) in carried.iter().enumerate() {
        let (block, after) = rest.split_at(*length);
        assert_eq!((*from, block), (back(n), &earlier[n][..]));
        rest = after;
    }
    assert_eq!(rest, frame);
    if !carried.is_empty() {
        assert!(clear.len() + blocks.len() <= room);
    }
    // As many as there's room for.
    if let Some(next) = earlier
        .get(carried.len())
        .filter(|_| carried.len() < EARLIER)
    {
        assert!(
            clear.len() + blocks.len() + 4 + next.len() > room
                || next.len() > 1_023
                || back(carried.len()) > 16_383
        );
    }
}

/// Whatever comes, reading where its earlier frames are gives headers no
/// longer than it is, or none.
#[hegel::test]
fn any_bytes_are_read_no_further_than_they_go(tc: TestCase) {
    let payload = tc.draw(bytes(80));
    let packet = [&redundant_header(false, 1, 2, 3)[..], &payload].concat();
    if let Some((clear, earlier)) = receiver::redundant(&packet) {
        assert!(clear <= payload.len());
        assert_eq!(clear, earlier.len() * 4 + 1);
    }
}
