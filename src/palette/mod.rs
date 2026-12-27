//! The command palette, a sheet over a player window that lists commands or
//! places.
//!
//! # Commands
//!
//! ⇧⌘P (`window.command_palette`) opens the palette with every command that
//! can run in the window. Without a search, the commands are in groups under
//! headings, and the group Recent (`recents`) is first. A search looks at the
//! titles, groups and keywords of the commands (`search`). The best match is
//! first, and there are no headings.
//!
//! Each row shows the keys of the command and the current state of what it
//! changes, such as a check mark for Loop. The selected row has the accent
//! color, and the pointer also selects a row.
//!
//! - Return runs the selected command. If the command takes arguments, the
//!   palette first asks for them (`asking`).
//! - ⌘Return changes the keys of the selected command (`shortcut_view`).
//! - Escape, or a click outside the sheet, closes the palette.
//!
//! The footer shows the first two actions as buttons.
//!
//! # Places
//!
//! ⌘P (`window.go_to`, "Go to…") opens the same sheet with places (`places`).
//! These are the windows, their blocks, the files in the folder of the focused
//! block, and the recent files. Return runs the command of the selected place.
//!
//! # Structure
//!
//! `commands`, `places`, `asking` and `Palette` hold the content and the
//! state, without any drawing. They read the app through the trait `Lookup`.
//! [`PaletteView`] draws the palette and reports what the user picked.

mod asking;
mod commands;
mod lookup;
#[allow(clippy::module_inception)]
mod palette;
mod palette_view;
mod places;
pub(crate) mod search;
mod shortcut_view;

use serde_json::Value;

use crate::api::{Invocation, Source, Target};

pub use commands::entries;
pub use palette::Listing;
pub use palette_view::{PaletteEvent, PaletteView, bind_keys};
pub use places::places;

/// The id of the command that opens the command palette. The palette does not
/// list this command.
pub const COMMAND: &str = "window.command_palette";

/// The id of the command that opens "Go to…".
pub const GO_TO: &str = "window.go_to";

/// `command` from the palette, with `args`, aimed at `target`.
fn invocation(command: &str, args: Value, target: Target) -> Invocation {
    let mut invocation = Invocation::new(command)
        .with_args(args)
        .from(Source::Palette);
    invocation.target = target;
    invocation
}
