//! Follows the mouse in a window, to show and hide the controls.
//!
//! The controls fade out when the mouse leaves the window or rests in it,
//! unless Settings always show them. The traffic lights, which are the window
//! buttons of macOS, fade out with them. On systems with a toolbar, a window
//! in full screen shows it over the video when the mouse reaches the top edge.

use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    Context, DispatchPhase, MouseDownEvent, MouseExitEvent, MouseMoveEvent, Pixels,
    ScrollWheelEvent, Size, Task, WeakEntity, Window, canvas,
};

use super::focus::mouse_brings_blocks;
use super::{PlayerWindowView, TOOLBAR, toolbar_view};
use crate::settings::{ControlsVisibility, Settings};
use ui::fade::Fades;
use ui::theme::motion::MOUSE_IDLE;
use ui::traffic_lights;

/// The mouse in the window, as its blocks are drawn.
pub(super) struct Mouse {
    /// The mouse is over the window, so the controls and traffic lights
    /// show, unless it has been resting there (`idle`).
    pub(super) inside: bool,
    pub(super) idle: bool,
    moved_at: Instant,
    /// The window's size changed since the mouse last moved or rested: its
    /// blocks show their controls meanwhile, as a resize sends no mouse
    /// moves, and grabbing an edge takes the mouse out of the window.
    pub(super) resizing: bool,
    /// How big the window is inside, as last drawn.
    viewport: Size<Pixels>,
    /// A timer is waiting to see whether the mouse rests.
    watching_idle: bool,
    /// A click on the picture waits out the double-click time before the
    /// mouse counts as resting (`picture_clicked`). A move or another
    /// press first drops it.
    rest_after_click: Option<Task<()>>,
}

impl Mouse {
    /// The mouse in a window `viewport` big inside, as it opens at `now`.
    pub(super) fn new(viewport: Size<Pixels>, now: Instant) -> Self {
        Self {
            inside: true,
            idle: false,
            moved_at: now,
            resizing: false,
            viewport,
            watching_idle: false,
            rest_after_click: None,
        }
    }
}

impl PlayerWindowView {
    /// The mouse moved, or a click on the picture brought its block or the
    /// window in front: the controls show till it rests `MOUSE_IDLE`.
    pub(super) fn mouse_moved(&mut self, cx: &mut Context<Self>) {
        self.used(cx);
        self.mouse.rest_after_click = None;
        self.mouse.moved_at = ui::now(cx);
        // A ring the mouse takes away, where it brings blocks in front.
        let ring = self.player_window.read(cx).keyboard_focus() && mouse_brings_blocks(cx);
        if !self.mouse.inside || self.mouse.idle || ring || self.mouse.resizing {
            self.mouse.inside = true;
            self.mouse.idle = false;
            self.mouse.resizing = false;
            // The block under it is in front now.
            self.player_window
                .update(cx, |player_window, cx| player_window.mouse_moved(cx));
            self.blocks_changed(cx);
        }
        if !self.mouse.watching_idle {
            self.mouse.watching_idle = true;
            self.watch_idle(cx);
        }
    }

