use super::*;

#[test]
fn ntp_counts_from_1900_in_fixed_point() {
    let half = UNIX_EPOCH + Duration::from_millis(500);
    assert_eq!(ntp(half), (2_208_988_800u64 << 32) | (1 << 31));
    assert_eq!(ntp_after(0, 44_100, 44_100), 1 << 32);
    assert_eq!(ntp_after(0, 24_000, 48_000), 1 << 31);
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
