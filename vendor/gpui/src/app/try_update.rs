//! Plays: an update of the app from code that the system can call at any time
//! (see PLAYS.md).

use anyhow::Context as _;

use crate::{App, AsyncApp, Result};

impl AsyncApp {
    /// Runs `f` in the context of the app, as [`update`](Self::update) does.
    ///
    /// Returns an error if the app is being updated now, where `update`
    /// panics. The system can call into the app in the middle of an update,
    /// for example while a menu is open.
    pub fn try_update<R>(&self, f: impl FnOnce(&mut App) -> R) -> Result<R> {
        let app = self.app.upgrade().context("app was released")?;
        let mut lock = app.try_borrow_mut()?;
        Ok(lock.update(f))
    }
}

#[cfg(test)]
#[path = "tests/try_update.rs"]
mod tests;
