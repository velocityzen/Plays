//! Swipes over a block with two fingers on a trackpad, or with a mouse wheel.
//!
//! A swipe up or down changes the volume. A swipe to the right or to the left
//! moves playback forward or back. They work like a drag of the volume slider
//! or of the seek bar. A swipe up stops at 100%, and a second one goes above.
//!
//! With ⌘ held (Ctrl on Linux), a swipe up or down zooms into the picture at
//! the pointer. While the picture is zoomed, two fingers move the picture. A
//! wheel then still changes the volume.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Context, DispatchPhase, HitboxBehavior, MouseExitEvent, Pixels, Point, ScrollDelta,
    ScrollWheelEvent, Task, TouchPhase, canvas, point, px,
};
use serde_json::json;

use super::block::Block;
use super::block_view::BlockView;
use crate::settings::Settings;
use crate::time::Seconds;

/// How far fingers go before it's clear which way they do.
const SLACK: Pixels = px(8.);
/// How far they go to turn the volume from none to all.
const VOLUME_SPAN: Pixels = px(400.);
/// How far they go to seek as far as its shortcut does.
const SEEK_STEP: Pixels = px(50.);
/// How far a wheel's line is: its notch, often of three, changes the
/// volume as far as its shortcut does.
const LINE: Pixels = px(20. / 3.);
/// How far fingers go to make the picture twice as large, or half. A wheel's
/// notch, often of three lines, makes it an eighth larger.
const ZOOM_SPAN: Pixels = px(120.);
/// How long after a swipe's last move it's over, where nothing says that
/// the fingers lifted, as of a wheel.
const QUIET: Duration = Duration::from_millis(250);

/// A swipe over a block, while it lasts.
pub(super) struct Swipe {
    way: Way,
    /// It's fingers', and they're said to lift.
    touch: bool,
    /// Ends it once it's quiet, unless it's a `touch`.
    _quiet: Option<Task<()>>,
}

/// Which way a swipe goes, as it first did.
enum Way {
    /// It isn't clear yet: how far right and up it went.
    Unsure(Point<Pixels>),
    /// Up or down: the volume it's at, not rounded as the block's is.
    Volume(f32),
    /// Right or left: where the seek bar is, in seconds.
    Seek(f64),
    /// Right or left, with no length to seek in.
    Nowhere,
    /// Up or down with ⌘ held, zooming into the picture.
    Zoom,
    /// Any way over a zoomed picture, which goes along.
    Move,
    /// Not a swipe: two fingers that go apart or together (`zoom_view`).
    Pinch,
}

impl Swipe {
    /// Two fingers that pinch, which are said to lift.
    pub(super) fn pinch() -> Self {
        Self {
            way: Way::Pinch,
            touch: true,
            _quiet: None,
        }
    }
}

impl BlockView {
    /// Go on with the swipe over the block as `event` says, or start one.
    /// Once fingers have lifted, what goes on by itself does nothing.
    fn on_scroll(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        if event.coasting {
            return self.end_swipe(cx);
        }
        let phase = event.touch_phase;
        let (way, touch) = match self.swipe.take() {
            Some(swipe) => (swipe.way, swipe.touch),
            None => (
                Way::starting(event, self.block.read(cx)),
                phase == TouchPhase::Started,
            ),
        };
        let way = (self.block).update(cx, |block, cx| way.on(event, block, cx));
        let quiet = (!touch).then(|| {
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(QUIET).await;
                view.update(cx, |view, cx| view.end_swipe(cx)).ok();
            })
        });
        self.swipe = Some(Swipe {
            way,
            touch,
            _quiet: quiet,
        });
        if phase == TouchPhase::Ended {
            self.end_swipe(cx);
        }
    }

    /// The swipe is over, if there's one: what it did is run as a command,
    /// as its bar's is, let go.
    pub(super) fn end_swipe(&mut self, cx: &mut Context<Self>) {
        match self.swipe.take().map(|swipe| swipe.way) {
            Some(Way::Seek(time)) => self.let_go_of_bar(Seconds(time), cx),
            // Turned down, it may be muted still, which setting it ends.
            Some(Way::Volume(volume)) if !self.block.read(cx).is_muted() => {
                let volume = percent(volume);
                self.send("block.audio.set_volume", json!({"volume": volume}), cx);
            }
            Some(Way::Zoom | Way::Pinch) => {
                let zoom = self.block.read(cx).zoom_percent();
                self.send("block.video.set_zoom", json!({"zoom": zoom}), cx);
            }
            _ => {}
        }
    }

    /// Whether two fingers pinch over the block now.
    pub(super) fn pinches(&self) -> bool {
        matches!(&self.swipe, Some(swipe) if matches!(swipe.way, Way::Pinch))
    }
}

