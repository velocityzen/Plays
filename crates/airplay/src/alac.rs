//! Apple Lossless (ALAC), as AirPlay sends it.
//!
//! Each packet is one frame of the codec, with 16-bit or 24-bit stereo
//! samples. The encoder predicts each sample from the samples before it, and
//! writes the difference with adaptive Golomb codes. The result has about half
//! the size of PCM, and decodes to the same samples. If a compressed frame is
//! not smaller than its samples, the encoder writes the samples without
//! compression.
//!
//! For 24-bit samples, the low byte of each sample is stored as it is, and the
//! upper 16 bits are compressed. The encoder from Apple does the same.
//! Receivers decode the frames with the fixed parameters in the `fmtp` line of
//! the ANNOUNCE request.

/// Frames in a whole frame, a packet's; one with fewer says how many it
/// has.
const FRAMES: usize = crate::rtp::FRAMES_PER_PACKET;
const BIT_DEPTH: u32 = 16;
/// The deeper of the two depths, whose low byte is shifted off.
const DEEP: u32 = 24;
/// Bits a channel's samples take once predicted: one more than the
/// samples, as the difference of two channels takes.
const CHANNEL_BITS: u32 = BIT_DEPTH + 1;
/// The codes' parameters, as the `fmtp` gives them: how fast the history
/// of the residuals follows them, where it starts, and the most bits a
/// code's remainder takes.
const HISTORY_MULTIPLIER: u32 = 40;
const INITIAL_HISTORY: u32 = 10;
const RICE_LIMIT: u32 = 14;
/// What each channel scales the history's multiplier by, in quarters.
const HISTORY_FACTOR: u32 = 4;
/// The fixed point of the filter's coefficients.
const DEN_SHIFT: u32 = 9;
/// The fixed point of the weight the channels are mixed by.
const MIX_BITS: u32 = 2;
/// The orders of the filters tried.
const ORDERS: [usize; 2] = [4, 8];
/// Times the filter runs over a frame to settle before it codes it.
const SETTLING: usize = 2;
/// Elements: a pair of channels, and the end.
const PAIR: u32 = 1;
const END: u32 = 7;
/// Values whose quotient is more than this are written whole.
const MAX_ONES: u32 = 8;
/// The longest run of zeros one code gives.
const LONGEST_RUN: u32 = 0xffff;

/// Encodes the interleaved 16-bit stereo samples of one packet as one frame.
pub fn encode(samples: &[i16]) -> Vec<u8> {
    let samples: Vec<i32> = samples.iter().map(|&sample| i32::from(sample)).collect();
    encode_in(&samples, BIT_DEPTH)
}

/// Encodes the interleaved 24-bit stereo samples of one packet as one frame.
/// Each `i32` contains one 24-bit sample.
pub fn encode_24(samples: &[i32]) -> Vec<u8> {
    encode_in(samples, DEEP)
}

/// `samples`, `depth` bits each, as a frame.
fn encode_in(samples: &[i32], depth: u32) -> Vec<u8> {
    let (left, right): (Vec<i32>, Vec<i32>) = samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[left, right]| (left, right))
        .unzip();
    let plain = header_bits(left.len()) + left.len() as u64 * 2 * u64::from(depth) + 3;
    match compressed(&left, &right, depth - BIT_DEPTH) {
        Some(bits) if (bits.len() as u64) < plain => bits.finish(),
        _ => uncompressed(&left, &right, depth),
    }
}

/// The bits of a frame's header.
fn header_bits(frames: usize) -> u64 {
    3 + 4 + 12 + 4 + if frames == FRAMES { 0 } else { 32 }
}

