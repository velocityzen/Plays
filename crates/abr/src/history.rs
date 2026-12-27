//! The switch history rule, which avoids a version that playback had to leave
//! too often.

use std::collections::VecDeque;

/// The number of recent picks that the rule looks at.
///
/// This is `switchHistoryRule.sampleSize` in dash.js.
pub const SAMPLES: usize = 8;
/// The highest accepted ratio between picks that lowered the bitrate and all
/// other picks.
///
/// This is `switchPercentageThreshold` in dash.js.
pub const TOO_MANY: f64 = 0.075;

/// The last picks: the version each was made on, and whether it moved
/// down from it.
#[derive(Clone, Default, Debug)]
pub(crate) struct History(VecDeque<(usize, bool)>);

impl History {
    /// A pick of `to`, made on `from`.
    pub(crate) fn push(&mut self, from: usize, to: usize) {
        self.0.push_back((from, to < from));
        if self.0.len() > SAMPLES {
            self.0.pop_front();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// The version to stay at or below, of `versions`. From the lightest
    /// up, it counts the picks made on each version and those below. At
    /// the first version where those are `SAMPLES` or more, and too many
    /// moved down, it says that version. If picks on it moved down, it
    /// says the one below it.
    pub(crate) fn pick(&self, versions: usize) -> Option<usize> {
        let (mut downs, mut stays) = (0_usize, 0_usize);
        for version in 0..versions {
            let made_on = self.0.iter().filter(|&&(from, _)| from == version);
            let down = made_on.clone().filter(|&&(_, down)| down).count();
            downs += down;
            stays += made_on.count() - down;
            if downs + stays >= SAMPLES && downs as f64 / stays as f64 > TOO_MANY {
                return Some(if version > 0 && down > 0 {
                    version - 1
                } else {
                    version
                });
            }
        }
        None
    }
}

#[cfg(test)]
#[path = "tests/history.rs"]
mod tests;
