//! Plays: a window following the mouse, as `start_window_move` asks,
//! and what that does to the mouse's presses and releases; and one that
//! changes under a mouse at rest (see PLAYS.md).

use crate::{App, MouseButton, MouseUpEvent, PlatformInput, Window};

impl Window {
    /// Start following the mouse, and draw again for what the mouse is
    /// over then, which it isn't: the system has the mouse.
    pub(super) fn start_moving(&mut self) {
        self.moving = true;
        self.press_moved_window = true;
        self.refresh();
    }

    /// Whether the window follows the mouse, as `start_window_move`
    /// asked, till its left button is up. The system may keep the release
    /// to itself, so a press, or the mouse moving with the button up, ends
    /// it too, as if let go there. What the mouse seems to be over
    /// meanwhile, it isn't over: the system has the mouse.
    pub fn is_moving(&self) -> bool {
        self.moving
    }

    /// Whether the mouse's last press moved the window
    /// (`start_window_move`), till it's pressed again. Its release is no
    /// click.
    pub fn press_moved_window(&self) -> bool {
        self.press_moved_window
    }

    /// A move is over once the left button is up, or pressed
    /// again, and drawn again for what the mouse is over then. The
    /// system may keep the release to itself: the mouse moving with the
    /// button up, or pressed again, says it was let go, and the window
    /// hears of that first.
    pub(super) fn end_move(&mut self, event: &PlatformInput, cx: &mut App) {
        if self.moving {
            let kept = match event {
                PlatformInput::MouseMove(mouse_move)
                    if mouse_move.pressed_button != Some(MouseButton::Left) =>
                {
                    Some((mouse_move.position, mouse_move.modifiers))
                }
                PlatformInput::MouseDown(mouse_down) => {
                    Some((mouse_down.position, mouse_down.modifiers))
                }
                _ => None,
            };
            if kept.is_some() || matches!(event, PlatformInput::MouseUp(_)) {
                self.moving = false;
                self.refresh();
            }
            if let Some((position, modifiers)) = kept {
                self.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers,
                        click_count: 1,
                    }),
                    cx,
                );
            }
        }
        if matches!(event, PlatformInput::MouseDown(_)) {
            self.press_moved_window = false;
        }
    }

    /// The window was moved or resized: find where in it the mouse is now,
    /// or how far off it. macOS says nothing of that till the mouse moves,
    /// where X11 and Wayland say the mouse left it, or came in.
    pub(super) fn find_mouse(&mut self) {
        if cfg!(target_os = "macos") {
            self.mouse_position = self.platform_window.mouse_position();
        }
    }
}

#[cfg(test)]
#[path = "tests/moving.rs"]
mod tests;
