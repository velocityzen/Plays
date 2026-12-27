//! Shows the command palette, or the list of the command Go to…, over a
//! window.
//!
//! The [`PlayerWindow`] asks for the palette, and the view of the window shows
//! it (`sheets_view`). When the user selects an entry, the palette closes and
//! the view runs the command.

use gpui::Context;

use crate::palette::Listing;
use crate::player_window::{Ask, PlayerWindow, PlayerWindowEvent};

impl PlayerWindow {
    /// Shows the palette over the window with the entries of `listing`.
    ///
    /// The selected command applies to this window. If the palette already
    /// shows the same kind of list, it gets the focus instead.
    pub fn show_palette(&mut self, listing: Listing, cx: &mut Context<Self>) {
        cx.emit(PlayerWindowEvent::Ask(Ask::Palette(listing)));
    }
}
