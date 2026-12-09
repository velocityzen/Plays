//! The command palette, or Go to…, over the window: asked for by its
//! `PlayerWindow`, held up by what draws it (`sheets_view`), which does
//! what it asks once it closes.

use gpui::Context;

use crate::palette::Listing;
use crate::player_window::{Ask, PlayerWindow, PlayerWindowEvent};

impl PlayerWindow {
    /// Show the palette listing `listing`, what it runs aimed at this
    /// window.
    pub fn show_palette(&mut self, listing: Listing, cx: &mut Context<Self>) {
        cx.emit(PlayerWindowEvent::Ask(Ask::Palette(listing)));
    }
}
