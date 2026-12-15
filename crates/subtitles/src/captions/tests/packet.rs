use super::*;

/// No pairs.
const NONE: [u8; 0] = [];

/// The first field's pairs: a control code's, and "HI"'s, with their
/// parity bits.
const FIRST: [[u8; 3]; 2] = [[0xFC, 0x94, 0x20], [0xFC, 0xC8, 0x49]];
/// The second field's, and padding, whose zeros the SEI escapes.
const OTHERS: [[u8; 3]; 2] = [[0xFD, 0x80, 0x80], [0xFA, 0x00, 0x00]];

/// A DTVCC packet's start and the rest of it.
const DTVCC: [[u8; 3]; 2] = [[0xFF, 0x02, 0x21], [0xFE, 0x41, 0x00]];

/// The pairs, all of them, the first field's among the others'.
fn all() -> Vec<u8> {
    [FIRST[0], OTHERS[0], OTHERS[1], FIRST[1]].concat()
}

/// A/53's `cc_data` of `pairs`, with its marker byte.
pub(super) fn cc_data(pairs: &[u8]) -> Vec<u8> {
    let count = u8::try_from(pairs.len() / 3).unwrap();
    [&[3, 0x40 | count, 0xFF][..], pairs, &[0xFF]].concat()
}

/// An SEI message of `kind` holding `payload`, its size a byte of 255
/// for each 255 of it, then the rest.
pub(super) fn message(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut message = vec![kind];
    message.extend(std::iter::repeat_n(0xFF, payload.len() / 255));
    message.push(u8::try_from(payload.len() % 255).unwrap());
    message.extend(payload);
    message
}

/// A registered user data message: `start` (the country, provider and
/// identifier) then `data`.
pub(super) fn t35(start: &[u8], data: &[u8]) -> Vec<u8> {
    message(4, &[start, data].concat())
}