    /// The picture was clicked once: the mouse rests (`mouse_rests`) once
    /// the double-click time passes, unless it moves or is pressed again
    /// first. So the first click of a double click hides neither the bars
    /// nor the pointer, which would show again as the second one goes to
    /// full screen.
    pub(super) fn picture_clicked(&mut self, cx: &mut Context<Self>) {
        let wait = ui::double_click::interval();
        self.mouse.rest_after_click = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| this.mouse_rests(cx)).ok();
        }));
    }

    /// A press anywhere in the window: a click on the picture just before
    /// it no longer puts the mouse to rest.
    fn pressed(&mut self, cx: &mut Context<Self>) {
        self.used(cx);
        self.mouse.rest_after_click = None;
    }

    /// The mouse counts as resting from now on, as if it had rested
    /// `MOUSE_IDLE`, until it moves.
    fn mouse_rests(&mut self, cx: &mut Context<Self>) {
        if self.mouse.inside && !self.mouse.idle {
            self.mouse.idle = true;
            self.mouse.resizing = false;
            self.blocks_changed(cx);
        }
    }

    fn mouse_left(&mut self, cx: &mut Context<Self>) {
        if self.mouse.inside {
            self.mouse.inside = false;
            self.blocks_changed(cx);
        }
        if std::mem::take(&mut self.toolbar.over_video) {
            cx.notify();
        }
    }

    /// In full screen, the toolbar comes over the video as the mouse, `y`
    /// from the window's top, reaches the screen's top edge, and goes as
    /// it leaves the toolbar.
    fn toolbar_follows(&mut self, y: Pixels, window: &Window, cx: &mut Context<Self>) {
        let shows = TOOLBAR
            && window.is_fullscreen()
            && toolbar_view::shows_over_video(self.toolbar.over_video, y);
        if shows != self.toolbar.over_video {
            self.toolbar.over_video = shows;
            cx.notify();
        }
    }

    /// The window may have been resized: if it was, its blocks show their
    /// controls, so they're seen fitting it, until it rests as the mouse
    /// does, or the mouse moves.
    pub(super) fn note_size(&mut self, window: &Window, cx: &mut Context<Self>) {
        let size = window.viewport_size();
        if std::mem::replace(&mut self.mouse.viewport, size) == size {
            return;
        }
        self.mouse.resizing = true;
        self.mouse.moved_at = ui::now(cx);
        if !self.mouse.watching_idle {
            self.mouse.watching_idle = true;
            self.watch_idle(cx);
        }
        self.blocks_changed(cx);
    }

    /// Once the mouse has rested for `MOUSE_IDLE`, take it as gone from
    /// the blocks: their controls fade, and the pointer hides over them.
    fn watch_idle(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut wait = MOUSE_IDLE;
            loop {
                cx.background_executor().timer(wait).await;
                let rested = this.update(cx, |this, cx| {
                    let rested = ui::now(cx).saturating_duration_since(this.mouse.moved_at);
                    if rested < MOUSE_IDLE {
                        return Some(MOUSE_IDLE - rested);
                    }
                    this.mouse.watching_idle = false;
                    let resized = std::mem::take(&mut this.mouse.resizing);
                    if this.mouse.inside {
                        this.mouse.idle = true;
                    }
                    if this.mouse.inside || resized {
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

    /// Like the controls, the traffic lights fade out while the mouse is
    /// away from the window or resting, but for an empty window; they're
    /// gone while it shows video only.
    pub(super) fn update_traffic_lights(&mut self, window: &Window, cx: &Context<Self>) {
        // The screensaver hides them too.
        let show = !self.player_window.read(cx).video_only()
            && !self.empty.screensaver.bouncing()
            && ((self.mouse.inside
                && (!self.mouse.idle
                    || self
                        .grid
                        .slots
                        .iter()
                        .any(|slot| slot.view.read(cx).over_bars())))
                || cx.global::<Settings>().controls == ControlsVisibility::Always
                || self.player_window.read(cx).blocks().is_empty());
        if show != self.traffic_lights_shown {
            self.traffic_lights_shown = show;
            let fades = Fades::get(cx);
            let over = if show { fades.fade_in } else { fades.fade_out };
            traffic_lights::set_visible(window, show, over);
        }
    }
}

/// Follows the mouse in and out of the window. gpui keeps the last position
/// after the mouse leaves, so hovering alone would leave things showing.
/// A press or scroll, wherever it goes, uses the window too.
pub(super) fn track_mouse(player_window: WeakEntity<PlayerWindowView>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.on_mouse_event({
                let player_window = player_window.clone();
                move |_: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        player_window.update(cx, |this, cx| this.pressed(cx)).ok();
                    }
                }
            });
            window.on_mouse_event({
                let player_window = player_window.clone();
                move |_: &ScrollWheelEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        player_window.update(cx, |this, cx| this.used(cx)).ok();
                    }
                }
            });
            window.on_mouse_event({
                let player_window = player_window.clone();
                move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        player_window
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
                    player_window
                        .update(cx, |this, cx| this.mouse_left(cx))
                        .ok();
                }
            });
        },
    )
    .absolute()
    .size_0()
}
