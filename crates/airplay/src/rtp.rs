//! The UDP packets of a sound stream, in the RTP format.
//!
//! There are packets with sound, sync packets that connect the RTP time to a
//! clock, answers to time requests of the receiver, and packets that the
//! receiver asked for again.

use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The number of frames in each packet of sound.
pub const FRAMES_PER_PACKET: usize = 352;
/// The number of channels.
pub const CHANNELS: usize = 2;

const AUDIO: u8 = 0x60;
/// Sound with earlier frames beside it, as RFC 2198 packs them.
const REDUNDANT: u8 = 0x61;
const SYNC: u8 = 0x54;
const TIMING_REQUEST: u8 = 0x52;
const TIMING_REPLY: u8 = 0x53;
const RETRANSMIT_REQUEST: u8 = 0x55;
const RETRANSMIT_REPLY: u8 = 0x56;
/// The marker bit, on the first packet of a stream.
const MARKER: u8 = 0x80;

/// Converts `time` into an NTP time: the seconds since 1900, as a fixed-point
/// number with 32 bits after the point.
pub fn ntp(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default() + NTP_TO_UNIX;
    (since.as_secs() << 32) | ((u64::from(since.subsec_nanos()) << 32) / 1_000_000_000)
}

/// Returns the current NTP time.
///
/// The first call reads the system clock. Later calls add the time since then,
/// so the result does not jump when the user changes the system clock.
pub fn ntp_now() -> u64 {
    static FIRST: LazyLock<(Instant, SystemTime)> =
        LazyLock::new(|| (Instant::now(), SystemTime::now()));
    let (first, time) = *FIRST;
    ntp(time + first.elapsed())
}

/// From 1900 to 1970.
const NTP_TO_UNIX: Duration = Duration::from_secs(2_208_988_800);

/// Returns the NTP time `frames` after `start`, at `rate` frames per second.
/// The result is exact for more than 2³² frames.
pub fn ntp_after(start: u64, frames: u64, rate: u32) -> u64 {
    let (seconds, rest) = (frames / u64::from(rate), frames % u64::from(rate));
    start
        .wrapping_add(seconds << 32)
        .wrapping_add((rest << 32) / u64::from(rate))
}

/// Returns the header of a packet of sound. `first` marks the first packet of
/// the stream.
pub fn audio_header(first: bool, seq: u16, timestamp: u32, ssrc: u32) -> [u8; 12] {
    let mut header = [0; 12];
    header[0] = 0x80;
    header[1] = AUDIO | if first { MARKER } else { 0 };
    header[2..4].copy_from_slice(&seq.to_be_bytes());
    header[4..8].copy_from_slice(&timestamp.to_be_bytes());
    header[8..12].copy_from_slice(&ssrc.to_be_bytes());
    header
}

/// Returns the header of a packet with a payload from [`redundant`].
pub fn redundant_header(first: bool, seq: u16, timestamp: u32, ssrc: u32) -> [u8; 12] {
    let mut header = audio_header(first, seq, timestamp, ssrc);
    header[1] = header[1] & MARKER | REDUNDANT;
    header
}

/// The largest number of earlier frames in one packet.
pub const EARLIER: usize = 7;

/// Creates a payload with `frame` and copies of `earlier` frames, in the
/// format of RFC 2198.
///
/// `timestamp` is the RTP time of `frame`. Each earlier frame has its own RTP
/// time, and the most recent one comes first. The payload contains as many
/// earlier frames as fit into `room` bytes.
///
/// Returns the headers, which are not encrypted, and then the frames, with
/// `frame` at the end.
pub fn redundant<'a>(
    frame: &[u8],
    timestamp: u32,
    earlier: impl IntoIterator<Item = (u32, &'a [u8])>,
    room: usize,
) -> (Vec<u8>, Vec<u8>) {
    let (mut headers, mut blocks) = (Vec::new(), Vec::new());
    let mut room = room.saturating_sub(1 + frame.len());
    for (time, block) in earlier.into_iter().take(EARLIER) {
        let back = timestamp.wrapping_sub(time);
        let takes = 4 + block.len();
        if takes > room || block.len() >= 1 << LENGTH_BITS || back >= 1 << BACK_BITS {
            break;
        }
        room -= takes;
        let header = u32::from(MORE | AUDIO) << 24 | back << LENGTH_BITS | block.len() as u32;
        headers.extend_from_slice(&header.to_be_bytes());
        blocks.extend_from_slice(block);
    }
    headers.push(AUDIO);
    blocks.extend_from_slice(frame);
    (headers, blocks)
}

