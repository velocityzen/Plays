//! The equalizer that a block has beside the one in Settings.

use serde::{Deserialize, Serialize};

use media::{Bands, Equalizer};

/// The equalizer of a block: that of Settings, or one of its own.
///
/// The equalizer in Settings is for all blocks. A block that has one of its
/// own does not use it. [`applied`](Self::applied) says what plays.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BlockEqualizer {
    /// The one in Settings.
    AsInSettings {
        /// The bands that the block had of its own, for when the user turns
        /// its equalizer on again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bands: Option<Bands>,
    },
    /// One of its own.
    On {
        /// The gain of each band.
        bands: Bands,
    },
    /// None, although the one in Settings is on.
    Off {
        /// The bands that the block had of its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bands: Option<Bands>,
    },
}

impl Default for BlockEqualizer {
    fn default() -> Self {
        Self::AsInSettings { bands: None }
    }
}

impl BlockEqualizer {
    /// Creates one that plays as `equalizer`, whatever Settings say.
    pub fn fixed(Equalizer { on, bands }: Equalizer) -> Self {
        if on {
            Self::On { bands }
        } else {
            Self::Off { bands: Some(bands) }
        }
    }

    /// Returns the equalizer that plays, where `settings` is the one in
    /// Settings.
    ///
    /// If it is off, it has the bands that it gets when the user turns it on.
    pub fn applied(self, settings: Equalizer) -> Equalizer {
        let (on, bands) = match self {
            Self::AsInSettings { .. } if settings.on => return settings,
            Self::On { bands } => (true, Some(bands)),
            Self::AsInSettings { bands } | Self::Off { bands } => (false, bands),
        };
        let bands = bands.unwrap_or(settings.bands);
        Equalizer { on, bands }
    }

    /// Returns this equalizer turned on or off, where `settings` is the one in
    /// Settings.
    ///
    /// Turned on, the block has its own bands again. If it never had any, it
    /// has the equalizer in Settings, or its bands if that one is off. Turned
    /// off, the block has no equalizer, also not the one in Settings. If that
    /// one is off too, the block has it once it is on.
    pub fn turned(self, on: bool, settings: Equalizer) -> Self {
        let bands = match self {
            Self::On { bands } => Some(bands),
            Self::AsInSettings { bands } | Self::Off { bands } => bands,
        };
        match (on, bands) {
            (true, Some(bands)) => Self::On { bands },
            (true, None) if settings.on => Self::default(),
            (true, None) => Self::On {
                bands: settings.bands,
            },
            (false, bands) if settings.on => Self::Off { bands },
            (false, bands) => Self::AsInSettings { bands },
        }
    }

    /// Returns the equalizer for a file with this one that plays after a file
    /// with `before` in the same block.
    ///
    /// One that is on wins, that of the new file first. Then one that is off
    /// wins over the one in Settings.
    pub fn or(self, before: Self) -> Self {
        match (self, before) {
            (Self::On { .. }, _) | (Self::Off { .. }, Self::Off { .. }) => self,
            (_, Self::On { .. } | Self::Off { .. }) => before,
            (Self::Off { .. }, _) | (Self::AsInSettings { bands: Some(_) }, _) => self,
            (Self::AsInSettings { bands: None }, _) => before,
        }
    }
}

#[cfg(test)]
#[path = "tests/block_equalizer.rs"]
mod tests;
