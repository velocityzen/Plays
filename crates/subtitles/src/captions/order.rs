//! Puts captions in the order in which their pictures show.
//!
//! A video stores its pictures in decoding order, which can differ from the
//! order in which they show.

use std::collections::VecDeque;

/// The most of a picture's pairs held: more than a field's at 60 a second
/// (three), or a DVD's GOP's (15).
const MAX_PAIRS: usize = 32;
/// How many pictures' pairs are held where packets don't say when they're
/// decoded: as many as B-frames can come before a picture.
const HELD: usize = 16;

/// A queue that puts the captions of pictures in display order.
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
    pairs: [u8; MAX_PAIRS * 3],
}

impl Default for Ordered {
    fn default() -> Self {
        Self {
            held: VecDeque::with_capacity(HELD + 1),
        }
    }
}

impl Ordered {
    /// Adds the captions of one packet, and gives the captions that are ready.
    ///
    /// `pts` is the time at which the picture shows, and `dts` is the time at
    /// which its packet is decoded. If `pts` is `None`, `dts` replaces it, and
    /// without either of them the captions are dropped. At most 32 triplets
    /// are kept for a picture.
    ///
    /// The function calls `give` with the time and the triplets of each
    /// picture that shows at `dts` or before. Without a `dts`, a picture is
    /// ready when more than 16 pictures wait.
    ///
    /// Call this function also for packets without captions, because their
    /// `dts` can make earlier pictures ready.
    pub fn push(
        &mut self,
        (pts, dts): (Option<i64>, Option<i64>),
        pairs: &[u8],
        mut give: impl FnMut(i64, &[u8]),
    ) {
        if let Some(pts) = pts.or(dts)
            && !pairs.is_empty()
        {
            let length = pairs.len().min(MAX_PAIRS * 3) / 3 * 3;
            let mut held = Held {
                pts,
                length: length as u8,
                pairs: [0; MAX_PAIRS * 3],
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

    /// Gives all captions that still wait, in display order.
    ///
    /// Call it at the end of the stream.
    pub fn finish(&mut self, mut give: impl FnMut(i64, &[u8])) {
        for held in self.held.drain(..) {
            give(held.pts, &held.pairs[..usize::from(held.length)]);
        }
    }

    /// Removes all captions that still wait.
    ///
    /// Call it after a seek.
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
