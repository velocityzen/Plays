//! The volume of a block on a device that has only one volume.
//!
//! Some protocols have no separate volume for the media, so the volume of the
//! block scales the volume of the device. The volume of the device does not
//! change when the cast starts.

/// How near two levels are the same: half a step of a hundred, as many
/// devices have.
const NEAR: f32 = 0.005;
/// The block's volume at which the device is as loud as it can get. A louder
/// block leaves it there.
const FULL: f32 = 1.0;

/// The volume of a device, 0 to 1, with the block's.
#[derive(Clone, Debug)]
pub(super) struct Loudness {
    /// The device's volume at the block's full one.
    full: f32,
    /// The block's volume, as last set.
    block: f32,
    /// The device's, as last set or heard.
    level: f32,
    /// Those it was at, or was set to, since it was last heard at `level`:
    /// what it says of them comes late, after it was set on from there.
    passed: Vec<f32>,
    muted: bool,
    /// Whether it was told so since it was last heard to be.
    muting: bool,
}

impl Loudness {
    /// A device heard at `level` with the block at `block`.
    pub(super) fn new(level: f32, muted: bool, block: f32) -> Self {
        let block = block.min(FULL);
        Self {
            full: Self::full_at(level, block),
            block,
            level,
            passed: Vec::new(),
            muted,
            muting: false,
        }
    }

    /// The device's volume at the block's full one, where it is at `level`
    /// with the block at `block`.
    fn full_at(level: f32, block: f32) -> f32 {
        if block > 0.01 {
            (level / block).min(1.0)
        } else {
            level
        }
    }

    /// Take where the device says it is: turned there, the block's volume
    /// scales from that on.
    pub(super) fn heard(&mut self, level: f32, muted: bool) {
        let near = |at: f32| (level - at).abs() <= NEAR;
        if near(self.level) {
            self.passed.clear();
        } else if !self.passed.iter().copied().any(near) {
            self.full = Self::full_at(level, self.block);
            self.level = level;
            self.passed.clear();
        }
        if !self.muting || self.muted == muted {
            self.muted = muted;
            self.muting = false;
        }
    }

    /// Set the block's volume to `block`: where the device is to be set,
    /// if elsewhere than it is, where it goes to `rounded` of what it's
    /// told.
    pub(super) fn set(&mut self, block: f32, rounded: impl Fn(f32) -> f32) -> Option<f32> {
        let block = block.min(FULL);
        if (block - self.block).abs() <= f32::EPSILON {
            return None;
        }
        self.block = block;
        let level = rounded((self.full * block).clamp(0.0, 1.0));
        if level == self.level {
            return None;
        }
        self.passed.push(std::mem::replace(&mut self.level, level));
        Some(level)
    }

    /// Mute the block, or not: whether the device is to be told.
    pub(super) fn mute(&mut self, muted: bool) -> bool {
        let told = self.muted != muted;
        self.muted = muted;
        self.muting |= told;
        told
    }
}

#[cfg(test)]
#[path = "tests/loudness.rs"]
mod tests;
