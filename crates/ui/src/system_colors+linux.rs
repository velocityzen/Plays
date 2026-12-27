//! System colors on other systems than macOS, where they are not available.

use crate::theme::Palette;

/// Returns `None`, so that the theme uses its own colors.
pub fn palette(_: bool) -> Option<Palette> {
    None
}
