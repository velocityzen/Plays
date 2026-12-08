//! A player's block. `Block` is what it plays and how: its file or stream,
//! here or on the device it casts to, its playlist, the tracks picked, its
//! picture's adjustments, its delays, Skip and its notes. `BlockView`
//! draws a block: the picture (or cover art) and subtitles, and over them
//! its header (`BlockHeaderView`), its controls (`BlockControlsView`), and
//! notes on what shortcuts did. The API, the menus and the palette reach a
//! block through its `Block`; only its window draws it.

mod adding;
mod adjust;
#[allow(clippy::module_inception)]
mod block;
mod block_view;
mod cast;
mod cast_view;
mod commands;
mod console;
mod console_view;
mod content_view;
mod controls_view;
mod drag_view;
mod failed;
pub mod framing;
mod graveyard;
mod header_view;
mod inspect;
mod osd;
mod osd_view;
mod pip;
mod playback;
mod playlist;
pub mod screenshot;
mod skip;
mod skip_view;
mod sound;
pub mod speed;
mod sync;
mod time_view;
mod tracks;
mod tracks_view;
mod visualizer;

pub use block::Block;
pub use block_view::{BlockLayout, BlockView, BlockViewEvent};
#[cfg(test)]
pub(crate) use cast::CAST_POLL;
pub use cast::cast_to;
#[cfg(test)]
pub(crate) use cast::pair_and_cast;
pub use drag_view::{DraggedBlock, move_window_once_dragged};
pub use graveyard::Graveyard;
pub use osd_view::update_note;
