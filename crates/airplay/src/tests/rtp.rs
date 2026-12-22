use super::*;

#[test]
fn ntp_counts_from_1900_in_fixed_point() {
    let half = UNIX_EPOCH + Duration::from_millis(500);
    assert_eq!(ntp(half), (2_208_988_800u64 << 32) | (1 << 31));
    assert_eq!(ntp_after(0, 44_100, 44_100), 1 << 32);
    assert_eq!(ntp_after(0, 24_000, 48_000), 1 << 31);
}

/// 2^32 frames are 24.9 hours at 48 kHz.
#[test]
fn ntp_goes_on_past_a_day_of_sound() {
    let start = 2_208_988_800u64 << 32;
    for rate in [44_100, 48_000] {
        let hour = u64::from(rate) * 3600;
        for hours in [0, 1, 24, 25, 5 * 24, 365 * 24] {
            assert_eq!(
                ntp_after(start, hours * hour, rate),
                start + ((hours * 3600) << 32),
                "{hours} hours at {rate} Hz"
            );
        }
        for frames in [(1 << 32) - 1, 1 << 32, (1 << 32) + 1] {
            let after = ((u128::from(frames) << 32) / u128::from(rate)) as u64;
            assert_eq!(ntp_after(start, frames, rate), start + after);
        }
    }
    // Its seconds start over in 2036, as NTP's do.
    assert_eq!(ntp_after(u64::MAX, 48_000, 48_000), u64::from(u32::MAX));
}

/// A receiver follows the answers to its clock requests, and plays by the
/// times sync packets tell: both are of one clock.
#[test]
fn the_time_told_never_goes_back() {
    let times: Vec<u64> = (0..100).map(|_| ntp_now()).collect();
    assert!(times.is_sorted(), "{times:?}");
    let now = ntp(SystemTime::now());
    assert!(now.abs_diff(times[0]) < 60 << 32, "{now} {}", times[0]);
}

#[test]
fn a_timing_reply_echoes_the_requests_send_time() {
    let request = receiver::timing_request(3, 0x1122_3344_5566_7788);
    let reply = timing_reply(&request, 42).unwrap();
    assert_eq!(&reply[..2], [0x80, 0xD3]);
    assert_eq!(reply[8..16], 0x1122_3344_5566_7788u64.to_be_bytes());
    assert_eq!(reply[16..24], 42u64.to_be_bytes());
    assert_eq!(timing_reply(&[0; 8], 42), None);
}

#[test]
fn a_sync_packet_says_where_playing_is_behind_sending() {
    let packet = sync(true, 100_000, 66_150, 7);
    assert_eq!(&packet[..2], [0x90, 0xD4]);
    assert_eq!(
        receiver::sync(&packet),
        Some((100_000 - 66_150, 7, 100_000))
    );
    // RTP time wraps.
    assert_eq!(
        receiver::sync(&sync(false, 5, 10, 0)).unwrap().0,
        u32::MAX - 4
    );
}

#[test]
fn a_resent_packet_is_the_original_wrapped() {
    let header = audio_header(false, 513, 9, 1);
    let mut packet = header.to_vec();
    packet.extend([0, 1, 0xff, 0xfe]);
    assert_eq!(
        resend_request(&receiver::resend_request(513, 2)),
        Some((513, 2))
    );
    let reply = resend(&packet);
    assert_eq!(receiver::resent(&reply), Some(packet.as_slice()));
    assert_eq!(receiver::audio(&packet), Some((513, 9)));
}

/// A packet carries earlier frames as RFC 2198 has it: of each, that more
/// follow, realtime sound's payload type, how far back it is, in 14 bits,
/// and its length, in 10; then its own payload type alone, and the frames,
/// its own last.
#[test]
fn a_packet_carries_earlier_frames_as_rfc_2198_has_it() {
    let header = redundant_header(true, 513, 9, 7);
    assert_eq!(header[..4], [0x80, 0xE1, 2, 1]);
    assert_eq!(header[4..], audio_header(true, 513, 9, 7)[4..]);
    assert_eq!(redundant_header(false, 513, 9, 7)[1], 0x61);
    assert_eq!(receiver::audio(&header), Some((513, 9)));

    // RTP time wraps around.
    let earlier = [(u32::MAX - 100, &[1, 1, 1][..]), (u32::MAX - 452, &[2])];
    let (clear, blocks) = redundant(&[3, 3], 251, earlier, 1_000);
    let (one, two) = (352u32 << 10 | 3, 704u32 << 10 | 1);
    let expected = [
        &(0xE0 << 24 | one).to_be_bytes()[..],
        &(0xE0 << 24 | two).to_be_bytes(),
        &[0x60],
    ]
    .concat();
    assert_eq!(clear, expected);
    assert_eq!(blocks, [1, 1, 1, 2, 3, 3]);
    let packet = [&header[..], &clear, &blocks].concat();
    assert_eq!(
        receiver::redundant(&packet),
        Some((9, vec![(352, 3), (704, 1)]))
    );
}