/// A NAL unit: `header`, then `messages` as its payload, escaped, with
/// its trailing bits.
pub(super) fn unit(header: &[u8], messages: &[u8]) -> Vec<u8> {
    let mut unit = header.to_vec();
    let mut zeros = 0;
    for &byte in messages.iter().chain(&[0x80]) {
        if zeros >= 2 && byte <= 3 {
            unit.push(3);
            zeros = 0;
        }
        unit.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    unit
}

/// H.264's SEI NAL unit of `messages`.
pub(super) fn h264_sei(messages: &[u8]) -> Vec<u8> {
    unit(&[0x06], messages)
}

/// A slice of a picture, after the SEI.
const SLICE: [u8; 4] = [0x65, 0x88, 0x84, 0x00];

/// `units` each after its length, in `size` bytes.
pub(super) fn lengths(size: usize, units: &[&[u8]]) -> Vec<u8> {
    units
        .iter()
        .flat_map(|unit| {
            let length = unit.len().to_be_bytes();
            [&length[length.len() - size..], unit].concat()
        })
        .collect()
}

/// `units` each after a start code, the first a 4-byte one.
pub(super) fn annex_b(units: &[&[u8]]) -> Vec<u8> {
    let mut packet = vec![0];
    for unit in units {
        packet.extend([0, 0, 1]);
        packet.extend(*unit);
    }
    packet
}

/// An avcC record whose NAL units' lengths are `size` bytes.
pub(super) fn avcc(size: u8) -> [u8; 7] {
    [1, 0x64, 0, 0x1F, 0xFC | (size - 1), 0xE0, 0]
}

/// An hvcC record whose NAL units' lengths are `size` bytes: its version
/// alone isn't zero of its first three bytes.
pub(super) fn hvcc(size: u8) -> Vec<u8> {
    let mut record = vec![0; 23];
    record[0] = 1;
    record[21] = 0xFC | (size - 1);
    record
}

/// What `captions` reads of `packets`, one after the other.
fn read(captions: &mut Captions, packets: &[&[u8]]) -> Vec<u8> {
    let mut pairs = Vec::new();
    for packet in packets {
        captions.read(packet, &mut pairs);
    }
    pairs
}

#[test]
fn names_the_videos_whose_captions_it_reads() {
    let named = ["h264", "hevc", "mpeg2video", "mpeg1video", "av1"].map(Video::named);
    assert_eq!(
        named,
        [
            Some(Video::H264),
            Some(Video::Hevc),
            Some(Video::Mpeg2),
            None,
            None
        ]
    );
}

#[test]
fn reads_the_first_fields_pairs_from_h264s_sei() {
    let sei = h264_sei(&t35(&GA94, &cc_data(&all())));
    let wanted = FIRST.concat();
    for size in [1, 2, 4] {
        let mut captions = Captions::new(Video::H264, &avcc(size));
        let packet = lengths(usize::from(size), &[&sei, &SLICE]);
        assert_eq!(
            read(&mut captions, &[&packet]),
            wanted,
            "{size}-byte lengths"
        );
    }
    // Start codes, where there's no avcC, or other extradata.
    let packet = annex_b(&[&sei, &SLICE]);
    for extradata in [Vec::new(), annex_b(&[&[0x67, 0x64]])] {
        let mut captions = Captions::new(Video::H264, &extradata);
        assert_eq!(read(&mut captions, &[&packet]), wanted);
    }
}

#[test]
fn reads_every_message_and_unit_of_a_packet() {
    let one = t35(&GA94, &cc_data(&FIRST[0]));
    let other = message(5, &[0, 0, 0, 3]);
    let two = t35(&GA94, &cc_data(&FIRST[1]));
    // After a message whose zeros are escaped, the 3 after the last not.
    let first = h264_sei(&[other, one].concat());
    let second = h264_sei(&two);
    let mut captions = Captions::new(Video::H264, &[]);
    let packet = annex_b(&[&first, &SLICE, &second]);
    assert_eq!(read(&mut captions, &[&packet]), FIRST.concat());
    // And each packet, in turn.
    let packets = [annex_b(&[&second]), annex_b(&[&first])];
    assert_eq!(
        read(&mut captions, &[&packets[0], &packets[1]]),
        [FIRST[1], FIRST[0]].concat()
    );
}

#[test]
fn reads_hevcs_prefix_sei_alone() {
    let messages = t35(&GA94, &cc_data(&all()));
    let prefix = unit(&[39 << 1, 1], &messages);
    let suffix = unit(&[40 << 1, 1], &t35(&GA94, &cc_data(&[0xFC, 0x15, 0x2C])));
    let slice = [0x26, 0x01, 0xAF];
    let mut captions = Captions::new(Video::Hevc, &hvcc(4));
    let packet = lengths(4, &[&prefix, &slice, &suffix]);
    assert_eq!(read(&mut captions, &[&packet]), FIRST.concat());
    let mut captions = Captions::new(Video::Hevc, &[]);
    let packet = annex_b(&[&suffix, &prefix, &slice]);
    assert_eq!(read(&mut captions, &[&packet]), FIRST.concat());
    // H.264's SEI type isn't HEVC's.
    let packet = annex_b(&[&h264_sei(&messages)]);
    assert_eq!(read(&mut captions, &[&packet]), NONE);
}

#[test]
fn reads_start_codes_where_hevcs_extradata_isnt_a_whole_record() {
    let prefix = unit(&[39 << 1, 1], &t35(&GA94, &cc_data(&all())));
    let packet = annex_b(&[&prefix]);
    // Its parameter sets after a 3-byte start code, or a record cut short.
    let mut sets = vec![0, 0, 1, 0x40, 0x01];
    sets.resize(24, 0x0C);
    sets[21] = 0xFF;
    for extradata in [sets, hvcc(4)[..22].to_vec()] {
        let mut captions = Captions::new(Video::Hevc, &extradata);
        assert_eq!(read(&mut captions, &[&packet]), FIRST.concat());
    }
}

#[test]
fn reads_units_and_messages_hundreds_of_bytes_long() {
    // One whose size is past 255 bytes, then a T.35 message past the most
    // of one kept.
    let messages = [
        message(5, &[0x55; 300]),
        t35(&GA94, &[cc_data(&FIRST.concat()), vec![0xFF; 200]].concat()),
    ]
    .concat();
    // Each unit's length in 3 bytes.
    let sei = h264_sei(&messages);
    let mut captions = Captions::new(Video::H264, &avcc(3));
    let packet = lengths(3, &[&sei, &SLICE]);
    assert_eq!(read(&mut captions, &[&packet]), FIRST.concat());
    let prefix = unit(&[39 << 1, 1], &messages);
    let mut captions = Captions::new(Video::Hevc, &hvcc(3));
    let packet = lengths(3, &[&prefix]);
    assert_eq!(read(&mut captions, &[&packet]), FIRST.concat());
}

#[test]
fn reads_a53s_captions_alone_and_whole() {
    let pairs = FIRST.concat();
    let cases: [(&str, Vec<u8>); 8] = [
        (
            "another country",
            t35(
                &[0xB4, 0x00, 0x31, b'G', b'A', b'9', b'4'],
                &cc_data(&pairs),
            ),
        ),
        (
            "a country's extension",
            t35(
                &[0xFF, 0xB5, 0x00, 0x31, b'G', b'A', b'9', b'4'],
                &cc_data(&pairs),
            ),
        ),
        (
            "another provider",
            t35(
                &[0xB5, 0x00, 0x2F, b'G', b'A', b'9', b'4'],
                &cc_data(&pairs),
            ),
        ),
        (
            "another identifier",
            t35(
                &[0xB5, 0x00, 0x31, b'D', b'T', b'G', b'1'],
                &cc_data(&pairs),
            ),
        ),
        (
            "another type of user data",
            t35(&GA94, &[&[4][..], &cc_data(&pairs)[1..]].concat()),
        ),
        (
            "not to be processed",
            t35(&GA94, &[&[3, 0x02, 0xFF][..], &pairs, &[0xFF]].concat()),
        ),
        (
            "without its marker",
            t35(&GA94, &[&[3, 0x42, 0xFF][..], &pairs].concat()),
        ),
        (
            "not registered user data",
            message(5, &[&GA94[..], &cc_data(&pairs)].concat()),
        ),
    ];
    for (case, messages) in cases {
        let mut captions = Captions::new(Video::H264, &[]);
        let packet = annex_b(&[&h264_sei(&messages)]);
        assert_eq!(read(&mut captions, &[&packet]), NONE, "{case}");
    }
    // A message longer than its unit.
    let mut cut = h264_sei(&t35(&GA94, &cc_data(&pairs)));
    cut[2] += 1;
    cut.pop();
    let mut captions = Captions::new(Video::H264, &[]);
    assert_eq!(read(&mut captions, &[&annex_b(&[&cut])]), NONE);
    // Short of its marker, which the zero before a 4-byte start code isn't.
    let mut cut = h264_sei(&t35(&GA94, &cc_data(&pairs)));
    cut.truncate(cut.len() - 2);
    let packet = [&[0, 0, 0, 1][..], &cut, &[0, 0, 0, 1], &SLICE].concat();
    let mut captions = Captions::new(Video::H264, &[]);
    assert_eq!(read(&mut captions, &[&packet]), NONE);
    // A unit longer than its packet.
    let packet = lengths(4, &[&h264_sei(&t35(&GA94, &cc_data(&pairs)))]);
    let mut captions = Captions::new(Video::H264, &avcc(4));
    assert_eq!(read(&mut captions, &[&packet[..packet.len() - 1]]), NONE);
}

/// An MPEG-2 picture's start, and its coding extension, saying whether
/// its top field is first.
fn picture(top_field_first: bool) -> Vec<u8> {
    let flags = if top_field_first { 0x80 } else { 0 };
    vec![
        0,
        0,
        1,
        0x00,
        0x00,
        0x0F,
        0xFF,
        0xF8, //
        0,
        0,
        1,
        0xB5,
        0x8F,
        0xFF,
        0xF3,
        flags | 0x41,
        0x80,
    ]
}

/// MPEG-2 user data.
fn user_data(data: &[u8]) -> Vec<u8> {
    [&[0, 0, 1, 0xB2][..], data].concat()
}

/// A slice of an MPEG-2 picture.
pub(super) const MPEG2_SLICE: [u8; 6] = [0, 0, 1, 0x01, 0x12, 0x34];

/// A/53's captions in MPEG-2's user data.
pub(super) fn mpeg2_a53(pairs: &[u8]) -> Vec<u8> {
    let count = u8::try_from(pairs.len() / 3).unwrap();
    user_data(&[&[b'G', b'A', b'9', b'4', 3, 0x40 | count, 0xFF][..], pairs].concat())
}

/// A DVD's captions in MPEG-2's user data: each block a pair of each
/// field, the odd (first) field's first where `odd`, each marked 0xFF
/// where it's the odd field's, else 0xFE.
fn dvd(odd: bool, blocks: &[([u8; 2], [u8; 2])]) -> Vec<u8> {
    let count = u8::try_from(blocks.len()).unwrap();
    let mut data = vec![b'C', b'C', 1, 0xF8, u8::from(odd) << 7 | count << 1];
    let (first, second) = if odd { (0xFF, 0xFE) } else { (0xFE, 0xFF) };
    for (one, two) in blocks {
        data.extend([first, one[0], one[1], second, two[0], two[1]]);
    }
    user_data(&data)
}

/// SCTE-20's captions in MPEG-2's user data: each a field's (1, or 3 for
/// the first again, else 2) pair, its bits in reverse.
fn scte20(captions: &[(u32, [u8; 2])]) -> Vec<u8> {
    let mut bits: Vec<bool> = Vec::new();
    let mut put = |value: u32, count: u32| {
        bits.extend((0..count).rev().map(|bit| value >> bit & 1 == 1));
    };
    put(u32::try_from(captions.len()).unwrap(), 5);
    for (field, [one, two]) in captions {
        put(0, 2);
        put(*field, 2);
        put(21, 5);
        put(u32::from(one.reverse_bits()), 8);
        put(u32::from(two.reverse_bits()), 8);
        put(1, 1);
    }
    let bytes = bits.chunks(8).map(|byte| {
        (0..8).fold(0, |value, at| {
            value << 1 | u8::from(byte.get(at) == Some(&true))
        })
    });
    user_data(&[3, 0x81].into_iter().chain(bytes).collect::<Vec<_>>())
}

#[test]
fn reads_a53s_captions_from_mpeg2s_user_data() {
    let packet = [picture(true), mpeg2_a53(&all()), MPEG2_SLICE.to_vec()].concat();
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&packet]), FIRST.concat());
    // Short of its pairs, or not to be processed, none.
    let short = mpeg2_a53(&all());
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&short[..short.len() - 1]]), NONE);
    let mut unprocessed = mpeg2_a53(&all());
    unprocessed[9] &= !0x40;
    assert_eq!(read(&mut captions, &[&unprocessed]), NONE);
}

