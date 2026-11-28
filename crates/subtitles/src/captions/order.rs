//! Pictures' pairs, read in the order their packets are decoded in, given
//! in the order the pictures show in, as FFmpeg's decoders give frames.

use std::collections::VecDeque;

/// The most of a picture's pairs held: more than a field's at 60 a second
/// (three), or a DVD's GOP's (15).
const MOST: usize = 32;
/// How many pictures' pairs are held where packets don't say when they're
/// decoded: as many as B-frames can come before a picture.
const HELD: usize = 16;

/// Pictures' pairs, each held till those of the pictures showing before it
/// are in.
#[derive(Clone, Debug)]
pub struct Ordered {
    /// In the order they show in.
    held: VecDeque<Held>,
}

/// A picture's pairs, and when it shows.
#[derive(Clone, Copy, Debug)]
struct Held {
    pts: i64,
    /// How many of `pairs`' bytes are its.
    length: u8,
    pairs: [u8; MOST * 3],
}

impl Default for Ordered {
    fn default() -> Self {
        Self {
            held: VecDeque::with_capacity(HELD + 1),
        }
    }
}

impl Ordered {
    /// Hold `pairs`, of a picture that shows at `pts`, from a packet
    /// decoded at `dts` (its `pts` where it has none), then `give` each
    /// picture's pairs, and when it shows, whose turn has come: those
    /// showing by `dts`, as no picture decoded after it shows sooner.
    /// Without a `dts`, a picture's turn comes once more are held than can
    /// show before it.
    pub fn push(
        &mut self,
        (pts, dts): (Option<i64>, Option<i64>),
        pairs: &[u8],
        mut give: impl FnMut(i64, &[u8]),
    ) {
        if let Some(pts) = pts.or(dts)
            && !pairs.is_empty()
        {
            let length = pairs.len().min(MOST * 3) / 3 * 3;
            let mut held = Held {
                pts,
                length: length as u8,
                pairs: [0; MOST * 3],
            };
            held.pairs[..length].copy_from_slice(&pairs[..length]);
            let at = self.held.partition_point(|other| other.pts <= pts);
            self.held.insert(at, held);
        }
        while self.due(dts)
            && let Some(held) = self.held.pop_front()
        {
            give(held.pts, &held.pairs[..usize::from(held.length)]);
        }
    }

    /// Whether the first picture's turn has come, a packet decoded at
    /// `dts` read.
    fn due(&self, dts: Option<i64>) -> bool {
        match dts {
            Some(dts) => self.held.front().is_some_and(|held| held.pts <= dts),
            None => self.held.len() > HELD,
        }
    }

    /// Give what's held, in order: at the stream's end.
    pub fn finish(&mut self, mut give: impl FnMut(i64, &[u8])) {
        for held in self.held.drain(..) {
            give(held.pts, &held.pairs[..usize::from(held.length)]);
        }
    }

    /// Drop what's held: after a seek.
    pub fn clear(&mut self) {
        self.held.clear();
    }
}

#[cfg(test)]
#[path = "tests/order.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/order_properties.rs"]
mod properties;
