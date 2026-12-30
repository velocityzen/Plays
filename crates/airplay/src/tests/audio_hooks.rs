//! A test's hook into a stream of sound: it waits for what the speaker asks.

use super::*;

impl AudioStream {
    /// Waits till the speaker asked for packets again. The next
    /// [`write`](Self::write) answers it.
    pub(crate) fn wait_till_asked(&self) {
        let Transport::Realtime { control_socket, .. } = &self.transport else {
            panic!("buffered sound isn't sent again");
        };
        control_socket.peek_from(&mut [0; 64]).expect("a request");
    }

    /// How many packets it keeps to send again.
    pub(crate) fn kept(&self) -> usize {
        match &self.transport {
            Transport::Realtime { backlog, .. } => backlog.len(),
            Transport::Buffered { .. } => 0,
        }
    }
}
