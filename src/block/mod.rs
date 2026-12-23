//! A player's block. `Block` is what it plays and how: its file or stream,
//! here or on the device it casts to, its playlist, the tracks picked, its
//! picture's adjustments, its delays, Skip and its notes. `BlockView`
//! draws a block: the picture (or cover art) and subtitles, and over them
//! its header (`BlockHeaderView`), its controls (`BlockControlsView`), and
//! notes on what shortcuts did. The API, the menus and the palette reach a
//! block through its `Block`; only its window draws it.

mod add_urls_view;
mod around;
#[allow(clippy::module_inception)]
mod block;
mod block_view;
mod cast_view;
mod console_view;
mod console_window_view;
mod content_view;
mod controls_view;
mod cover_background;
mod drag_view;
mod graveyard;
mod header_view;
mod osd_view;
mod overlays;
mod pip;
mod playlist;
mod playlist_selection;
mod playlist_window_view;
mod routing;
mod seek_picture;
mod side;
mod skip_view;
mod sound;
mod swipe_view;
mod time_view;
mod tracks;
mod tracks_view;
mod visualizer;

pub(crate) use add_urls_view::urls;
pub use around::Folders;
pub use block::playback::Direction;
pub use block::received::PlayedAs;
pub use block::screenshot;
pub use block::{Block, BlockEvent};
use block::{cast, console, console_window, osd, playlist_editing, playlist_window, skip};
pub use block_view::{BlockLayout, BlockView, BlockViewEvent};
#[cfg(test)]
pub(crate) use cast::CAST_POLL;
pub(crate) use cast::CastTypesetter;
pub use cast::cast_to;
#[cfg(test)]
pub(crate) use cast::{pair_and_cast, trust_and_cast};
pub use console_window::turn_console_window;
pub use drag_view::{DraggedBlock, move_window_once_dragged};
pub use graveyard::Graveyard;
pub use osd_view::update_note;
pub use playlist_editing::PlaylistRow;
pub use playlist_window::{ask_for_playlist_urls, turn_playlist_window};

/// The keys of the playlist window and its sheet.
pub fn bind_keys(cx: &mut gpui::App) {
    add_urls_view::bind_keys(cx);
    playlist_window_view::bind_keys(cx);
}
