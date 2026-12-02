//! The mouse in and out of the window, and resting in it, and the traffic
//! lights, which fade out with the controls while it is away or resting.
//! In full screen, the toolbar comes over the video as it reaches the
//! screen's top.

use gpui::prelude::*;
use gpui::{
    Context, DispatchPhase, MouseDownEvent, MouseExitEvent, MouseMoveEvent, Pixels,
    ScrollWheelEvent, WeakEntity, Window, canvas,
};

use super::{TOOLBAR, Workspace, toolbar};
use crate::settings::{ControlsVisibility, Settings};
use crate::ui::theme::motion::MOUSE_IDLE;
use crate::ui::traffic_lights;

impl Workspace {
    fn mouse_moved(&mut self, cx: &mut Context<Self>) {
        self.used(cx);
        self.mouse_moved_at = cx.background_executor().now();
        if !self.mouse_inside || self.mouse_idle || self.keyboard_focus || self.resizing {
            self.mouse_inside = true;
            self.mouse_idle = false;
            self.resizing = false;
            // The block under it is in front now.
            self.keyboard_focus = false;
            self.blocks_changed(cx);
        }
        if !self.watching_idle {
            self.watching_idle = true;
            self.watch_idle(cx);
        }
    }

    fn mouse_left(&mut self, cx: &mut Context<Self>) {
        if self.mouse_inside {
            self.mouse_inside = false;
            self.blocks_changed(cx);
        }
        if std::mem::take(&mut self.toolbar_over_video) {
            cx.notify();
        }
    }

    /// In full screen, the toolbar comes over the video as the mouse, `y`
    /// from the window's top, reaches the screen's top edge, and goes as
    /// it leaves the toolbar.
    fn toolbar_follows(&mut self, y: Pixels, window: &Window, cx: &mut Context<Self>) {
        let shows = TOOLBAR
            && window.is_fullscreen()
            && toolbar::shows_over_video(self.toolbar_over_video, y);
        if shows != self.toolbar_over_video {
            self.toolbar_over_video = shows;
            cx.notify();
        }
    }

    /// The window may have been resized: if it was, its blocks show their
    /// controls, so they're seen fitting it, until it rests as the mouse
    /// does, or the mouse moves.
    pub(super) fn note_size(&mut self, window: &Window, cx: &mut Context<Self>) {
        let size = window.viewport_size();
        if std::mem::replace(&mut self.viewport, size) == size {
            return;
        }
        self.resizing = true;
        self.mouse_moved_at = cx.background_executor().now();
        if !self.watching_idle {
            self.watching_idle = true;
            self.watch_idle(cx);
        }
        self.blocks_changed(cx);
    }

    /// Once the mouse has rested for `MOUSE_IDLE`, take it as gone from
    /// playing blocks: their controls fade, and the pointer hides over them.
    fn watch_idle(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut wait = MOUSE_IDLE;
            loop {
                cx.background_executor().timer(wait).await;
                let rested = this.update(cx, |this, cx| {
                    let rested = cx
                        .background_executor()
                        .now()
                        .saturating_duration_since(this.mouse_moved_at);
                    if rested < MOUSE_IDLE {
                        return Some(MOUSE_IDLE - rested);
                    }
                    this.watching_idle = false;
                    let resized = std::mem::take(&mut this.resizing);
                    if this.mouse_inside {
                        this.mouse_idle = true;
                    }
                    if this.mouse_inside || resized {
                        this.blocks_changed(cx);
                    }
                    None
                });
                match rested {
                    Ok(Some(left)) => wait = left,
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// Like the controls, the traffic lights fade out while something plays
    /// and the mouse is away from the window or resting.
    pub(super) fn update_traffic_lights(&mut self, window: &Window, cx: &Context<Self>) {
        // The screensaver hides them too.
        let show = !self.screensaver.bouncing()
            && ((self.mouse_inside
                && (!self.mouse_idle
                    || self
                        .blocks
                        .iter()
                        .any(|slot| slot.view.read(cx).over_bars())))
                || cx.global::<Settings>().controls == ControlsVisibility::Always
                || !self.any_playing(cx));
        if show != self.traffic_lights_shown {
            self.traffic_lights_shown = show;
            traffic_lights::set_visible(window, show);
        }
    }
}

/// Follows the mouse in and out of the window. gpui keeps the last position
/// after the mouse leaves, so hovering alone would leave things showing.
/// A press or scroll, wherever it goes, uses the window too.
pub(super) fn track_mouse(workspace: WeakEntity<Workspace>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.on_mouse_event({
                let workspace = workspace.clone();
                move |_: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        workspace.update(cx, |this, cx| this.used(cx)).ok();
                    }
                }
            });
            window.on_mouse_event({
                let workspace = workspace.clone();
                move |_: &ScrollWheelEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        workspace.update(cx, |this, cx| this.used(cx)).ok();
                    }
                }
            });
            window.on_mouse_event({
                let workspace = workspace.clone();
                move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        workspace
                            .update(cx, |this, cx| {
                                this.mouse_moved(cx);
                                this.toolbar_follows(event.position.y, window, cx);
                            })
                            .ok();
                    }
                }
            });
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    workspace.update(cx, |this, cx| this.mouse_left(cx)).ok();
                }
            });
        },
    )
    .absolute()
    .size_0()
}
