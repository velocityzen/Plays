//! The definitions of the events: the type, the listeners that hear it, the
//! payload and the causes.
//!
//! The command reference is made from them. The events of each namespace are
//! defined beside its commands, in [`commands`].

use crate::api::commands;

/// The definition of an event that Plays sends.
pub struct EventKind {
    /// The `type` of the event, such as `block.audio.volume_changed`.
    pub name: &'static str,
    /// A sentence that says what changed.
    pub description: &'static str,
    pub heard: Heard,
    /// The fields of the payload, without the ids that [`Heard::ids`] returns.
    pub fields: &'static [EventField],
    /// The causes of the event other than commands, such as a file that plays
    /// to its end.
    ///
    /// The commands that cause it are not listed here, because each command
    /// names its events ([`Spec::tells`](crate::api::Spec)).
    pub causes: &'static [&'static str],
    /// A function that returns `true` if this system can send the event. If it
    /// returns `false`, the event does not exist, and neither do its commands.
    pub available: fn() -> bool,
}

/// The listeners that hear an event. This also decides which ids the payload
/// starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The listeners of the app. The payload has no window id.
    App,
    /// The listeners of the app, and those of the window that the payload
    /// names.
    AppAndWindow,
    /// The listeners of the window that the payload names.
    Window,
    /// The listeners of the window that holds the block. The payload names
    /// both.
    Block,
    /// Every listener, whatever its scope.
    Everyone,
}

impl Heard {
    /// Returns the names of the id and title fields that the payload starts
    /// with.
    pub fn ids(self) -> &'static [&'static str] {
        match self {
            Self::App | Self::Everyone => &[],
            Self::AppAndWindow | Self::Window => &["window_id", "window_title"],
            Self::Block => &["window_id", "window_title", "block_id", "block_title"],
        }
    }
}

/// A field in the payload of an event.
pub struct EventField {
    pub name: &'static str,
    /// A sentence that says what the field holds, and which values it can
    /// have.
    pub description: &'static str,
    /// Whether the field can be absent. Any field can be null, so this is only
    /// for a field that is sometimes left out.
    pub optional: bool,
}

impl EventField {
    /// Creates a field that the payload always has.
    pub const fn new(name: &'static str, description: &'static str) -> Self {
        Self {
            name,
            description,
            optional: false,
        }
    }

    /// Creates a field that can be absent.
    pub const fn optional(name: &'static str, description: &'static str) -> Self {
        Self {
            name,
            description,
            optional: true,
        }
    }
}

impl EventKind {
    const fn new(
        name: &'static str,
        description: &'static str,
        heard: Heard,
        fields: &'static [EventField],
    ) -> Self {
        Self {
            name,
            description,
            heard,
            fields,
            causes: &[],
            available: || true,
        }
    }

    /// Creates an event of the app.
    pub const fn app(
        name: &'static str,
        description: &'static str,
        fields: &'static [EventField],
    ) -> Self {
        Self::new(name, description, Heard::App, fields)
    }

    /// Creates an event of a window that the listeners of the app hear too.
    pub const fn of_window(
        name: &'static str,
        description: &'static str,
        fields: &'static [EventField],
    ) -> Self {
        Self::new(name, description, Heard::AppAndWindow, fields)
    }

    /// Creates an event of a window.
    pub const fn window(
        name: &'static str,
        description: &'static str,
        fields: &'static [EventField],
    ) -> Self {
        Self::new(name, description, Heard::Window, fields)
    }

    /// Creates an event of a block.
    pub const fn block(
        name: &'static str,
        description: &'static str,
        fields: &'static [EventField],
    ) -> Self {
        Self::new(name, description, Heard::Block, fields)
    }

    /// Creates an event that every listener hears.
    pub const fn to_everyone(
        name: &'static str,
        description: &'static str,
        fields: &'static [EventField],
    ) -> Self {
        Self::new(name, description, Heard::Everyone, fields)
    }

    /// Sets the causes of the event other than commands.
    pub const fn causes(mut self, causes: &'static [&'static str]) -> Self {
        self.causes = causes;
        self
    }

    /// Defines the event only if `available` returns `true` on this system.
    pub const fn only_if(mut self, available: fn() -> bool) -> Self {
        self.available = available;
        self
    }
}

/// Returns every event that this system can send, with its namespace, in the
/// order of the commands.
pub fn all() -> impl Iterator<Item = (&'static str, &'static EventKind)> {
    commands::EVENTS
        .iter()
        .flat_map(|&(namespace, kinds)| kinds.iter().map(move |kind| (namespace, kind)))
        .filter(|(_, kind)| (kind.available)())
}

/// Returns the event with the type `name`.
#[cfg(test)]
pub fn find(name: &str) -> Option<&'static EventKind> {
    all().map(|(_, kind)| kind).find(|kind| kind.name == name)
}

/// Checks that `event` matches its definition: the listeners and the payload.
///
/// In tests, each event is checked as it is sent.
///
/// # Panics
///
/// Panics if the event does not match.
#[cfg(test)]
pub fn check(event: &super::Event) {
    if let Err(why) = fits(event) {
        panic!(
            "{} isn't told as the events reference says: {why}",
            event.kind
        );
    }
}

#[cfg(test)]
fn fits(event: &super::Event) -> Result<(), String> {
    let kind = find(event.kind).ok_or("it isn't in it")?;
    let payload = event
        .payload
        .as_object()
        .ok_or("its payload isn't an object")?;
    let ids = kind.heard.ids();
    let names: Vec<&str> = ids
        .iter()
        .copied()
        .chain(kind.fields.iter().map(|field| field.name))
        .collect();
    if let Some(key) = payload.keys().find(|key| !names.contains(&key.as_str())) {
        return Err(format!("its payload has {key}"));
    }
    let needed = ids.iter().copied().chain(
        kind.fields
            .iter()
            .filter(|field| !field.optional)
            .map(|field| field.name),
    );
    if let Some(name) = needed.into_iter().find(|name| !payload.contains_key(*name)) {
        return Err(format!("its payload has no {name}"));
    }
    let reach = &event.reach;
    // The window it names, which hears it first.
    let window = payload.get("window_id").and_then(|id| id.as_str());
    let first = reach.windows.first().map(ToString::to_string);
    let heard = match kind.heard {
        Heard::App => reach.app && reach.windows.is_empty() && !reach.everyone,
        Heard::AppAndWindow => reach.app && !reach.everyone && first.as_deref() == window,
        Heard::Window | Heard::Block => {
            !reach.app && !reach.everyone && first.is_some() && first.as_deref() == window
        }
        Heard::Everyone => reach.everyone,
    };
    if heard {
        Ok(())
    } else {
        Err(format!("it's heard by {reach:?}"))
    }
}

#[cfg(test)]
#[path = "tests/kinds.rs"]
mod tests;
