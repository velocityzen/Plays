use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{annex_b, avcc, cc_data, h264_sei, lengths, t35};
use super::*;

#[hegel::test]
fn any_packet_gives_whole_valid_pairs_of_the_first_field_and_dtvcc(tc: TestCase) {
    let video = tc.draw(gs::sampled_from(vec![
        Video::H264,
        Video::Hevc,
        Video::Mpeg2,
    ]));
    let extradata = tc.draw(gs::vecs(gs::integers::<u8>()).max_size(30));
    let packets = tc.draw(gs::vecs(gs::vecs(gs::integers::<u8>()).max_size(300)).max_size(4));
    let mut captions = Captions::new(video, &extradata);
    let mut pairs = Vec::new();
    for packet in &packets {
        captions.read(packet, &mut pairs);
    }
    assert_eq!(pairs.len() % 3, 0);
    assert!(pairs.chunks(3).all(|pair| kept(pair[0])), "{pairs:?}");
}

#[hegel::test]
fn reads_back_the_first_fields_and_dtvccs_pairs_of_any_written(tc: TestCase) {
    let written = tc.draw(gs::vecs(gs::integers::<u8>()).max_size(31 * 3));
    let written = &written[..written.len() / 3 * 3];
    let sei = h264_sei(&t35(&GA94, &cc_data(written)));
    let slice = [0x41, 0x9A, 0x00, 0x00, 0x03];
    let packet = if tc.draw(gs::booleans()) {
        Captions::new(Video::H264, &avcc(4)).read_all(&lengths(4, &[&sei, &slice]))
    } else {
        Captions::new(Video::H264, &[]).read_all(&annex_b(&[&sei, &slice]))
    };
    let wanted: Vec<u8> = written
        .chunks(3)
        .filter(|pair| kept(pair[0]))
        .flatten()
        .copied()
        .collect();
    assert_eq!(packet, wanted);
}

/// Whether a pair whose first byte is `flags` is read: valid, and the
/// first field's or DTVCC's.
fn kept(flags: u8) -> bool {
    flags & 0x04 != 0 && [0, 2, 3].contains(&(flags & 0x03))
}

impl Captions {
    /// The pairs of `packet` alone.
    fn read_all(mut self, packet: &[u8]) -> Vec<u8> {
        let mut pairs = Vec::new();
        self.read(packet, &mut pairs);
        pairs
    }
}
