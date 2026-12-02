//! What Default Player shows and has picked: each format and the app that
//! opens its files, once read; the formats picked for Plays to open from
//! then on; and asking the system for them, and what it came to.

use std::collections::BTreeSet;

use file_types::{Format, Kind};

use crate::app::default_player::{Made, Opener, Openers};
use crate::ui::sentence::capitalized;

/// What the pane shows and has picked, which the Settings window keeps.
#[derive(Default)]
pub struct State {
    /// Each format and the app that opens it, once read: again each time
    /// the pane shows, and after Plays is made the default.
    pub openers: Option<Openers>,
    reading: bool,
    /// The formats picked for Plays, by extension.
    picked: BTreeSet<&'static str>,
    /// Whether the system is being asked now.
    pub asking: bool,
    /// What asking came to last.
    made: Option<String>,
}

impl State {
    /// Start reading which app opens each format, unless it's read or
    /// being read; whether to.
    pub fn start_reading(&mut self) -> bool {
        let read = self.openers.is_none() && !self.reading;
        self.reading |= read;
        read
    }

    /// Which app opens each format, read.
    pub fn read(&mut self, openers: Openers) {
        self.openers = Some(openers);
        self.reading = false;
    }

    /// What the row that asks says: why Plays can't be the default
    /// player (`cant`), what asking came to, or what to do.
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
                "Pick formats below for Plays to open. macOS asks you to confirm each one."
                    .to_owned()
            }
            (None, false, None) => "Pick formats below for Plays to open.".to_owned(),
        }
    }

    /// What the button that asks says: how many formats it asks for.
    pub fn label(&self) -> String {
        match self.picked.len() {
            0 | 1 => "Use Plays".to_owned(),
            count => format!("Use Plays for {count}"),
        }
    }

    /// Whether the button that asks can be pressed: something picked, and
    /// nothing in the way.
    pub fn can_ask(&self, cant: bool) -> bool {
        !self.picked.is_empty() && !cant && !self.asking
    }

    /// Whether the formats can't be picked now: Plays can't be the
    /// default (`cant`), or the system is being asked.
    pub fn locked(&self, cant: bool) -> bool {
        cant || self.asking
    }

    /// The formats of `kind` Plays doesn't open yet, by extension.
    pub fn others(openers: &[&Opener]) -> Vec<&'static str> {
        openers
            .iter()
            .filter(|opener| !opener.plays)
            .map(|opener| opener.format.extension())
            .collect()
    }

    /// Whether every one of `others` is picked: none counts as all.
    pub fn all_picked(&self, others: &[&'static str]) -> bool {
        others
            .iter()
            .all(|extension| self.picked.contains(extension))
    }

    /// Pick the formats `extensions` for Plays, or take them back.
    pub fn pick(&mut self, extensions: &[&'static str], on: bool) {
        for extension in extensions {
            if on {
                self.picked.insert(extension);
            } else {
                self.picked.remove(extension);
            }
        }
    }

    /// Whether `opener`'s format is on: Plays opens it, or it's picked.
    pub fn is_on(&self, opener: &Opener) -> bool {
        opener.plays || self.picked.contains(opener.format.extension())
    }

    /// The openers read of `kind`, in their order.
    pub fn of_kind(openers: &[Opener], kind: Kind) -> Vec<&Opener> {
        openers
            .iter()
            .filter(|opener| opener.format.kind == kind)
            .collect()
    }

    /// Start asking the system for Plays to open the formats picked: the
    /// formats, or `None` with none picked, or while asking already.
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

    /// What asking came to: said, nothing picked, and each format's app
    /// to be read again.
    pub fn asked(&mut self, made: &Made) {
        self.asking = false;
        self.made = Some(made.says());
        self.picked.clear();
        self.openers = None;
    }

    /// Another pane is picked: read again when it shows, nothing picked.
    pub fn leave(&mut self) {
        self.openers = None;
        self.picked.clear();
        self.made = None;
    }
}

#[cfg(test)]
#[path = "tests/default_player.rs"]
mod tests;
