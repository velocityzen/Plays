//! The errors of commands, and the exit status of the command line for each.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The reason that a command did not run or did not succeed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum Error {
    /// No command has this id, or this system does not support it.
    NoSuchCommand { command: String },
    /// The command does not accept these arguments, or does not act on the
    /// kind of target that was named.
    BadArgs { command: String, message: String },
    /// Nothing has this name. `what` is the kind of thing, such as a window, a
    /// block or a device.
    NotFound { what: String, name: String },
    /// More than one thing has this name. `matches` holds their ids.
    Ambiguous {
        what: String,
        name: String,
        matches: Vec<String>,
    },
    /// The command ran, but failed.
    Failed { message: String },
    /// Plays refuses commands from this source. This happens for the command
    /// line while Settings has control from there off.
    NotAllowed { message: String },
}

impl Error {
    /// Creates an [`Error::BadArgs`].
    pub fn bad_args(command: &str, message: impl Into<String>) -> Self {
        Self::BadArgs {
            command: command.to_owned(),
            message: message.into(),
        }
    }

    /// Creates an [`Error::NotFound`].
    pub fn not_found(what: &str, name: impl Into<String>) -> Self {
        Self::NotFound {
            what: what.to_owned(),
            name: name.into(),
        }
    }

    /// Creates an [`Error::Failed`].
    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed {
            message: message.into(),
        }
    }

    /// Creates the error for a client of the socket while control from the
    /// command line is off in Settings.
    pub fn command_line_off() -> Self {
        Self::NotAllowed {
            message: "control from the command line is off: turn it on in Settings → \
                      Command Line"
                .to_owned(),
        }
    }

    /// Creates the error for AppleScript and Shortcuts while control from the
    /// command line is off in Settings, which allows them too.
    #[cfg(target_os = "macos")]
    pub fn control_off() -> Self {
        Self::NotAllowed {
            message: "control from other apps is off: turn on “Allow control from the command \
                      line” in Settings → Command Line"
                .to_owned(),
        }
    }

    /// Returns the exit status of the command line for this error.
    ///
    /// - 1: there is no such command, or the command failed.
    /// - 2: the arguments are wrong.
    /// - 3: the target was not found, or its name is ambiguous.
    /// - 5: control from the command line is off.
    pub fn exit_status(&self) -> u8 {
        match self {
            Self::NoSuchCommand { .. } | Self::Failed { .. } => 1,
            Self::BadArgs { .. } => 2,
            Self::NotFound { .. } | Self::Ambiguous { .. } => 3,
            Self::NotAllowed { .. } => 5,
        }
    }

    /// Returns `true` if this is [`Error::NotFound`].
    ///
    /// This is normal for a key that the user presses in an empty window,
    /// where the command has no block to act on. It needs no warning.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound { .. })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchCommand { command } => write!(f, "no command {command}"),
            Self::BadArgs { command, message } => write!(f, "{command}: {message}"),
            Self::NotFound { what, name } => write!(f, "no {what} {name}"),
            Self::Ambiguous {
                what,
                name,
                matches,
            } => write!(f, "{name} could be the {what} {}", matches.join(" or ")),
            Self::Failed { message } | Self::NotAllowed { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
#[path = "tests/error.rs"]
mod tests;
