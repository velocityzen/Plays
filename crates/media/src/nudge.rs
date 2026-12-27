//! A signal that tells windows to look at their players again.
//!
//! A window with no changing content waits for a [`Nudge`] and does not use a
//! timer. A player sends one when it opens, plays, gets a command, steps, or
//! learns more about its file. The application also sends one when a cast
//! starts, or when a window moves to another screen.
//!
//! Each application has its own signal, and gives it to its players.

use std::sync::Arc;

use event_listener::{Event, EventListener};
use gpui::{App, Global};

/// The signal that the players and windows of an application share. Clones
/// send and receive the same signal.
#[derive(Clone, Default)]
pub struct Nudge(Arc<Event>);

impl Global for Nudge {}

impl Nudge {
    /// Returns the signal of the application.
    ///
    /// If the application has not set one, this returns a new signal that no
    /// window waits for. This happens in tests that do not set up an
    /// application.
    pub fn of(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_default()
    }

    /// Reports a change, and wakes every window that waits for one.
    pub fn nudge(&self) {
        self.0.notify(usize::MAX);
    }

    /// Returns a listener for the next signal.
    ///
    /// Create the listener before you check what changed. Then you cannot miss
    /// a signal that arrives during the check.
    pub fn listen(&self) -> EventListener {
        self.0.listen()
    }
}
