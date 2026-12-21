//! A test's reads of the Wayland covers: the outputs gpui has, and each
//! cover's screen and size.

use std::sync::mpsc;

use gpui::{Bounds, Pixels};

use super::{Covers, Size, Wayland};

impl Covers {
    /// Wait for the connection being made, as the tests' first look does:
    /// for the compositor's answer, however long it takes.
    fn connected(&mut self) -> Option<&mut Wayland> {
        if self.wayland.is_none() {
            self.connect();
        }
        if let Some(answer) = self.connecting.as_ref().and_then(|c| c.recv().ok()) {
            let (made, answered) = mpsc::sync_channel(1);
            made.send(answer).ok();
            self.connecting = Some(answered);
        }
        self.wayland()
    }

    /// The outputs, each a screen, as gpui has them.
    pub fn outputs(&mut self) -> Option<Vec<Bounds<Pixels>>> {
        let state = &self.connected()?.state;
        Some(
            state
                .outputs
                .iter()
                .filter_map(|output| output.bounds)
                .collect(),
        )
    }

    /// Each cover's screen and the size the compositor gave it, once
    /// it has answered everything asked.
    pub fn covered(&mut self) -> Option<Vec<(u32, Option<Size>)>> {
        let wayland = self.connected()?;
        wayland.queue.roundtrip(&mut wayland.state).ok()?;
        let covers = &wayland.state.covers;
        Some(
            covers
                .iter()
                .map(|cover| (cover.screen.screen, cover.size))
                .collect(),
        )
    }
}
