//! The icon of the app bundle, which exists only on macOS.

use std::sync::Arc;

use gpui::Image;

/// Always returns `None`, so that the About window draws the icon itself.
pub fn bundle_icon() -> Option<Arc<Image>> {
    None
}