/// A frame's header: of `frames`, sent as they are if `escaped`, `shift`
/// bits of each sample shifted off.
fn header(bits: &mut Bits, frames: usize, escaped: bool, shift: u32) {
    let partial = frames != FRAMES;
    bits.put(PAIR, 3);
    // The element's instance, and 12 bits unused.
    bits.put(0, 4);
    bits.put(0, 12);
    bits.put(u32::from(partial), 1);
    // The bytes shifted off.
    bits.put(shift / 8, 2);
    bits.put(u32::from(escaped), 1);
    if partial {
        bits.put(frames as u32, 32);
    }
}

fn uncompressed(left: &[i32], right: &[i32], depth: u32) -> Vec<u8> {
    let mut bits = Bits::default();
    header(&mut bits, left.len(), true, 0);
    for (&left, &right) in left.iter().zip(right) {
        bits.put(left as u32, depth);
        bits.put(right as u32, depth);
    }
    bits.put(END, 3);
    bits.finish()
}

/// The frame compressed, `shift` low bits of each sample shifted off and
/// sent as they are: or none where a decoder might not take it back as it
/// is, where a prediction's sum overflows, which decoders round
/// differently, or a code stands where they keep their history
/// differently.
fn compressed(left: &[i32], right: &[i32], shift: u32) -> Option<Bits> {
    let high =
        |channel: &[i32]| -> Vec<i32> { channel.iter().map(|&sample| sample >> shift).collect() };
    let (weight, u, v) = mixed(&high(left), &high(right));
    let mut bits = Bits::default();
    header(&mut bits, left.len(), false, shift);
    bits.put(MIX_BITS, 8);
    bits.put(weight as u32, 8);
    let channels = [predicted(&u)?, predicted(&v)?];
    for (coefficients, _) in &channels {
        // Mode 0, a filter of its own, and its fixed point.
        bits.put(DEN_SHIFT, 8);
        bits.put(HISTORY_FACTOR << 5 | coefficients.len() as u32, 8);
        for &coefficient in coefficients {
            bits.put(u32::from(coefficient as u16), 16);
        }
    }
    // What was shifted off, a frame's left then right, before the codes.
    if shift > 0 {
        for (&left, &right) in left.iter().zip(right) {
            bits.put(left as u32, shift);
            bits.put(right as u32, shift);
        }
    }
    for (_, residuals) in &channels {
        code(&mut bits, residuals)?;
    }
    bits.put(END, 3);
    Some(bits)
}

/// The two channels mixed by the weight of left in the first that leaves
/// least to code, and the weight: the first a weighted mean of the two,
/// the second their difference; or, by none, left and right as they are.
fn mixed(left: &[i32], right: &[i32]) -> (i32, Vec<i32>, Vec<i32>) {
    let mix = |weight: i32| -> (Vec<i32>, Vec<i32>) {
        if weight == 0 {
            return (left.to_vec(), right.to_vec());
        }
        let rest = (1 << MIX_BITS) - weight;
        left.iter()
            .zip(right)
            .map(|(&l, &r)| ((weight * l + rest * r) >> MIX_BITS, l - r))
            .unzip()
    };
    // How far each sample is from the last, a guess at what's left to
    // code.
    let spread = |channel: &[i32]| -> i64 {
        channel
            .windows(2)
            .map(|pair| i64::from((pair[1] - pair[0]).abs()))
            .sum()
    };
    let weight = (0..=1 << MIX_BITS)
        .min_by_key(|&weight| {
            let (u, v) = mix(weight);
            spread(&u) + spread(&v)
        })
        .unwrap_or(0);
    let (u, v) = mix(weight);
    (weight, u, v)
}

/// The filter a channel is coded with, as it starts, and what it leaves:
/// of the orders tried, the one whose codes are shortest. None where a
/// prediction's sum overflows.
fn predicted(channel: &[i32]) -> Option<(Vec<i16>, Vec<i32>)> {
    let mut best: Option<(u64, Vec<i16>, Vec<i32>)> = None;
    for order in ORDERS {
        let mut coefficients = first_coefficients(order);
        for _ in 0..SETTLING {
            residuals(channel, &mut coefficients)?;
        }
        let start = coefficients.clone();
        let residuals = residuals(channel, &mut coefficients)?;
        let mut bits = Bits::default();
        code(&mut bits, &residuals)?;
        let length = bits.len() as u64;
        if best
            .as_ref()
            .is_none_or(|(shortest, ..)| length < *shortest)
        {
            best = Some((length, start, residuals));
        }
    }
    best.map(|(_, start, residuals)| (start, residuals))
}

