//! The devices that a search finds, and the news about them.

use std::collections::BTreeMap;

use crate::events::News;

/// A device that a search can find.
pub trait Identified {
    /// Returns the id of the device, which no other device of the same search
    /// has. It stays the same if the name or the address changes.
    fn id(&self) -> &str;
}

/// A change in the list of devices that were found.
#[derive(Clone, PartialEq, Debug)]
pub enum Found<D> {
    /// A device appeared.
    Added(D),
    /// The name, the address or the properties of a device changed.
    Changed(D),
    /// A device is gone.
    Removed(D),
}

impl<D> Found<D> {
    /// Returns the device that the news is about.
    pub fn device(&self) -> &D {
        match self {
            Self::Added(device) | Self::Changed(device) | Self::Removed(device) => device,
        }
    }
}

/// Only the last news about a device counts. A device that appeared and left
/// before anyone read it is no news.
impl<D: Identified> News for Found<D> {
    fn is_about_the_same(&self, other: &Self) -> bool {
        self.device().id() == other.device().id()
    }

    fn then(self, newer: Self) -> Option<Self> {
        match (self, newer) {
            (Self::Added(_), Self::Removed(_)) => None,
            (Self::Added(_), Self::Added(device) | Self::Changed(device)) => {
                Some(Self::Added(device))
            }
            (_, Self::Added(device) | Self::Changed(device)) => Some(Self::Changed(device)),
            (_, Self::Removed(device)) => Some(Self::Removed(device)),
        }
    }
}

/// The devices that a search has found.
///
/// A search keeps no list that you can read. Give each [`Found`] that it sends
/// to [`take`](Self::take), and this list is always the current one.
#[derive(Clone, PartialEq, Debug)]
pub struct Devices<D>(BTreeMap<String, D>);

impl<D> Default for Devices<D> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<D: Identified> Devices<D> {
    /// Adds, changes or removes the device that `found` is about.
    pub fn take(&mut self, found: Found<D>) {
        match found {
            Found::Added(device) | Found::Changed(device) => {
                self.0.insert(device.id().to_owned(), device);
            }
            Found::Removed(device) => {
                self.0.remove(device.id());
            }
        }
    }

    /// Returns the device with this `id`, if it is there now.
    pub fn get(&self, id: &str) -> Option<&D> {
        self.0.get(id)
    }

    /// Returns the devices, sorted by id.
    pub fn iter(&self) -> impl Iterator<Item = &D> {
        self.0.values()
    }
}

#[cfg(test)]
#[path = "tests/found_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/found.rs"]
mod tests;