#[test]
fn reads_dtvccs_triplets_in_order_with_the_first_fields_pairs() {
    let pairs = [FIRST[0], DTVCC[0], OTHERS[0], OTHERS[1], DTVCC[1], FIRST[1]].concat();
    let wanted = [FIRST[0], DTVCC[0], DTVCC[1], FIRST[1]].concat();
    let sei = h264_sei(&t35(&GA94, &cc_data(&pairs)));
    let mut captions = Captions::new(Video::H264, &[]);
    let read_from_sei = read(&mut captions, &[&annex_b(&[&sei, &SLICE])]);
    assert_eq!(read_from_sei, wanted);
    let packet = [picture(true), mpeg2_a53(&pairs), MPEG2_SLICE.to_vec()].concat();
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&packet]), wanted);
    // Each kind kept apart, for a decoder of it alone.
    let kept = |kind: Kind| {
        let mut kept = Vec::new();
        kind.keep(&wanted, &mut kept);
        kept
    };
    assert_eq!(kept(Kind::Cea608), FIRST.concat());
    assert_eq!(kept(Kind::Cea708), DTVCC.concat());
}

#[test]
fn reads_a_dvds_captions_of_the_first_field() {
    let blocks = [([0x94, 0x20], [0x80, 0x80]), ([0xC8, 0x49], [0x15, 0x2C])];
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    // At a GOP's start, ahead of its first picture.
    let packet = [dvd(true, &blocks), picture(true), MPEG2_SLICE.to_vec()].concat();
    assert_eq!(read(&mut captions, &[&packet]), FIRST.concat());
    // The second of each block, where the even field's first.
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(
        read(&mut captions, &[&dvd(false, &blocks)]),
        [[0xFC, 0x80, 0x80], [0xFC, 0x15, 0x2C]].concat()
    );
    // Nor a pair marked as the other field's.
    let mut other = dvd(true, &blocks);
    other[9] = 0xFE;
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&other]), FIRST[1]);
    let mut other = dvd(false, &blocks);
    other[12] = 0xFE;
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&other]), [0xFC, 0x15, 0x2C]);
    // Not a block, nor those after it.
    let mut broken = dvd(true, &blocks);
    broken[15] = 0x7F;
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&broken]), FIRST[0]);
}