/// The earlier frames a packet carries are the last ones, seven at most, as
/// long as they and what says where they are fit in the room there is, and
/// how long and how far back each is fits in its header.
#[test]
fn a_packet_carries_only_the_earlier_frames_that_fit() {
    let carried = |frame: usize, earlier: &[(u32, usize)], room: usize| {
        let blocks: Vec<_> = earlier
            .iter()
            .map(|&(back, length)| (back, vec![0; length]))
            .collect();
        let earlier = (blocks.iter()).map(|(back, block)| (20_000 - back, &block[..]));
        let (clear, blocks) = redundant(&vec![0; frame], 20_000, earlier, room);
        let carried = (clear.len() - 1) / 4;
        if carried > 0 {
            assert!(clear.len() + blocks.len() <= room);
        }
        carried
    };
    let of = |length: usize| -> Vec<(u32, usize)> { (1..=9).map(|n| (n * 352, length)).collect() };
    assert_eq!(carried(10, &[], 1_000), 0);
    assert_eq!(carried(10, &of(10), 1_000), 7, "seven at most");
    // Its own payload type and frame take 11, and each of the others 14.
    assert_eq!(carried(10, &of(10), 11 + 2 * 14), 2);
    assert_eq!(carried(10, &of(10), 11 + 2 * 14 - 1), 1);
    assert_eq!(carried(10, &of(10), 11 + 13), 0);
    assert_eq!(carried(2_000, &of(10), 1_000), 0, "itself past the room");
    // None past one that doesn't fit, though they would.
    assert_eq!(carried(10, &[(352, 500), (704, 10)], 100), 0);
    assert_eq!(carried(10, &of(1_023), 1_500), 1);
    assert_eq!(carried(10, &of(1_024), 1_500), 0, "too long to say");
    assert_eq!(carried(10, &[(16_383, 10)], 1_000), 1);
    assert_eq!(carried(10, &[(16_384, 10)], 1_000), 0, "too far to say");
}

/// Headers that don't end are no packet's; a realtime packet of no earlier
/// frames has none.
#[test]
fn headers_of_earlier_frames_that_do_not_end_are_none() {
    let packet = |payload: &[u8]| [&redundant_header(false, 1, 2, 3)[..], payload].concat();
    assert_eq!(receiver::redundant(&packet(&[])), None);
    assert_eq!(receiver::redundant(&packet(&[0xE0, 1, 2, 3])), None);
    assert_eq!(receiver::redundant(&packet(&[0xE0, 1, 2])), None);
    assert_eq!(receiver::redundant(&packet(&[0x60])), Some((1, Vec::new())));
    let plain = [&audio_header(true, 1, 2, 3)[..], &[0xE0, 1]].concat();
    assert_eq!(receiver::redundant(&plain), Some((0, Vec::new())));
}

/// A buffered packet's sequence number is in the 24 bits after its first
/// byte, from 103 in the top one; it wraps around past them.
#[test]
fn a_buffered_header_has_a_24_bit_sequence_number() {
    let header = buffered_header(FIRST_BUFFERED | 0x1234, 0xA0B0_C0D0, 7);
    assert_eq!(header[..4], [0x80, 103, 0x12, 0x34]);
    assert_eq!(
        receiver::buffered(&header),
        Some((FIRST_BUFFERED | 0x1234, 0xA0B0_C0D0, 7))
    );
    assert_eq!(header[8..], 7u32.to_be_bytes());
    let last = buffered_header(BUFFERED_SEQ, 0, 0);
    assert_eq!(receiver::buffered(&last), Some((BUFFERED_SEQ, 0, 0)));
    assert_eq!(
        buffered_header(BUFFERED_SEQ + 1, 0, 0)[..4],
        [0x80, 0, 0, 0]
    );
    assert_eq!(receiver::buffered(&header[..11]), None);
    assert_eq!(receiver::buffered(&audio_header(false, 1, 0, 0)[1..]), None);
}
