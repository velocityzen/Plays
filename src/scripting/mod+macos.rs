//! Control of Plays from AppleScript and Shortcuts, on macOS.
//!
//! Both run commands through [`api`], as the command line does. The setting
//! `command_line_control` allows it, for all three. Both work only in
//! `Plays.app`, because macOS reads there what a script and a shortcut can do.
//!
//! # AppleScript
//!
//! `resources/macos/Plays.sdef` is the dictionary of Plays: the verbs, the
//! classes and the properties that Script Editor shows.
//!
//! macOS sends each step of a script as an Apple event. Cocoa finds the objects
//! that the event names, and calls the classes of [`applescript`]. They read
//! and set what [`objects`] lists, and [`values`] converts between JSON and the
//! values of AppleScript.
//!
//! # Shortcuts
//!
//! The actions are in Swift, in `intents/`. [`shortcuts`] runs their commands.

#[path = "applescript+macos.rs"]
mod applescript;
#[path = "objects+macos.rs"]
mod objects;
#[path = "shortcuts+macos.rs"]
mod shortcuts;
#[path = "values+macos.rs"]
mod values;

use std::cell::RefCell;

use gpui::{App, AsyncApp};

use crate::api::{self, Error};

thread_local! {
    /// The app, for the calls of macOS, which all come on the main thread.
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
}

pub use shortcuts::{Requests, load as load_actions};

/// Starts to answer scripts, and the `requests` of actions. Call it once, as
/// the app starts.
pub fn start(requests: Requests, cx: &App) {
    APP.set(Some(cx.to_async()));
    applescript::register();
    shortcuts::answer(requests, cx);
}

/// Runs `f` with the app.
///
/// Fails if the app is in the middle of something else. This happens if macOS
/// calls while a menu or a dialog is open that gpui waits for.
fn with_app<T>(f: impl FnOnce(&mut App) -> Result<T, Error>) -> Result<T, Error> {
    APP.with_borrow(Clone::clone)
        .and_then(|app| app.try_update(f).ok())
        .unwrap_or_else(|| Err(Error::failed("Plays is busy: try again")))
}

/// Fails if Settings do not allow control from other programs.
fn check_allowed(cx: &App) -> Result<(), Error> {
    match api::control_allowed(cx) {
        true => Ok(()),
        false => Err(Error::control_off()),
    }
}

#[cfg(test)]
#[path = "tests/mod+macos.rs"]
mod tests;
