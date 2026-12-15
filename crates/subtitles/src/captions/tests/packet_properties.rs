use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{
    MPEG2_SLICE, annex_b, avcc, cc_data, h264_sei, hvcc, lengths, mpeg2_a53, t35, unit,
};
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

/// Any pairs written as A/53 has them: in an H.264 or HEVC SEI, its NAL
/// units after their lengths in 1 to 4 bytes or after start codes, or in
/// MPEG-2's user data.
#[hegel::test]
fn reads_back_the_first_fields_and_dtvccs_pairs_of_any_written(tc: TestCase) {
    // Any count of pairs a count's five bits can say, drawn first: a list
    // of any length is seldom past a few.
    let count = tc.draw(gs::integers::<usize>().max_value(31));
    let written = tc.draw(gs::binary().min_size(count * 3).max_size(count * 3));
    let written = &written[..];
    let video = tc.draw(gs::sampled_from(vec![
        Video::H264,
        Video::Hevc,
        Video::Mpeg2,
    ]));
    let messages = t35(&GA94, &cc_data(written));
    // An SEI and a slice; MPEG-2's user data and a slice, as one.
    let (sei, slice) = match video {
        Video::H264 => (h264_sei(&messages), vec![0x41, 0x9A, 0x00, 0x00, 0x03]),
        Video::Hevc => (unit(&[39 << 1, 1], &messages), vec![0x26, 0x01, 0xAF]),
        Video::Mpeg2 => (
            [mpeg2_a53(written), MPEG2_SLICE.to_vec()].concat(),
            Vec::new(),
        ),
    };
    let size = tc.draw(gs::optional(gs::integers::<u8>().min_value(1).max_value(4)));
    let packet = match (video, size) {
        (Video::Mpeg2, _) => Captions::new(video, &[]).read_all(&sei),
        (_, Some(size)) => {
            let record = match video {
                Video::H264 => avcc(size).to_vec(),
                _ => hvcc(size),
            };
            let units = lengths(usize::from(size), &[&sei, &slice]);
            Captions::new(video, &record).read_all(&units)
        }
        (_, None) => Captions::new(video, &[]).read_all(&annex_b(&[&sei, &slice])),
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
