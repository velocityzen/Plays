//! Other systems' colors aren't read.

use crate::ui::theme::Palette;

/// None: the theme's own colors are used.
pub fn palette(_: bool) -> Option<Palette> {
    None
}
