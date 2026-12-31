//! A block, which is one player inside a window.
//!
//! [`Block`] holds what the block plays, and how. This includes the file or
//! stream, the device that it casts to, the playlist, the selected tracks, the
//! picture adjustments, the delays and the notes. To cast means to play on
//! another device, such as a TV or a speaker.
//!
//! [`BlockView`] draws a block: the picture or the cover art, and the
//! subtitles. Over them it draws the header (`BlockHeaderView`), the controls
//! (`BlockControlsView`), and notes about what a shortcut did.
//!
//! The API, the menus and the command palette use a block through its
//! [`Block`]. Only the window of the block draws it.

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
mod cover_colors;
mod cover_turn;
mod drag_view;
mod equalizer_view;
mod equalizer_window_view;
mod graveyard;
mod header_view;
mod osd_view;
mod overlays;
mod pip;
mod playlist;
mod playlist_selection;
mod playlist_tags;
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
mod zoom_view;

pub use around::Folders;
pub use block::ab_loop::{LoopPoint, Refused};
pub use block::clip::HowToSave;
pub use block::playback::Direction;
pub use block::received::PlayedAs;
pub use block::saved::{SavedBlock, Saving};
pub use block::screenshot;
pub use block::zoom::Towards;
pub use block::{Block, BlockEvent};
use block::{
    cast, console, console_window, equalizer_window, osd, playlist_editing, playlist_window, skip,
};
pub use block_view::{BlockLayout, BlockView, BlockViewEvent};
#[cfg(test)]
pub(crate) use cast::CAST_POLL;
pub(crate) use cast::CastTypesetter;
pub use cast::cast_to;
#[cfg(test)]
pub(crate) use cast::{pair_and_cast, trust_and_cast};
pub use console_window::turn_console_window;
pub use drag_view::{DraggedBlock, move_window_once_dragged};
pub use equalizer_view::{Edits, EqualizerView};
pub use equalizer_window::turn_equalizer_window;
pub use graveyard::Graveyard;
pub use osd_view::update_note;
pub use playlist_editing::PlaylistRow;
pub use playlist_window::{ask_for_playlist_urls, turn_playlist_window};

/// Binds the keys of the playlist window.
pub fn bind_keys(cx: &mut gpui::App) {
    playlist_window_view::bind_keys(cx);
}