/// The filter's coefficients before it settles: Apple's encoder's, much
/// as a second difference predicts.
fn first_coefficients(order: usize) -> Vec<i16> {
    let one = 1 << DEN_SHIFT;
    let mut coefficients = vec![0; order];
    for (coefficient, sixteenths) in coefficients.iter_mut().zip([38, -29, -2]) {
        *coefficient = ((sixteenths * one) >> 4) as i16;
    }
    coefficients
}

/// What the filter misses of each sample of `channel`, the filter adapting
/// as it goes, as a decoder's does. The first sample goes as it is, the
/// next as differences, till there are enough before one to predict it.
/// None where a prediction's sum overflows.
fn residuals(channel: &[i32], coefficients: &mut [i16]) -> Option<Vec<i32>> {
    let order = coefficients.len();
    let mut out = Vec::with_capacity(channel.len());
    let Some(&first) = channel.first() else {
        return Some(out);
    };
    out.push(first);
    for at in 1..channel.len().min(order + 1) {
        out.push(fit(channel[at].wrapping_sub(channel[at - 1])));
    }
    for at in order + 1..channel.len() {
        let top = channel[at - order - 1];
        let sum = weighed(coefficients, &channel[..at], top);
        let predicted = sum.checked_add(1 << (DEN_SHIFT - 1))? >> DEN_SHIFT;
        let residual = fit(channel[at].wrapping_sub(top).wrapping_sub(predicted));
        out.push(residual);
        adapt(coefficients, &channel[..at], top, residual, DEN_SHIFT);
    }
    Some(out)
}

/// The filter's sum over the samples before the next, each less `top`,
/// the one before it: the newest by the first coefficient.
fn weighed(coefficients: &[i16], before: &[i32], top: i32) -> i32 {
    coefficients
        .iter()
        .zip(before.iter().rev())
        .fold(0i32, |sum, (&coefficient, &sample)| {
            sum.wrapping_add(i32::from(coefficient).wrapping_mul(sample.wrapping_sub(top)))
        })
}

/// Nudge the filter, of fixed point `den_shift`, toward what it missed by
/// `residual`: each coefficient by one, the oldest sample's first, till
/// what it missed is made up.
fn adapt(coefficients: &mut [i16], before: &[i32], top: i32, residual: i32, den_shift: u32) {
    let order = coefficients.len();
    let sign = residual.signum();
    if sign == 0 {
        return;
    }
    let mut left = residual;
    for k in (0..order).rev() {
        let difference = top.wrapping_sub(before[before.len() - 1 - k]);
        let step = difference.signum() * sign;
        coefficients[k] = coefficients[k].wrapping_sub(step as i16);
        let made_up = (step.wrapping_mul(difference) >> den_shift).wrapping_mul((order - k) as i32);
        left = left.wrapping_sub(made_up);
        if left.signum() != sign {
            break;
        }
    }
}

/// `value` in the bits a channel takes, its sign carried up.
fn fit(value: i32) -> i32 {
    let shift = 32 - CHANNEL_BITS;
    (value << shift) >> shift
}

/// The parameter of the code for the next value, from the history.
fn parameter(history: u32) -> u32 {
    (31 - ((history >> 9) + 3).leading_zeros()).min(RICE_LIMIT)
}

/// The parameter of the code for a run of zeros, from the history.
fn run_parameter(history: u32) -> u32 {
    (history.leading_zeros() + ((history + 16) >> 6)).saturating_sub(24)
}

