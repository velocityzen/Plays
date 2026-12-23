use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{MPEG2_SLICE, avcc, cc_data, h264_sei, hvcc, lengths, mpeg2_a53, t35, unit};
use super::*;
use crate::captions::Cea708;
use crate::cue::properties::assert_well_formed;
use crate::testing::broken_bytes;

/// DTVCC packets as triplets, their bytes broken but for how they're
/// marked, so that what's in them is read: two windows defined, written to
/// in pens and colors of their own, moved in, shown, hidden and deleted.
fn triplets(tc: &TestCase) -> Vec<u8> {
    let mut commands = vec![
        0x98, 0x38, 0x4A, 0x80, 0x0E, 0x1F, 0x09, // Window 0 defined.
        0x99, 0x20, 0x10, 0x00, 0x33, 0x05, 0x12, // Window 1 defined.
    ];
    commands.extend([
        0x80, 0x90, 0x05, 0x40, 0x91, 0x3F, 0x00, 0x15, 0x92, 0x01, 0x04,
    ]);
    commands.extend(b"Hi, \x10\x25 there\x0Dyou\x08");
    commands.extend([0x81, 0x97, 0x3F, 0x00, 0x11, 0x02, 0x18, 0x20, 0x41]);
    commands.extend([
        0x8B, 0x03, 0x89, 0x02, 0x8A, 0x01, 0x88, 0x01, 0x8D, 0x05, 0x8C, 0x02, 0x8F,
    ]);
    let commands = broken_bytes(tc, &commands);
    let mut triplets = Vec::new();
    for (sequence, commands) in commands.chunks(30).enumerate() {
        // Service 1's block, then an empty one, and padding.
        let mut packet = vec![0, 0x20 | commands.len() as u8];
        packet.extend(commands);
        packet.push(0);
        packet.resize(packet.len().next_multiple_of(2), 0);
        packet[0] = ((sequence as u8 & 3) << 6) | (packet.len() / 2) as u8;
        for (nth, pair) in packet.chunks(2).enumerate() {
            triplets.push(if nth == 0 { 0xFF } else { 0xFE });
            triplets.extend(pair);
        }
    }
    triplets
}

/// Broken packets give whole triplets, and those whole well-formed text,
/// in windows of any kind.
#[hegel::test]
fn broken_packets_show_whole_text_or_none(tc: TestCase) {
    let pairs = triplets(&tc);
    let mut captions = Cea708::new(tc.draw(gs::booleans()));
    let mut texts = Vec::new();
    let mut read = |pairs: &[u8]| {
        captions.read(pairs);
        captions.shown(&mut texts);
        assert!(texts.len() <= 8);
        texts.iter().for_each(assert_well_formed);
    };
    read(&pairs);

    let messages = t35(&GA94, &cc_data(&pairs[..pairs.len().min(31 * 3)]));
    let videos = [Video::H264, Video::Hevc, Video::Mpeg2];
    let video = tc.draw(gs::sampled_from(videos.to_vec()));
    let (header, packet) = match video {
        Video::H264 => (avcc(4).to_vec(), lengths(4, &[&h264_sei(&messages)])),
        Video::Hevc => (hvcc(4), lengths(4, &[&unit(&[39 << 1, 1], &messages)])),
        Video::Mpeg2 => (
            Vec::new(),
            [mpeg2_a53(&messages), MPEG2_SLICE.to_vec()].concat(),
        ),
    };
    let header = if tc.draw(gs::weighted_booleans(0.2)) {
        broken_bytes(&tc, &header)
    } else {
        header
    };
    let mut packets = Captions::new(video, &header);
    for _ in 0..2 {
        let mut given = Vec::new();
        packets.read(&broken_bytes(&tc, &packet), &mut given);
        assert_eq!(given.len() % 3, 0);
        read(&given);
    }
}
