//! Follows the videos in full screen with the refresh rates of their screens.
//!
//! This is on while Settings → Video → Match refresh rate is on. The state is
//! checked each time something in the app changes (`changes`).

use gpui::App;

use super::front_to_back;
use crate::player_window::PlayerWindowHandle;
use crate::screens;
use crate::screens::refresh_rate::{self, Shown};
use crate::settings::Settings;

/// Tell the screens what is in full screen on them now.
pub(super) fn look(cx: &mut App) {
    let shown = if cx.global::<Settings>().match_refresh_rate {
        in_full_screen(cx)
    } else {
        Vec::new()
    };
    refresh_rate::follow(shown, cx);
}

/// What each screen shows in full screen. With several windows on one, as in
/// Spaces of their own, the one in front counts, also if it shows nothing that
/// needs a rate.
fn in_full_screen(cx: &mut App) -> Vec<Shown> {
    let mut on_screens: Vec<Shown> = Vec::new();
    for window in front_to_back(cx) {
        let Some(player) = PlayerWindowHandle::of(window) else {
            continue;
        };
        let on = player.update(cx, |player, window, cx| {
            let screen = screens::of(window, cx).filter(|_| window.is_fullscreen())?;
            Some((screen, player.shows_in_full_screen(cx)))
        });
        let Some((id, shows)) = on.ok().flatten() else {
            continue;
        };
        if on_screens.iter().any(|shown| shown.screen.id == id) {
            continue;
        }
        let mut connected = screens::connected(cx).into_iter();
        if let Some(screen) = connected.find(|screen| screen.id == id) {
            on_screens.push(Shown { screen, shows });
        }
    }
    on_screens
}

#[cfg(test)]
#[path = "tests/refresh_rate.rs"]
mod tests;