#[test]
fn reads_scte20s_captions_of_the_first_field_to_show() {
    let pairs = [
        (1, [0x94, 0x20]),
        (2, [0x80, 0x80]),
        (3, [0xC8, 0x49]),
        (0, [1, 2]),
    ];
    let first = [[0x04, 0x94, 0x20], [0x04, 0xC8, 0x49]].concat();
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    let packet = [picture(true), scte20(&pairs)].concat();
    assert_eq!(read(&mut captions, &[&packet]), first);
    // The other field's, where the bottom one shows first, as before any
    // picture says.
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    let packet = [picture(false), scte20(&pairs)].concat();
    assert_eq!(read(&mut captions, &[&packet]), [0x04, 0x80, 0x80]);
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&scte20(&pairs)]), [0x04, 0x80, 0x80]);
    // Past its bits, none.
    let mut cut = [picture(true), scte20(&pairs[..1])].concat();
    cut.pop();
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&cut]), NONE);
}

#[test]
fn keeps_to_the_form_mpeg2s_captions_are_first_found_in() {
    let blocks = [([0xC8, 0x49], [0x80, 0x80])];
    let a53 = [picture(true), mpeg2_a53(&FIRST[0])].concat();
    let dvd = dvd(true, &blocks);
    let scte = [picture(true), scte20(&[(1, [0x15, 0x2C])])].concat();
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(
        read(&mut captions, &[&a53, &dvd, &scte, &a53]),
        [FIRST[0], FIRST[0]].concat()
    );
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&dvd, &a53, &scte]), FIRST[1]);
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(
        read(&mut captions, &[&scte, &a53, &dvd]),
        [0x04, 0x15, 0x2C]
    );
    // Where none are, none is kept to.
    let empty = [picture(true), mpeg2_a53(&[])].concat();
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&empty, &dvd]), FIRST[1]);
    let empty = [picture(true), scte20(&[])].concat();
    let mut captions = Captions::new(Video::Mpeg2, &[]);
    assert_eq!(read(&mut captions, &[&empty, &dvd]), FIRST[1]);
}
