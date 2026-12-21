//! Where a block's sound goes: an output of its own, picked for it, in
//! place of its window's, and the speakers of the screen its window
//! follows. Only these methods change them: with an output of its own, it
//! plays into that output's mixer, whatever its window's, and it holds
//! that output only while it plays through it, so the output closes once
//! no block or window does.

use std::sync::Arc;

use crate::audio::OutputLease;
use crate::settings::AudioDevice;
use media::Mixer;

pub(in crate::block) struct Routing {
    /// The output it plays through of its own, picked for it, instead of
    /// its window's: the app's, or a screen's speakers. It takes it along
    /// to another window, and lets go of it as it closes.
    own: Option<OutputLease>,
    /// The speakers of the screen its window follows, which it plays
    /// through unless it has an output of its own.
    screen: Option<AudioDevice>,
}

impl Routing {
    /// Into its window's mixer, the screen's speakers not known yet.
    pub(in crate::block) fn new() -> Self {
        Self {
            own: None,
            screen: None,
        }
    }

    /// Play through `own`, an output of its own, from now on, or without
    /// one into `window`'s mixer, letting go of the output it played
    /// through of its own; `screen`, the speakers its window follows, if
    /// any. The mixer it plays into: its own output's, where it has one.
    pub(in crate::block) fn route(
        &mut self,
        window: Option<Arc<Mixer>>,
        own: Option<OutputLease>,
        screen: Option<AudioDevice>,
    ) -> Option<Arc<Mixer>> {
        let mixer = own.as_ref().map(|own| own.mixer().clone()).or(window);
        self.own = own;
        self.screen = screen;
        mixer
    }

    /// The output it plays through of its own, if any.
    pub(in crate::block) fn own(&self) -> Option<&AudioDevice> {
        self.own.as_ref().map(OutputLease::device)
    }

    /// The speakers of the screen its window follows, if they're known.
    pub(in crate::block) fn screen(&self) -> Option<&AudioDevice> {
        self.screen.as_ref()
    }

    /// Let go of the output it plays through of its own, as it closes.
    pub(in crate::block) fn let_go_of_own(&mut self) {
        self.own = None;
    }
}

#[cfg(test)]
#[path = "tests/routing.rs"]
mod tests;
