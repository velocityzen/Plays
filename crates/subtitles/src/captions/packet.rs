//! Finds the captions in the packets of an H.264, HEVC or MPEG-2 video.
//!
//! MPEG-2 has three forms of captions: ATSC A/53, SCTE-20 and the form of
//! DVDs. The first form that a stream uses is the only one that is read from
//! it.

/// The kind of closed captions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// CEA-608 captions of the first field, the older kind.
    Cea608,
    /// CEA-708 captions, the kind for digital television.
    Cea708,
}

impl Kind {
    /// Returns `true` if a triplet belongs to this kind of captions.
    ///
    /// `flags` is the first byte of the triplet.
    pub fn has(self, flags: u8) -> bool {
        match self {
            Self::Cea608 => flags & 0x03 == 0,
            Self::Cea708 => flags & 0x02 != 0,
        }
    }

    /// Adds the triplets of this kind in `pairs` to `kept`.
    ///
    /// Use it for a decoder that accepts only one kind, such as the CEA-608
    /// decoder of FFmpeg.
    pub fn keep(self, pairs: &[u8], kept: &mut Vec<u8>) {
        for pair in pairs.as_chunks::<3>().0 {
            if self.has(pair[0]) {
                kept.extend_from_slice(pair);
            }
        }
    }
}

/// A video codec that can carry captions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Video {
    /// H.264, also named AVC.
    H264,
    /// HEVC, also named H.265.
    Hevc,
    /// MPEG-2 video.
    Mpeg2,
}

impl Video {
    /// Returns the codec with the FFmpeg name `name`, for example `h264`.
    ///
    /// Returns `None` if this module cannot read captions from the codec.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "h264" => Some(Self::H264),
            "hevc" => Some(Self::Hevc),
            "mpeg2video" => Some(Self::Mpeg2),
            _ => None,
        }
    }
}

/// A reader for the captions in the packets of one video stream.
#[derive(Clone, Debug)]
pub struct Captions {
    video: Video,
    /// How many bytes give each NAL unit's length before it, as the
    /// stream's avcC or hvcC says: none where start codes come before
    /// them.
    lengths: Option<usize>,
    /// The form an MPEG-2 video's captions were first found in, which
    /// alone is read thereafter.
    form: Option<Form>,
    /// Whether the MPEG-2 picture read shows its top field first.
    top_field_first: bool,
}

/// MPEG-2's forms of captions in user data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    A53,
    Scte20,
    Dvd,
}

/// H.264's SEI NAL unit type.
const H264_SEI: u8 = 6;
/// HEVC's prefix SEI NAL unit type.
const HEVC_PREFIX_SEI: u8 = 39;
/// SEI's registered user data, ITU-T T.35's.
const REGISTERED: u32 = 4;
/// The most of a T.35 message kept: more than its pairs reach.
const MAX_T35: usize = 128;
/// T.35's start for A/53's captions: the US, ATSC, `GA94`.
const GA94: [u8; 7] = [0xB5, 0x00, 0x31, b'G', b'A', b'9', b'4'];

impl Captions {
    /// Creates a reader for a video stream.
    ///
    /// `extradata` is the codec configuration of the stream, as FFmpeg gives
    /// it. It says how the packets are divided into units.
    pub fn new(video: Video, extradata: &[u8]) -> Self {
        let lengths = match video {
            // An avcC record, as FFmpeg's H.264 decoder tells one.
            Video::H264 if extradata.len() >= 7 && extradata[0] == 1 => {
                Some(usize::from(extradata[4] & 3) + 1)
            }
            // An hvcC record, as FFmpeg's HEVC decoder tells one.
            Video::Hevc
                if extradata.len() > 22
                    && (extradata[0] != 0 || extradata[1] != 0 || extradata[2] > 1) =>
            {
                Some(usize::from(extradata[21] & 3) + 1)
            }
            _ => None,
        };
        Self {
            video,
            lengths,
            form: None,
            top_field_first: false,
        }
    }

