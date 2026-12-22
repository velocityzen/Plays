//! The UDP side of sending sound: RTP audio packets, sync packets that tie
//! RTP time to the clock, timing replies to the receiver's clock requests,
//! and resending what it missed.

use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Frames in each audio packet.
pub const FRAMES_PER_PACKET: usize = 352;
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

/// Seconds since 1900, as NTP counts them, in 32.32 fixed point.
pub fn ntp(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default() + NTP_TO_UNIX;
    (since.as_secs() << 32) | ((u64::from(since.subsec_nanos()) << 32) / 1_000_000_000)
}

/// The time now, for a receiver to follow: the system's as it was first
/// asked for, gone on evenly since. A sound's sync packets tell times
/// counted from its start, so a system clock set anew since would part them
/// from the answers to the receiver's clock requests.
pub fn ntp_now() -> u64 {
    static FIRST: LazyLock<(Instant, SystemTime)> =
        LazyLock::new(|| (Instant::now(), SystemTime::now()));
    let (first, time) = *FIRST;
    ntp(time + first.elapsed())
}

/// From 1900 to 1970.
const NTP_TO_UNIX: Duration = Duration::from_secs(2_208_988_800);

/// NTP time `frames` after `start`, at `rate` frames a second. Whole
/// seconds are counted apart: 2^32 frames, a day of sound, leave no room in
/// 64 bits for a time's fraction.
pub fn ntp_after(start: u64, frames: u64, rate: u32) -> u64 {
    let (seconds, rest) = (frames / u64::from(rate), frames % u64::from(rate));
    start
        .wrapping_add(seconds << 32)
        .wrapping_add((rest << 32) / u64::from(rate))
}

pub fn audio_header(first: bool, seq: u16, timestamp: u32, ssrc: u32) -> [u8; 12] {
    let mut header = [0; 12];
    header[0] = 0x80;
    header[1] = AUDIO | if first { MARKER } else { 0 };
    header[2..4].copy_from_slice(&seq.to_be_bytes());
    header[4..8].copy_from_slice(&timestamp.to_be_bytes());
    header[8..12].copy_from_slice(&ssrc.to_be_bytes());
    header
}

/// An audio packet's header where its payload is `redundant`'s.
pub fn redundant_header(first: bool, seq: u16, timestamp: u32, ssrc: u32) -> [u8; 12] {
    let mut header = audio_header(first, seq, timestamp, ssrc);
    header[1] = header[1] & MARKER | REDUNDANT;
    header
}

/// The most earlier frames a packet carries, as Apple's senders send them.
pub const EARLIER: usize = 7;

/// `frame`, of RTP time `timestamp`, with the frames `earlier`, each with
/// its own RTP time, the last one first, as RFC 2198 packs them: what says
/// where each is, which goes in the clear, and all of them, `frame` last.
/// As many go as fit in `room` with it, each no longer than its length can
/// say.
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

/// Buffered sound's sequence numbers, in 24 bits, from where the payload
/// type is in realtime's header; the first packet's is 103 in its top byte
/// and any 16 bits below, as receivers have taken it.
pub const BUFFERED_SEQ: u32 = (1 << 24) - 1;
pub const FIRST_BUFFERED: u32 = 103 << 16;

/// A buffered packet's header: realtime's, but its sequence number in the
/// 24 bits after the first byte.
pub fn buffered_header(seq: u32, timestamp: u32, ssrc: u32) -> [u8; 12] {
    let mut header = [0; 12];
    header[0] = 0x80;
    header[1..4].copy_from_slice(&(seq & BUFFERED_SEQ).to_be_bytes()[1..]);
    header[4..8].copy_from_slice(&timestamp.to_be_bytes());
    header[8..12].copy_from_slice(&ssrc.to_be_bytes());
    header
}

/// Tells the receiver that the frame at RTP time `now` is sent at NTP time
/// `ntp`, and to play it `latency` frames later.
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

/// The answer to a timing request: its send time back, and when it came
/// and goes, on our clock.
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

/// The packets a resend request asks for: the first sequence number and
/// how many.
pub fn resend_request(packet: &[u8]) -> Option<(u16, u16)> {
    if packet.len() < 8 || packet[1] & !MARKER != RETRANSMIT_REQUEST {
        return None;
    }
    Some((
        u16::from_be_bytes([packet[4], packet[5]]),
        u16::from_be_bytes([packet[6], packet[7]]),
    ))
}

/// A packet sent again, wrapped as a reply.
pub fn resend(packet: &[u8]) -> Vec<u8> {
    let mut reply = vec![0x80, RETRANSMIT_REPLY | MARKER, packet[2], packet[3]];
    reply.extend_from_slice(packet);
    reply
}

/// The receiver's side.
#[cfg(any(test, feature = "receiver"))]
pub mod receiver {
    use super::*;

    pub fn timing_request(seq: u16, now: u64) -> [u8; 32] {
        let mut request = [0; 32];
        request[0] = 0x80;
        request[1] = TIMING_REQUEST | MARKER;
        request[2..4].copy_from_slice(&seq.to_be_bytes());
        request[24..32].copy_from_slice(&now.to_be_bytes());
        request
    }

    pub fn resend_request(first: u16, count: u16) -> [u8; 8] {
        let mut request = [0x80, RETRANSMIT_REQUEST | MARKER, 0, 1, 0, 0, 0, 0];
        request[4..6].copy_from_slice(&first.to_be_bytes());
        request[6..8].copy_from_slice(&count.to_be_bytes());
        request
    }

    /// An audio packet's sequence number and RTP time.
    pub fn audio(packet: &[u8]) -> Option<(u16, u32)> {
        (packet.len() >= 12 && matches!(packet[1] & !MARKER, AUDIO | REDUNDANT)).then(|| {
            (
                u16::from_be_bytes([packet[2], packet[3]]),
                u32::from_be_bytes(packet[4..8].try_into().unwrap()),
            )
        })
    }

    /// Where the earlier frames are in an audio packet's payload, if it
    /// may carry any: how long the headers before it are, and of each, how
    /// many frames back it is and how long it is, in order. None for one
    /// whose headers don't end.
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

    /// A buffered packet's sequence number, in 24 bits, RTP time and
    /// SSRC.
    pub fn buffered(packet: &[u8]) -> Option<(u32, u32, u32)> {
        (packet.len() >= 12 && packet[0] == 0x80).then(|| {
            (
                u32::from_be_bytes(packet[0..4].try_into().unwrap()) & BUFFERED_SEQ,
                u32::from_be_bytes(packet[4..8].try_into().unwrap()),
                u32::from_be_bytes(packet[8..12].try_into().unwrap()),
            )
        })
    }

    /// A sync packet's RTP time less latency, NTP time and RTP time.
    pub fn sync(packet: &[u8]) -> Option<(u32, u64, u32)> {
        (packet.len() >= 20 && packet[1] & !MARKER == SYNC).then(|| {
            (
                u32::from_be_bytes(packet[4..8].try_into().unwrap()),
                u64::from_be_bytes(packet[8..16].try_into().unwrap()),
                u32::from_be_bytes(packet[16..20].try_into().unwrap()),
            )
        })
    }

    /// A resent packet's original.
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
