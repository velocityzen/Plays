//! What a test reads of a recording to play behind live.

use super::Recorder;

impl Recorder {
    /// How many times a read has waited for more.
    pub(in crate::media::decoder) fn waits(&self) -> u64 {
        self.shift.kept.lock().waits.get()
    }
}
