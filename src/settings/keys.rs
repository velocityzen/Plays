//! The shortcuts on the Shortcuts pane, as the settings file contains them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The keys of the commands that the user changed, by the id of the command.
///
/// [`Hotkeys`](crate::hotkeys::Hotkeys) combines them with the default keys of
/// all commands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChangedKeys(pub BTreeMap<String, Vec<String>>);
