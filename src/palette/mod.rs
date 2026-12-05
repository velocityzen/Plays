//! The command palette: a sheet over a player window listing every
//! command that can run there, which ⇧⌘P (`window.command_palette`)
//! opens. With nothing typed, each group of commands is under its heading,
//! those run from it lately (`recents`) first under Recent; typing finds
//! commands by their titles, groups and keywords (`search`), best first
//! with no headings, each saying its group. A row shows what a command
//! changes as it is (✓ Loop) and its keys. The row picked is in the
//! accent color, and pointing at a row picks it. Return runs the one
//! picked, through the API as from the palette, asking first for the
//! arguments it takes (`asking`), picked from a list or typed. ⌘Return
//! changes its keys, there in the palette (`shortcut_view`). The footer
//! says what both do, and either can be clicked. Escape, or a click
//! outside, closes it.
//!
//! Go to… (⌘P, `window.go_to`) is the same sheet listing places instead
//! (`places`): the windows, their blocks, the files in the front block's
//! folder and those played lately, under a heading for each, found as
//! commands are; Return goes there, running the command each has.
//!
//! What it lists, finds and asks is plain (`commands`, `places`,
//! `asking`, and `Palette`, what it shows and where it is), reading the
//! app through `Lookup`; `PaletteView` draws it and sends what's picked.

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

/// The command that opens it, which it doesn't list.
pub const COMMAND: &str = "window.command_palette";

/// The command that opens Go to….
pub const GO_TO: &str = "window.go_to";

/// `command` from the palette, with `args`, aimed at `target`.
fn invocation(command: &str, args: Value, target: Target) -> Invocation {
    let mut invocation = Invocation::new(command)
        .with_args(args)
        .from(Source::Palette);
    invocation.target = target;
    invocation
}
