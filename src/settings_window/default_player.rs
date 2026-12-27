//! The state of the Default Player pane.
//!
//! It contains each file format with the app that opens it, and the formats
//! that the user selected for Plays. It also asks the system to change the
//! default app, and keeps the result.

use std::collections::BTreeSet;

use file_types::{Format, Kind};

use crate::app::default_player::{Made, Opener, Openers};
use ui::sentence::capitalized;

/// The state of the pane, which the Settings window keeps.
#[derive(Default)]
pub struct State {
    /// Each format with the app that opens it, or `None` if this was not read
    /// yet. The app reads it again each time the pane opens, and after each
    /// change of the default app.
    pub openers: Option<Openers>,
    reading: bool,
    /// The formats picked for Plays, by extension.
    picked: BTreeSet<&'static str>,
    /// Whether a request to the system runs now.
    pub asking: bool,
    /// What asking came to last.
    made: Option<String>,
}

impl State {
    /// Marks the formats as being read. Returns `true` if the caller must read
    /// them, and `false` if they are known or another read runs.
    pub fn start_reading(&mut self) -> bool {
        let read = self.openers.is_none() && !self.reading;
        self.reading |= read;
        read
    }

    /// Stores the formats with the apps that open them.
    pub fn read(&mut self, openers: Openers) {
        self.openers = Some(openers);
        self.reading = false;
    }

    /// Returns the text under the button. It contains the reason why Plays
    /// cannot be the default player (`cant`), the result of the last request,
    /// or an instruction.
    pub fn hint(&self, cant: Option<&str>) -> String {
        let mac = cfg!(target_os = "macos");
        match (cant, self.asking, &self.made) {
            (Some(cant), _, _) => capitalized(cant),
            (None, true, _) if mac => {
                "macOS asks about each format: Use to have Plays open it, Keep for the app it has"
                    .to_owned()
            }
            (None, true, _) => "Setting…".to_owned(),
            (None, false, Some(made)) => made.clone(),
            (None, false, None) if mac => {
                "macOS asks you to confirm each format picked below".to_owned()
            }
            (None, false, None) => "Pick formats below".to_owned(),
        }
    }

    /// Returns the title of the button, with the number of selected formats.
    pub fn label(&self) -> String {
        match self.picked.len() {
            0 | 1 => "Use Plays".to_owned(),
            count => format!("Use Plays for {count}"),
        }
    }

    /// Returns `true` if the user can press the button. This needs at least
    /// one selected format, and no obstacle.
    pub fn can_ask(&self, cant: bool) -> bool {
        !self.picked.is_empty() && !cant && !self.asking
    }

    /// Returns `true` if the user cannot select formats now, because Plays
    /// cannot be the default player (`cant`) or a request runs.
    pub fn locked(&self, cant: bool) -> bool {
        cant || self.asking
    }

    /// Returns the extensions of the formats that another app opens.
    pub fn others(openers: &[&Opener]) -> Vec<&'static str> {
        openers
            .iter()
            .filter(|opener| !opener.plays)
            .map(|opener| opener.format.extension())
            .collect()
    }

    /// Returns `true` if all formats in `others` are selected. This is also
    /// the result for an empty list.
    pub fn all_picked(&self, others: &[&'static str]) -> bool {
        others
            .iter()
            .all(|extension| self.picked.contains(extension))
    }

    /// Selects the formats with these `extensions`, or removes them from the
    /// selection.
    pub fn pick(&mut self, extensions: &[&'static str], on: bool) {
        for extension in extensions {
            if on {
                self.picked.insert(extension);
            } else {
                self.picked.remove(extension);
            }
        }
    }

    /// Returns `true` if Plays opens the format already, or if the user
    /// selected it.
    pub fn is_on(&self, opener: &Opener) -> bool {
        opener.plays || self.picked.contains(opener.format.extension())
    }

    /// Returns the formats of this `kind`, in their order.
    pub fn of_kind(openers: &[Opener], kind: Kind) -> Vec<&Opener> {
        openers
            .iter()
            .filter(|opener| opener.format.kind == kind)
            .collect()
    }

    /// Starts a request to make Plays the default app for the selected
    /// formats, and returns these formats.
    ///
    /// Returns `None` if no format is selected, or if another request runs.
    pub fn ask(&mut self) -> Option<Vec<&'static Format>> {
        let Some(Ok(openers)) = &self.openers else {
            return None;
        };
        let formats: Vec<&'static Format> = openers
            .iter()
            .map(|opener| opener.format)
            .filter(|format| self.picked.contains(format.extension()))
            .collect();
        if formats.is_empty() || self.asking {
            return None;
        }
        self.asking = true;
        self.made = None;
        Some(formats)
    }

    /// Stores the result of the request, clears the selection, and marks the
    /// formats to be read again.
    pub fn asked(&mut self, made: &Made) {
        self.asking = false;
        self.made = Some(made.summary());
        self.picked.clear();
        self.openers = None;
    }

    /// Clears the selection when the user opens another pane. The formats are
    /// read again the next time.
    pub fn leave(&mut self) {
        self.openers = None;
        self.picked.clear();
        self.made = None;
    }
}

#[cfg(test)]
#[path = "tests/default_player.rs"]
mod tests;