/// In RFC 2198's headers: the bit that says that another follows, and how
/// many say how far back a block is, in frames, and its length.
const MORE: u8 = 0x80;
const BACK_BITS: u32 = 14;
const LENGTH_BITS: u32 = 10;

/// The bits of the sequence number of buffered sound, which has 24 bits.
pub const BUFFERED_SEQ: u32 = (1 << 24) - 1;
/// The smallest first sequence number of buffered sound. The upper 8 bits must
/// be 103, because receivers expect it.
pub const FIRST_BUFFERED: u32 = 103 << 16;

/// Returns the header of a buffered packet. It is similar to the header of a
/// realtime packet, but has a sequence number of 24 bits after the first byte.
pub fn buffered_header(seq: u32, timestamp: u32, ssrc: u32) -> [u8; 12] {
    let mut header = [0; 12];
    header[0] = 0x80;
    header[1..4].copy_from_slice(&(seq & BUFFERED_SEQ).to_be_bytes()[1..]);
    header[4..8].copy_from_slice(&timestamp.to_be_bytes());
    header[8..12].copy_from_slice(&ssrc.to_be_bytes());
    header
}

/// Creates a sync packet.
///
/// It tells the receiver that the frame with the RTP time `now` is sent at the
/// NTP time `ntp`, and must play `latency` frames later.
pub fn sync(first: bool, now: u32, latency: u32, ntp: u64) -> [u8; 20] {
    let mut packet = [0; 20];
    packet[0] = if first { 0x90 } else { 0x80 };
    packet[1] = SYNC | MARKER;
    packet[2..4].copy_from_slice(&7u16.to_be_bytes());
    packet[4..8].copy_from_slice(&now.wrapping_sub(latency).to_be_bytes());
    packet[8..16].copy_from_slice(&ntp.to_be_bytes());
    packet[16..20].copy_from_slice(&now.to_be_bytes());
    packet
}

/// Creates the answer to a time request that arrived at the NTP time `now`.
///
/// Returns `None` if `request` is not valid.
pub fn timing_reply(request: &[u8], now: u64) -> Option<[u8; 32]> {
    if request.len() < 32 || request[1] & !MARKER != TIMING_REQUEST {
        return None;
    }
    let mut reply = [0; 32];
    reply[0] = 0x80;
    reply[1] = TIMING_REPLY | MARKER;
    reply[2..4].copy_from_slice(&7u16.to_be_bytes());
    reply[8..16].copy_from_slice(&request[24..32]);
    reply[16..24].copy_from_slice(&now.to_be_bytes());
    reply[24..32].copy_from_slice(&now.to_be_bytes());
    Some(reply)
}

/// Reads a request to send packets again. Returns the first sequence number
/// and the number of packets.
pub fn resend_request(packet: &[u8]) -> Option<(u16, u16)> {
    if packet.len() < 8 || packet[1] & !MARKER != RETRANSMIT_REQUEST {
        return None;
    }
    Some((
        u16::from_be_bytes([packet[4], packet[5]]),
        u16::from_be_bytes([packet[6], packet[7]]),
    ))
}

/// Creates a packet that repeats `packet` after a request.
pub fn resend(packet: &[u8]) -> Vec<u8> {
    let mut reply = vec![0x80, RETRANSMIT_REPLY | MARKER, packet[2], packet[3]];
    reply.extend_from_slice(packet);
    reply
}

