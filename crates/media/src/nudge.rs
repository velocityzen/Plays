//! A player changed so that what shows it is to look at it again: it
//! opened, plays, was sent a command or stepped, or learned more of its
//! file; or a cast started, or a window set off for another screen. A
//! window with nothing in it changing by itself waits for a nudge, not for
//! a timer. Each app has its own, which its players are given.

use std::sync::Arc;

use event_listener::{Event, EventListener};
use gpui::{App, Global};

/// What an app's players and windows nudge its windows by.
#[derive(Clone, Default)]
pub struct Nudge(Arc<Event>);

impl Global for Nudge {}

impl Nudge {
    /// The app's: one of its own where it has none, as in tests that set
    /// up no app, which no window waits on.
    pub fn of(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_default()
    }

    /// Say that something changed, waking every window that waits for a
    /// nudge.
    pub fn nudge(&self) {
        self.0.notify(usize::MAX);
    }

    /// The next nudge, to wait for: taken before looking at what changed,
    /// so a nudge meanwhile isn't missed.
    pub fn next(&self) -> EventListener {
        self.0.listen()
    }
}
