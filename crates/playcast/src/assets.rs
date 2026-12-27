//! The icons of the PlayCast window, compiled into the program.
//!
//! The chevrons come from Plays. The device menu and the headings of the
//! groups and of the log use them. The icons of the status bar buttons, which
//! show and hide the panels, belong to PlayCast.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

/// The source that gives gpui the compiled-in icons.
pub struct Assets;

const ICONS: &[(&str, &[u8])] = &[
    (
        "icons/chevron-up-down.svg",
        include_bytes!("../../../assets/icons/chevron-up-down.svg"),
    ),
    (
        "icons/chevron-down.svg",
        include_bytes!("../../../assets/icons/chevron-down.svg"),
    ),
    (
        "icons/chevron-right.svg",
        include_bytes!("../../../assets/icons/chevron-right.svg"),
    ),
    (
        "icons/chevron-up.svg",
        include_bytes!("../../../assets/icons/chevron-up.svg"),
    ),
    (
        "icons/panel-left.svg",
        include_bytes!("../assets/icons/panel-left.svg"),
    ),
    (
        "icons/panel-bottom.svg",
        include_bytes!("../assets/icons/panel-bottom.svg"),
    ),
    (
        "icons/panel-right.svg",
        include_bytes!("../assets/icons/panel-right.svg"),
    ),
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect())
    }
}

#[cfg(test)]
#[path = "tests/assets.rs"]
mod tests;