/// The packets, from the point of view of the receiver.
#[cfg(any(test, feature = "receiver"))]
pub mod receiver {
    use super::*;

    /// Creates a request for the time of the sender.
    pub fn timing_request(seq: u16, now: u64) -> [u8; 32] {
        let mut request = [0; 32];
        request[0] = 0x80;
        request[1] = TIMING_REQUEST | MARKER;
        request[2..4].copy_from_slice(&seq.to_be_bytes());
        request[24..32].copy_from_slice(&now.to_be_bytes());
        request
    }

    /// Creates a request to send `count` packets again, from the sequence
    /// number `first`.
    pub fn resend_request(first: u16, count: u16) -> [u8; 8] {
        let mut request = [0x80, RETRANSMIT_REQUEST | MARKER, 0, 1, 0, 0, 0, 0];
        request[4..6].copy_from_slice(&first.to_be_bytes());
        request[6..8].copy_from_slice(&count.to_be_bytes());
        request
    }

    /// Returns the sequence number and the RTP time of a packet of sound.
    pub fn audio(packet: &[u8]) -> Option<(u16, u32)> {
        (packet.len() >= 12 && matches!(packet[1] & !MARKER, AUDIO | REDUNDANT)).then(|| {
            (
                u16::from_be_bytes([packet[2], packet[3]]),
                u32::from_be_bytes(packet[4..8].try_into().unwrap()),
            )
        })
    }

    /// Finds the earlier frames in the payload of a packet.
    ///
    /// Returns the length of the headers, and an entry for each earlier frame,
    /// in order. An entry has the distance in frames to the current frame, and
    /// the length in bytes. Returns `None` if the headers have no end.
    pub fn redundant(packet: &[u8]) -> Option<(usize, Vec<(u32, usize)>)> {
        if packet[1] & !MARKER != REDUNDANT {
            return Some((0, Vec::new()));
        }
        let mut earlier = Vec::new();
        let mut rest = &packet[12..];
        while rest.first()? & MORE != 0 {
            let (header, after) = rest.split_first_chunk::<4>()?;
            let header = u32::from_be_bytes(*header);
            let bits = |from: u32, count: u32| header >> from & ((1 << count) - 1);
            earlier.push((bits(LENGTH_BITS, BACK_BITS), bits(0, LENGTH_BITS) as usize));
            rest = after;
        }
        Some((earlier.len() * 4 + 1, earlier))
    }

    /// Returns the sequence number, the RTP time and the SSRC of a buffered
    /// packet.
    pub fn buffered(packet: &[u8]) -> Option<(u32, u32, u32)> {
        (packet.len() >= 12 && packet[0] == 0x80).then(|| {
            (
                u32::from_be_bytes(packet[0..4].try_into().unwrap()) & BUFFERED_SEQ,
                u32::from_be_bytes(packet[4..8].try_into().unwrap()),
                u32::from_be_bytes(packet[8..12].try_into().unwrap()),
            )
        })
    }

    /// Returns the RTP time without the latency, the NTP time, and the RTP
    /// time of a sync packet.
    pub fn sync(packet: &[u8]) -> Option<(u32, u64, u32)> {
        (packet.len() >= 20 && packet[1] & !MARKER == SYNC).then(|| {
            (
                u32::from_be_bytes(packet[4..8].try_into().unwrap()),
                u64::from_be_bytes(packet[8..16].try_into().unwrap()),
                u32::from_be_bytes(packet[16..20].try_into().unwrap()),
            )
        })
    }

    /// Returns the original packet inside a packet that was sent again.
    pub fn resent(packet: &[u8]) -> Option<&[u8]> {
        (packet.len() > 4 && packet[1] & !MARKER == RETRANSMIT_REPLY).then(|| &packet[4..])
    }
}

#[cfg(test)]
#[path = "tests/rtp_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/rtp.rs"]
mod tests;