    /// Reads the captions of one packet and adds their triplets to `pairs`.
    ///
    /// The triplets are in the order of the packet and can be of both kinds.
    /// The second field of CEA-608 is left out.
    pub fn read(&mut self, packet: &[u8], pairs: &mut Vec<u8>) {
        let header = match self.video {
            Video::Mpeg2 => return self.mpeg2(packet, pairs),
            Video::H264 => 1,
            Video::Hevc => 2,
        };
        for unit in units(packet, self.lengths) {
            let sei = match self.video {
                Video::H264 => unit.first().is_some_and(|byte| byte & 0x1F == H264_SEI),
                _ => unit
                    .first()
                    .is_some_and(|byte| (byte >> 1) & 0x3F == HEVC_PREFIX_SEI),
            };
            if sei && let Some(payload) = unit.get(header..) {
                messages(Rbsp::of(payload), pairs);
            }
        }
    }

    /// An MPEG-2 packet's user data, and its pictures' coding extensions,
    /// which say which field is first.
    fn mpeg2(&mut self, packet: &[u8], pairs: &mut Vec<u8>) {
        let mut at = 0;
        while let Some(start) = start_code(packet, at) {
            let rest = &packet[start..];
            match rest {
                // A picture coding extension.
                [0xB5, kind, _, _, flags, ..] if kind >> 4 == 8 => {
                    self.top_field_first = flags & 0x80 != 0;
                }
                // As FFmpeg's does, user data runs to the packet's end.
                [0xB2, data @ ..] => self.user_data(data, pairs),
                _ => {}
            }
            at = start;
        }
    }

    /// MPEG-2 user data's pairs, in a form this stream's may be in.
    fn user_data(&mut self, data: &[u8], pairs: &mut Vec<u8>) {
        let open = |form| self.form.is_none_or(|kept| kept == form);
        if open(Form::A53)
            && let [b'G', b'A', b'9', b'4', 3, flags, _, cc @ ..] = data
            && flags & 0x40 != 0
        {
            let count = usize::from(flags & 0x1F);
            if let Some(cc) = cc.get(..count * 3).filter(|_| count > 0) {
                valid(cc, pairs);
                self.form = Some(Form::A53);
            }
        } else if open(Form::Scte20)
            && let [3, kind, cc @ ..] = data
            && kind & 0x7F == 1
        {
            let mut bits = Bits { bytes: cc, at: 0 };
            let count = bits.take(5);
            for _ in 0..count {
                if bits.left() < 26 {
                    break;
                }
                bits.take(2);
                let field = bits.take(2);
                bits.take(5);
                let (one, two) = (bits.take(8) as u8, bits.take(8) as u8);
                bits.take(1);
                // The first field's, or that field's again (3:2 pulldown),
                // swapped where the bottom field shows first.
                let second = (field == 2) != !self.top_field_first;
                if field != 0 && !second {
                    pairs.extend([0x04, one.reverse_bits(), two.reverse_bits()]);
                }
            }
            if count > 0 {
                self.form = Some(Form::Scte20);
            }
        } else if open(Form::Dvd)
            && data.len() >= 11
            && let [b'C', b'C', 1, 0xF8, flags, blocks @ ..] = data
        {
            // Each block is a pair of each field's, the first field's
            // first where the flag says so.
            let first = flags & 0x80 != 0;
            let mut any = false;
            for block in blocks
                .as_chunks::<6>()
                .0
                .iter()
                .take_while(|block| block[0] & 0xFE == 0xFE)
            {
                any = true;
                if block[0] == 0xFF && first {
                    pairs.extend([0xFC, block[1], block[2]]);
                }
                if block[3] == 0xFF && !first {
                    pairs.extend([0xFC, block[4], block[5]]);
                }
            }
            if any {
                self.form = Some(Form::Dvd);
            }
        }
    }
}