impl Way {
    /// The way of a swipe that starts with `event`: clear at once where it
    /// is for the picture of `block`.
    fn starting(event: &ScrollWheelEvent, block: &Block) -> Self {
        let zooms = block.can_zoom();
        if zooms && event.modifiers.secondary() {
            Self::Zoom
        } else if zooms && block.zoom().is_zoomed() && !turns(event) {
            Self::Move
        } else {
            Self::Unsure(Point::default())
        }
    }

    /// On from here as far as `event` goes, turning the volume or taking
    /// the seek bar or the picture along; a wheel goes one way from its
    /// first line.
    fn on(self, event: &ScrollWheelEvent, block: &mut Block, cx: &mut Context<Block>) -> Self {
        let went = went(event);
        match self {
            Self::Unsure(before) => {
                let went = before + went;
                let slack = if turns(event) { Pixels::ZERO } else { SLACK };
                if went.magnitude() <= f64::from(slack) {
                    Self::Unsure(went)
                } else if went.x.abs() <= went.y.abs() {
                    let volume = louder(block.player().volume(), went.y, block);
                    block.turn_volume(percent(volume) / 100., went.y > Pixels::ZERO, cx);
                    Self::Volume(volume)
                } else if let Some(time) = sought(block.bar_position(), went.x, block, cx) {
                    block.swipe_to(Seconds(time), true, cx);
                    Self::Seek(time)
                } else {
                    Self::Nowhere
                }
            }
            Self::Volume(before) => {
                let volume = louder(before, went.y, block);
                if percent(volume) != percent(before) {
                    block.turn_volume(percent(volume) / 100., volume > before, cx);
                }
                Self::Volume(volume)
            }
            Self::Seek(before) => {
                let time = sought(before, went.x, block, cx).unwrap_or(before);
                if time != before {
                    block.swipe_to(Seconds(time), false, cx);
                }
                Self::Seek(time)
            }
            Self::Zoom => {
                block.zoom_by((went.y / ZOOM_SPAN).exp2(), event.position, cx);
                self
            }
            Self::Move => {
                block.move_picture(event.delta.pixel_delta(LINE), cx);
                self
            }
            Self::Nowhere | Self::Pinch => self,
        }
    }
}

/// Whether `event` is of a wheel that turns, not of fingers.
fn turns(event: &ScrollWheelEvent) -> bool {
    matches!(event.delta, ScrollDelta::Lines(_))
}

/// How far right and up the fingers, or the wheel, went in `event`,
/// whichever way that scrolls.
fn went(event: &ScrollWheelEvent) -> Point<Pixels> {
    // What scrolls right moves what's scrolled left.
    let scrolled = event.delta.pixel_delta(LINE);
    if event.inverted {
        point(scrolled.x, -scrolled.y)
    } else {
        point(-scrolled.x, scrolled.y)
    }
}

/// `volume` turned up by a swipe that went `up`, but no higher than `block`
/// goes, or down by one less than none.
fn louder(volume: f32, up: Pixels, block: &Block) -> f32 {
    (volume + up / VOLUME_SPAN).clamp(0., block.max_volume())
}

fn percent(volume: f32) -> f32 {
    (volume * 100.).round()
}

/// Where in `block` a swipe that went `right` from `time` is; none where
/// it has no length known, as a live stream.
fn sought(time: f64, right: Pixels, block: &Block, cx: &Context<Block>) -> Option<f64> {
    let step = f64::from(cx.global::<Settings>().seek_step_seconds);
    let time = time + step * f64::from(right) / f64::from(SEEK_STEP);
    Some(time.min(block.duration()?).max(0.))
}

/// Has the view hear of what swipes over its block, which it fills, under
/// all that the block draws. A swipe that starts over it is its until it
/// ends, wherever the mouse is then.
pub(super) fn watch_swipes(cx: &Context<BlockView>) -> impl IntoElement {
    let view = cx.entity().downgrade();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event({
                let view = view.clone();
                move |event: &ScrollWheelEvent, phase, window, cx| {
                    let touch = event.touch_phase;
                    view.update(cx, |view, cx| match phase {
                        // Before what's under the mouse now hears of it.
                        DispatchPhase::Capture if view.swipe.is_some() => {
                            // A wheel that turns says that a pinch is over.
                            let pinched = view.pinches() && turns(event);
                            if touch == TouchPhase::Started || pinched {
                                view.end_swipe(cx);
                            } else {
                                view.on_scroll(event, cx);
                                cx.stop_propagation();
                            }
                        }
                        // After what's over the block, which may keep it.
                        DispatchPhase::Bubble
                            if touch != TouchPhase::Ended
                                && hitbox.should_handle_scroll(window) =>
                        {
                            view.on_scroll(event, cx);
                        }
                        _ => {}
                    })
                    .ok();
                }
            });
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    view.update(cx, |view, cx| view.end_swipe(cx)).ok();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[cfg(test)]
#[path = "tests/swipe_view.rs"]
mod tests;
