//! The position of the Settings window.
//!
//! The window opens where it was last, also after a restart. A screen is
//! recognized by its name, because the system can change its number.

use gpui::{App, Global, Window};

use crate::player_window::Place;

/// The file its place is saved in.
const FILE: &str = "settings-window.json";

/// Where it was last, this launch or one before: where it opens next.
/// Read from its file the first time it's asked for.
struct SettingsPlace(Option<Place>);
impl Global for SettingsPlace {}

/// Where it opens: where it was last, if it has been open before.
pub(super) fn settings_place(cx: &mut App) -> Option<Place> {
    if !cx.has_global::<SettingsPlace>() {
        let saved = Place::load(FILE, cx);
        cx.set_global(SettingsPlace(saved));
    }
    cx.global::<SettingsPlace>().0.clone()
}

/// Note where its `window` is, for it to open there next.
pub(super) fn note_settings_place(window: &Window, cx: &mut App) {
    if let Some(place) = Place::of(window, cx) {
        cx.set_global(SettingsPlace(Some(place.named(cx))));
    }
}

/// Save where it was last, for the next launch: as it closes.
pub(super) fn save_settings_place(cx: &mut App) {
    if let Some(place) = cx
        .try_global::<SettingsPlace>()
        .and_then(|kept| kept.0.clone())
    {
        place.save(FILE, cx);
    }
}

/// Forget where it was this launch, as the next launch starts: it reads
/// its file again.
#[cfg(test)]
pub(super) fn forget_settings_place(cx: &mut App) {
    if cx.has_global::<SettingsPlace>() {
        cx.remove_global::<SettingsPlace>();
    }
}
