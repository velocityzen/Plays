//! Plays: the app told when the displays change: one connected or
//! disconnected, moved or resized (see PLAYS.md).

use std::rc::Rc;

use crate::{App, AppCell, Platform, Subscription};

impl App {
    /// Invokes a handler when the displays change: one is connected
    /// or disconnected, or moves or changes size, as the system says.
    pub fn on_displays_change<F>(&self, mut callback: F) -> Subscription
    where
        F: 'static + FnMut(&mut App),
    {
        let (subscription, activate) = self.displays_observers.insert(
            (),
            Box::new(move |cx| {
                callback(cx);
                true
            }),
        );
        activate();
        subscription
    }
}

/// Have `platform` tell the app's handlers whenever the displays change,
/// in an update of its own.
pub(super) fn hear_displays_change(platform: &dyn Platform, app: &Rc<AppCell>) {
    platform.on_displays_change(Box::new({
        let app = Rc::downgrade(app);
        move || {
            if let Some(app) = app.upgrade() {
                app.borrow_mut().update(|cx| {
                    cx.displays_observers
                        .clone()
                        .retain(&(), move |callback| (callback)(cx));
                });
            }
        }
    }));
}

#[cfg(test)]
#[path = "tests/displays.rs"]
mod tests;
