//! The shortcuts on the Shortcuts pane, as the settings file has them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The keys of the commands whose keys were changed, by the command's id:
/// what each command's are then is `hotkeys::Hotkeys`' to say, which knows
/// the commands and the keys they start out with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChangedKeys(pub BTreeMap<String, Vec<String>>);