/// A channel's residuals in adaptive Golomb codes: each folded to a
/// natural number, even for those not below zero, and coded by a
/// parameter the history of those before it sets. Where the history is
/// low, a run of zeros follows in a code of its own. None where a code
/// stands where decoders keep their history differently.
fn code(bits: &mut Bits, residuals: &[i32]) -> Option<()> {
    let multiplier = HISTORY_MULTIPLIER * HISTORY_FACTOR / 4;
    let mut history = INITIAL_HISTORY;
    let mut after_run = 0;
    let mut at = 0;
    while at < residuals.len() {
        let residual = residuals[at];
        let folded = if residual < 0 {
            residual.unsigned_abs() * 2 - 1
        } else {
            residual.unsigned_abs() * 2
        };
        // After a run, the value that ends it isn't 0, and is coded less
        // one.
        let value = folded - after_run;
        // Apple's decoder clamps the history by the value less that one,
        // FFmpeg's by the value: they differ only here.
        if after_run == 1 && value == LONGEST_RUN {
            return None;
        }
        put_code(bits, value, parameter(history), CHANNEL_BITS);
        at += 1;
        history = multiplier
            .wrapping_mul(folded)
            .wrapping_add(history)
            .wrapping_sub(multiplier.wrapping_mul(history) >> 9);
        if value > LONGEST_RUN {
            history = LONGEST_RUN;
        }
        after_run = 0;
        if history << 2 < 512 && at < residuals.len() {
            let run = residuals[at..]
                .iter()
                .take_while(|&&residual| residual == 0)
                .count()
                .min(LONGEST_RUN as usize);
            put_code(bits, run as u32, run_parameter(history), 16);
            at += run;
            after_run = u32::from(run < LONGEST_RUN as usize);
            history = 0;
        }
    }
    Some(())
}

/// `value` in the Golomb code by `parameter`: its quotient by one less
/// than 2 to the parameter in ones and a zero, then the remainder; or, for
/// a quotient past `MAX_ONES`, nine ones and the value whole, in
/// `whole_bits`.
fn put_code(bits: &mut Bits, value: u32, parameter: u32, whole_bits: u32) {
    let divisor = (1 << parameter) - 1;
    let quotient = value / divisor;
    if quotient > MAX_ONES {
        bits.put(0x1ff, 9);
        bits.put(value, whole_bits);
        return;
    }
    bits.put((1 << quotient) - 1, quotient);
    bits.put(0, 1);
    if parameter != 1 {
        let remainder = value % divisor;
        if remainder > 0 {
            bits.put(remainder + 1, parameter);
        } else {
            bits.put(0, parameter - 1);
        }
    }
}

/// Bits written, the first in each byte's highest.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    /// Bits used of the last byte, 0 for none.
    used: u32,
}

impl Bits {
    /// The lowest `count` bits of `value`, the highest first.
    fn put(&mut self, value: u32, count: u32) {
        for bit in (0..count).rev() {
            if self.used == 0 {
                self.bytes.push(0);
            }
            let byte = self.bytes.last_mut().expect("a byte was pushed");
            *byte |= (((value >> bit) & 1) as u8) << (7 - self.used);
            self.used = (self.used + 1) % 8;
        }
    }

    fn len(&self) -> usize {
        self.bytes.len() * 8
            - if self.used == 0 {
                0
            } else {
                8 - self.used as usize
            }
    }

    fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// Decodes a frame to interleaved 16-bit stereo samples.
///
/// Returns `None` if the frame is not valid, or does not contain 16-bit
/// stereo.
#[cfg(any(test, feature = "receiver"))]
pub fn decode(frame: &[u8]) -> Option<Vec<i16>> {
    decode_in(frame, BIT_DEPTH)?
        .into_iter()
        .map(|sample| i16::try_from(sample).ok())
        .collect()
}

/// Decodes a frame to interleaved 24-bit stereo samples.
///
/// Returns `None` if the frame is not valid, or does not contain 24-bit
/// stereo.
#[cfg(any(test, feature = "receiver"))]
pub fn decode_24(frame: &[u8]) -> Option<Vec<i32>> {
    decode_in(frame, DEEP)
}

/// A frame of `depth`-bit stereo decoded: compressed, only as this codes
/// it, the bits above those shifted off coded as 16-bit samples are.
#[cfg(any(test, feature = "receiver"))]
fn decode_in(frame: &[u8], depth: u32) -> Option<Vec<i32>> {
    let mut reader = Reader {
        bytes: frame,
        at: 0,
    };
    if reader.get(3)? != PAIR {
        return None;
    }
    reader.get(4)?;
    if reader.get(12)? != 0 {
        return None;
    }
    let partial = reader.get(1)? == 1;
    let shifted = reader.get(2)? * 8;
    let escaped = reader.get(1)? == 1;
    // Sent as they are, nothing is shifted off, whatever it says, as
    // Apple's decoder takes it.
    let shift = if escaped { 0 } else { shifted };
    if !escaped && depth.checked_sub(shift) != Some(BIT_DEPTH) {
        return None;
    }
    let frames = match partial {
        true => usize::try_from(reader.get(32)?).ok()?,
        false => FRAMES,
    };
    if frames > FRAMES {
        return None;
    }
    let sign = |value: u32, bits: u32| ((value << (32 - bits)) as i32) >> (32 - bits);
    let mut low = Vec::new();
    let (u, v, mix_bits, weight) = if escaped {
        let mut u = Vec::with_capacity(frames);
        let mut v = Vec::with_capacity(frames);
        for _ in 0..frames {
            u.push(sign(reader.get(depth)?, depth));
            v.push(sign(reader.get(depth)?, depth));
        }
        (u, v, 0, 0)
    } else {
        let mix_bits = reader.get(8)?;
        let weight = i32::from(reader.get(8)? as u8 as i8);
        if mix_bits > 31 {
            return None;
        }
        let mut filters = Vec::new();
        for _ in 0..2 {
            let mode = reader.get(4)?;
            let den_shift = reader.get(4)?;
            let factor = reader.get(3)?;
            let order = reader.get(5)? as usize;
            if mode != 0 || den_shift == 0 {
                return None;
            }
            let coefficients = (0..order)
                .map(|_| Some(reader.get(16)? as u16 as i16))
                .collect::<Option<Vec<_>>>()?;
            filters.push((den_shift, factor, coefficients));
        }
        if shift > 0 {
            for _ in 0..frames * 2 {
                low.push(reader.get(shift)? as i32);
            }
        }
        let mut channels = Vec::new();
        for (den_shift, factor, mut coefficients) in filters {
            let residuals = uncode(&mut reader, frames, HISTORY_MULTIPLIER * factor / 4)?;
            channels.push(unpredicted(&residuals, &mut coefficients, den_shift));
        }
        let v = channels.pop()?;
        let u = channels.pop()?;
        (u, v, mix_bits, weight)
    };
    if reader.get(3)? != END {
        return None;
    }
    let range = -(1 << (depth - 1))..1 << (depth - 1);
    let mut samples = Vec::with_capacity(frames * 2);
    for (at, (u, v)) in u.into_iter().zip(v).enumerate() {
        let (left, right) = if weight == 0 {
            (u, v)
        } else {
            let left = u
                .wrapping_add(v)
                .wrapping_sub(weight.wrapping_mul(v) >> mix_bits);
            (left, left.wrapping_sub(v))
        };
        for (channel, sample) in [left, right].into_iter().enumerate() {
            let sample = match low.get(2 * at + channel) {
                Some(&low) => sample.checked_mul(1 << shift)? | low,
                None => sample,
            };
            samples.push(Some(sample).filter(|sample| range.contains(sample))?);
        }
    }
    Some(samples)
}

/// A channel back from what its filter missed, the filter adapting as the
/// encoder's did.
#[cfg(any(test, feature = "receiver"))]
fn unpredicted(residuals: &[i32], coefficients: &mut [i16], den_shift: u32) -> Vec<i32> {
    let order = coefficients.len();
    let mut out = Vec::with_capacity(residuals.len());
    let Some(&first) = residuals.first() else {
        return out;
    };
    out.push(first);
    for at in 1..residuals.len().min(order + 1) {
        out.push(fit(residuals[at].wrapping_add(out[at - 1])));
    }
    for at in order + 1..residuals.len() {
        let top = out[at - order - 1];
        let sum = weighed(coefficients, &out, top);
        // FFmpeg rounds in 64 bits.
        let predicted = ((i64::from(sum) + (1 << (den_shift - 1))) >> den_shift) as i32;
        out.push(fit(residuals[at].wrapping_add(top).wrapping_add(predicted)));
        adapt(coefficients, &out[..at], top, residuals[at], den_shift);
    }
    out
}

/// A channel's residuals back from their codes.
#[cfg(any(test, feature = "receiver"))]
fn uncode(reader: &mut Reader, frames: usize, multiplier: u32) -> Option<Vec<i32>> {
    let mut residuals = Vec::with_capacity(frames);
    let mut history = INITIAL_HISTORY;
    let mut after_run = 0;
    while residuals.len() < frames {
        let value = reader.code(parameter(history), CHANNEL_BITS)?;
        let folded = value.wrapping_add(after_run);
        let magnitude = (folded.wrapping_add(1) >> 1) as i32;
        residuals.push(if folded & 1 == 1 {
            -magnitude
        } else {
            magnitude
        });
        history = multiplier
            .wrapping_mul(folded)
            .wrapping_add(history)
            .wrapping_sub(multiplier.wrapping_mul(history) >> 9);
        if value > LONGEST_RUN {
            history = LONGEST_RUN;
        }
        after_run = 0;
        if history << 2 < 512 && residuals.len() < frames {
            let run = reader.code(run_parameter(history), 16)? as usize;
            if run > frames - residuals.len() {
                return None;
            }
            residuals.resize(residuals.len() + run, 0);
            after_run = u32::from(run < LONGEST_RUN as usize);
            history = 0;
        }
    }
    Some(residuals)
}

/// Bits read, the first in each byte's highest.
#[cfg(any(test, feature = "receiver"))]
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

#[cfg(any(test, feature = "receiver"))]
impl Reader<'_> {
    fn get(&mut self, count: u32) -> Option<u32> {
        let value = self.peek(count)?;
        self.at += count as usize;
        Some(value)
    }

