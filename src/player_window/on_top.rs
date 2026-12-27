//! Keeps player windows above the windows of other apps, as Settings say:
//! always, or while they play.
//!
//! The Settings window, the About window, and the open and save dialogs then
//! also stay above, so that they do not open behind a player.

use gpui::{App, Context, Window};

use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::settings::{FloatOnTop, Settings};

impl PlayerWindow {
    /// Put the window on top, or back among the others, as Settings and
    /// what plays in it say. Cheap when nothing changes, so it runs on every
    /// render and tick.
    pub(in crate::player_window) fn update_on_top(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on_top = match cx.global::<Settings>().float_on_top {
            FloatOnTop::Off => false,
            FloatOnTop::Always => true,
            FloatOnTop::WhilePlaying => self.any_playing(cx),
        };
        if on_top != self.on_top {
            self.on_top = on_top;
            window.set_on_top(on_top);
            cx.defer(float_with_players);
        }
    }
}

/// Keeps all other windows of the app, and the open and save dialogs, above
/// other apps while a player window is there.
///
/// Otherwise it puts them back.
pub fn float_with_players(cx: &mut App) {
    let windows = cx.windows();
    let on_top = windows
        .iter()
        .filter_map(|&window| PlayerWindowHandle::of(window))
        .any(|handle| {
            handle
                .read(cx)
                .is_ok_and(|player_window| player_window.on_top)
        });
    for handle in windows {
        if PlayerWindowHandle::of(handle).is_none() {
            handle
                .update(cx, |_, window, _| window.set_on_top(on_top))
                .ok();
        }
    }
    cx.set_prompts_on_top(on_top);
}

#[cfg(test)]
#[path = "tests/on_top.rs"]
mod tests;
