//! Plays as the default player of the system.
//!
//! This module reads which app opens the files of each format. It also sets
//! Plays for the formats that the user picked in Settings → Default Player.
//! From macOS 26.4, macOS asks the user to confirm each change. The user
//! therefore picks single formats instead of setting all of them. On Linux,
//! `xdg-mime` changes the default without a question.
//!
//! On macOS, the Quick Look previews of sounds follow the default player.

#[cfg(target_os = "macos")]
#[path = "mod+macos.rs"]
mod macos;
#[cfg(any(target_os = "macos", test))]
mod previews;
#[cfg(any(target_os = "linux", test))]
mod xdg;
#[cfg(target_os = "macos")]
use macos::OWN;
#[cfg(target_os = "linux")]
use xdg::linux::OWN;

use file_types::Format;
use gpui::{App, Global, Task};

/// A format that Plays can open, and the app that opens its files now.
#[derive(Clone, Debug, PartialEq)]
pub struct Opener {
    pub format: &'static Format,
    /// The name of the app, or `None` if no app opens the format.
    pub app: Option<String>,
    /// Whether Plays opens every file type of the format.
    pub plays: bool,
}

impl Opener {
    /// Returns a text for Settings that says which app opens the files, such
    /// as "VLC opens them".
    pub fn description(&self) -> String {
        match (&self.app, self.plays) {
            (_, true) => "Plays opens them".to_owned(),
            (Some(app), false) => format!("{app} opens them"),
            (None, false) => "No app opens them".to_owned(),
        }
    }
}

/// The formats that Plays can open on this system with their current apps, or
/// the reason that they cannot be read.
pub type Openers = Result<Vec<Opener>, String>;

/// The result of a request to make Plays the default player for some formats.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Made {
    /// The formats that Plays opens now.
    pub set: Vec<&'static Format>,
    /// The formats that Plays still does not open, each with the reason.
    pub not_set: Vec<(&'static Format, String)>,
}

impl Made {
    /// Returns a text for Settings that describes the result.
    ///
    /// It says how many of the picked formats Plays opens now. It then lists
    /// each other format with the reason. The file extension is included,
    /// because two formats can have the same name.
    pub fn summary(&self) -> String {
        let (set, picked) = (self.set.len(), self.set.len() + self.not_set.len());
        let mut said = Vec::new();
        match set {
            0 => {}
            1 if picked == 1 => said.push("Plays opens the format picked now.".to_owned()),
            set if set == picked => {
                said.push(format!("Plays opens the {picked} formats picked now."));
            }
            set => said.push(format!(
                "Plays opens {set} of the {picked} formats picked now."
            )),
        }
        for (format, why) in &self.not_set {
            said.push(format!(
                "Not {} (.{}): {why}.",
                format.name,
                format.extension()
            ));
        }
        said.join(" ")
    }
}

/// The functions that read and set the default player: those of the system, or
/// replacements in a test.
#[derive(Clone, Copy)]
pub struct System {
    /// Returns the reason that Plays cannot be the default player here, or
    /// `None` if it can.
    pub unavailable_reason: fn() -> Option<String>,
    /// Reads the formats that Plays can open on this system, with their
    /// current apps.
    pub read: fn(&mut App) -> Task<Openers>,
    /// Makes Plays the default player for some formats, as far as the system
    /// allows it. On macOS, the user can refuse.
    pub make: fn(Vec<&'static Format>, &mut App) -> Task<Made>,
    /// Has the other parts of the system follow the default player, in the
    /// background: on macOS the Quick Look previews, and nothing on Linux.
    pub follow: fn(&mut App),
}

impl Global for System {}

impl System {
    /// Returns the functions in use: the global of a test, or else those of
    /// the system.
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or(OWN)
    }
}

#[cfg(test)]
#[path = "../tests/default_player.rs"]
mod tests;