    /// The next `count` bits, none past the end.
    fn peek(&self, count: u32) -> Option<u32> {
        if self.at + count as usize > self.bytes.len() * 8 {
            return None;
        }
        Some((0..count as usize).fold(0, |value, bit| {
            let at = self.at + bit;
            value << 1 | u32::from(self.bytes[at / 8] >> (7 - at % 8) & 1)
        }))
    }

    /// A value in the Golomb code by `parameter`, as `put_code` wrote it.
    fn code(&mut self, parameter: u32, whole_bits: u32) -> Option<u32> {
        let mut quotient = 0;
        while quotient <= MAX_ONES && self.get(1)? == 1 {
            quotient += 1;
        }
        if quotient > MAX_ONES {
            return self.get(whole_bits);
        }
        let divisor = (1u32 << parameter) - 1;
        let mut value = quotient * divisor;
        if parameter != 1 {
            // What follows may be the remainder, or one bit short of it.
            let extra = self
                .peek(parameter)
                .or_else(|| self.peek(parameter - 1).map(|short| short << 1))?;
            if extra > 1 {
                value += extra - 1;
                self.at += parameter as usize;
            } else {
                self.at += parameter as usize - 1;
            }
        }
        Some(value)
    }
}

#[cfg(test)]
#[path = "tests/alac_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/alac_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/alac.rs"]
mod tests;