/// The NAL units of `packet`: each after `lengths` bytes giving its length,
/// or where there are none, after its start code.
fn units(packet: &[u8], lengths: Option<usize>) -> impl Iterator<Item = &[u8]> {
    let mut at: usize = 0;
    std::iter::from_fn(move || match lengths {
        Some(lengths) => {
            let size = packet
                .get(at..at.checked_add(lengths)?)?
                .iter()
                .fold(0, |size: usize, byte| size << 8 | usize::from(*byte));
            let start = at + lengths;
            let end = start.checked_add(size)?;
            at = end;
            packet.get(start..end)
        }
        None => {
            let start = start_code(packet, at)?;
            let next = start_code(packet, start).map_or(packet.len(), |next| next - 3);
            at = next;
            // Without a 4-byte start code's zero.
            let unit = &packet[start..next];
            let zeros = unit.iter().rev().take_while(|byte| **byte == 0).count();
            Some(&unit[..unit.len() - zeros])
        }
    })
}

/// Where the next start code from `from` in `data` ends.
fn start_code(data: &[u8], from: usize) -> Option<usize> {
    data.get(from..)?
        .windows(3)
        .position(|window| window == [0, 0, 1])
        .map(|at| from + at + 3)
}

/// An SEI NAL unit's messages' pairs.
fn messages(mut rbsp: Rbsp, pairs: &mut Vec<u8>) {
    // Till its bytes run out, its trailing bits read as a message cut
    // short.
    while let (Some(kind), Some(size)) = (number(&mut rbsp), number(&mut rbsp)) {
        let mut message = [0; MAX_T35];
        let mut kept = 0;
        for _ in 0..size {
            let Some(byte) = rbsp.next() else {
                return;
            };
            if kind == REGISTERED && kept < MAX_T35 {
                message[kept] = byte;
                kept += 1;
            }
        }
        if kind == REGISTERED
            && let Some(data) = message[..kept].strip_prefix(&GA94)
        {
            a53(data, pairs);
        }
    }
}

/// An SEI message's type or size: 255 for each byte of 255, and the last.
fn number(rbsp: &mut Rbsp) -> Option<u32> {
    let mut number = 0u32;
    loop {
        let byte = rbsp.next()?;
        number = number.saturating_add(u32::from(byte));
        if byte != 0xFF {
            return Some(number);
        }
    }
}

/// A/53's `cc_data`, as FFmpeg reads it from SEI: its pairs, followed by
/// a marker byte.
fn a53(data: &[u8], pairs: &mut Vec<u8>) {
    let [3, flags, _, cc @ ..] = data else {
        return;
    };
    let count = usize::from(flags & 0x1F);
    if flags & 0x40 != 0 && count * 3 < cc.len() {
        valid(&cc[..count * 3], pairs);
    }
}

/// The valid triplets of `cc`, three bytes each: the first field's pairs
/// and DTVCC's, not the second field's.
fn valid(cc: &[u8], pairs: &mut Vec<u8>) {
    for pair in cc.as_chunks::<3>().0 {
        if pair[0] & 0x04 != 0 && pair[0] & 0x03 != 1 {
            pairs.extend_from_slice(pair);
        }
    }
}

/// A NAL unit's payload, without the bytes that keep it from looking like
/// a start code (a 3 after two zeros).
struct Rbsp<'a> {
    bytes: &'a [u8],
    zeros: u8,
}

impl<'a> Rbsp<'a> {
    fn of(bytes: &'a [u8]) -> Self {
        Self { bytes, zeros: 0 }
    }
}

impl Iterator for Rbsp<'_> {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        let (&byte, rest) = self.bytes.split_first()?;
        self.bytes = rest;
        if self.zeros >= 2 && byte == 3 {
            self.zeros = 0;
            return self.next();
        }
        self.zeros = if byte == 0 {
            self.zeros.saturating_add(1)
        } else {
            0
        };
        Some(byte)
    }
}

/// Bits read from the first byte's highest; zeros past the last.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: usize) -> u32 {
        (0..count).fold(0, |value, _| {
            let bit = self
                .bytes
                .get(self.at / 8)
                .map_or(0, |byte| (byte >> (7 - self.at % 8)) & 1);
            self.at += 1;
            value << 1 | u32::from(bit)
        })
    }

    fn left(&self) -> usize {
        (self.bytes.len() * 8).saturating_sub(self.at)
    }
}

#[cfg(test)]
#[path = "tests/packet.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/packet_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/packet_fuzz.rs"]
mod fuzz;
