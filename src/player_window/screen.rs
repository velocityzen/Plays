//! The command Output Device for screens.
//!
//! It puts the window in full screen on a screen, for example an AirPlay
//! screen. If the block in front casts to a device, the cast ends first, and
//! the block plays here again.

use gpui::{Context, Window};

use crate::player_window::PlayerWindow;
use crate::screens;
use media::nudge::Nudge;

impl PlayerWindow {
    /// Shows the window in full screen on the screen `id`.
    ///
    /// A window cannot move while it is in full screen. It therefore leaves
    /// full screen first, and moves afterward. If the block in front casts and
    /// the window is already on this screen, only the cast ends.
    pub fn show_on_screen(&mut self, id: u32, window: &mut Window, cx: &mut Context<Self>) {
        // While the block in front casts, picking the screen it is on plays
        // it here again, as it was.
        if self.end_active_cast(cx) && screens::of(window, cx) == Some(id) {
            return;
        }
        if screens::of(window, cx) == Some(id) {
            self.moving_to = None;
            if !window.is_fullscreen() {
                window.toggle_fullscreen();
            }
            return;
        }
        self.leave_home();
        self.moving_to = Some(id);
        // Ticked often till it's there.
        Nudge::of(cx).nudge();
        self.follow_screen(id, cx);
        if window.is_fullscreen() {
            window.toggle_fullscreen();
            cx.notify();
        } else {
            self.finish_moving(window, cx);
        }
    }

    /// Move to the screen picked and go full screen there, once the window
    /// is out of full screen; and back where it was once out of full screen
    /// there (`come_home`). A screen that went away on the way leaves the
    /// window out of full screen, back where it was. Runs on every render
    /// and tick.
    pub(in crate::player_window) fn finish_moving(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut moved = false;
        if !window.is_fullscreen()
            && let Some(id) = self.moving_to.take()
        {
            if screens::find(id, cx).is_some() {
                screens::full_screen_on(window, id, cx);
                moved = true;
            } else if let Some(home) = &mut self.home {
                home.shown = true;
            }
        }
        self.come_home(window, moved, cx);
    }
}
