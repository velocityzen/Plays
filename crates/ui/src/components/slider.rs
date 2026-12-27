use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Corner, CursorStyle, DispatchPhase, ElementId, Entity, Hitbox, HitboxBehavior,
    Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, SharedString, Window, anchored, canvas, deferred, div, px, relative,
};

use super::{ComponentSize, Meter, Panel, Sizable};
use crate::focus::{self, KeyFocus};
use crate::theme::controls::{
    METER_HEIGHT, SLIDER_HEIGHT, SLIDER_KNOB, SLIDER_KNOB_DRAGGED, SLIDER_MIN_WIDTH, SLIDER_NOTCH,
    SLIDER_OVER_TIP_GAP, SLIDER_TIP_GAP,
};
use crate::theme::text::TextStyle;
use crate::theme::{Theme, menu};

/// The phase of a change to a slider.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slide {
    /// The user pressed the mouse button on the slider.
    Start,
    /// The user moved the mouse during a drag.
    Move,
    /// The user released the mouse button, or moved the slider with an arrow
    /// key.
    End,
}

/// A change that a slider reports.
#[derive(Clone, Copy, Debug)]
pub struct SliderEvent {
    /// The new value, from 0 to 1.
    pub value: f32,
    /// The phase of the change.
    pub slide: Slide,
}

type ChangeHandler = Rc<dyn Fn(&SliderEvent, &mut Window, &mut App) + 'static>;

/// How far an arrow moves a slider, from 0 to 1.
const KEY_STEP: f32 = 0.05;
/// How much brighter a part marked is than the rest of the track.
const PART_OPACITY: f32 = 0.35;
type Tip = Box<dyn Fn(f32) -> Option<SharedString> + 'static>;
type OverTip = Box<dyn Fn(f32, &mut Window, &mut App) -> Option<AnyElement> + 'static>;

/// A horizontal slider for a value from 0 to 1.
///
/// During a drag, the slider follows the mouse, also outside its bounds. The
/// knob stays inside the track, so at either end it lines up with the content
/// above and below the slider.
///
/// In a window with keyboard navigation, each arrow key changes the value by
/// 0.05.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    value: f32,
    dragging: Rc<Cell<bool>>,
    fill: Option<Hsla>,
    /// What's loaded, from 0 to 1.
    loaded: Option<Range<f32>>,
    /// Where notches are cut across the track, from 0 to 1.
    notches: Vec<f32>,
    /// How near a notch the mouse lands it on the notch.
    snap: Option<Pixels>,
    /// Where a part of the track marked starts and ends, from 0 to 1.
    part: Option<(f32, Option<f32>)>,
    tip: Option<Tip>,
    over_tip: Option<OverTip>,
    size: ComponentSize,
    on_change: Option<ChangeHandler>,
}

impl Slider {
    /// Creates a slider of the medium size. A `value` outside the range from 0
    /// to 1 is clamped.
    ///
    /// The slider sets `dragging` to `true` during a drag. Store `dragging` in
    /// the view, because it must live longer than one frame. The view can also
    /// read it.
    pub fn new(id: impl Into<ElementId>, value: f32, dragging: Rc<Cell<bool>>) -> Self {
        Self {
            id: id.into(),
            value,
            dragging,
            fill: None,
            loaded: None,
            notches: Vec::new(),
            snap: None,
            part: None,
            tip: None,
            over_tip: None,
            size: ComponentSize::Medium,
            on_change: None,
        }
    }

    /// Sets the color of the knob and of the filled part of the track. The
    /// default is [`Theme::accent`].
    pub fn fill(mut self, color: Hsla) -> Self {
        self.fill = Some(color);
        self
    }

    /// Marks a part of the track as loaded, such as the buffered part of a
    /// stream.
    ///
    /// `loaded` is a range from 0 to 1. The part is brighter than the rest of
    /// the track.
    pub fn loaded(mut self, loaded: Range<f32>) -> Self {
        self.loaded = Some(loaded);
        self
    }

    /// Cuts notches across the track, such as the starts of chapters.
    ///
    /// The values are from 0 to 1. The center of the knob is on the notch when
    /// the slider has the same value.
    pub fn notches(mut self, notches: Vec<f32>) -> Self {
        self.notches = notches;
        self
    }

    /// Makes the slider snap to its [`notches`](Self::notches).
    ///
    /// If the mouse is at most `within` from a notch, the value and the tip
    /// are those of the notch.
    pub fn snap(mut self, within: Pixels) -> Self {
        self.snap = Some(within);
        self
    }

    /// Marks a part of the track, such as the part of a video that repeats.
    ///
    /// `start` and `end` are from 0 to 1. Each has a mark across the track,
    /// and the track between them is brighter. Without an `end`, only the mark
    /// at the start shows.
    pub fn part(mut self, start: f32, end: Option<f32>) -> Self {
        self.part = Some((start, end));
        self
    }

    /// Shows a tip above the slider, at the position of the mouse.
    ///
    /// The tip shows while the mouse is over the slider or drags it. The
    /// function gets the value at the mouse, from 0 to 1, and returns the
    /// text. It returns `None` for no tip.
    pub fn tip(mut self, tip: impl Fn(f32) -> Option<SharedString> + 'static) -> Self {
        self.tip = Some(Box::new(tip));
        self
    }

    /// Shows an element above the tip, such as a preview picture.
    ///
    /// The function gets the same value as the function of [`tip`](Self::tip).
    /// It returns `None` for no element. It is called only while a tip shows.
    pub fn over_tip(
        mut self,
        over_tip: impl Fn(f32, &mut Window, &mut App) -> Option<AnyElement> + 'static,
    ) -> Self {
        self.over_tip = Some(Box::new(over_tip));
        self
    }

    /// Sets the function to call when the user changes the value.
    ///
    /// It is called when a drag starts, moves and ends, and when an arrow key
    /// changes the value.
    pub fn on_change(
        mut self,
        handler: impl Fn(&SliderEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Sizable for Slider {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let fill = self.fill.unwrap_or(theme.accent);
        let value = self.value.clamp(0.0, 1.0);
        let dragging = self.dragging;
        // A tab stop where it changes something, an arrow moving it a step
        // and letting go there, as a drag does.
        let stop = self
            .on_change
            .is_some()
            .then(|| focus::tab_stop_handle(self.id.clone(), window, cx))
            .flatten();
        let on_change = self.on_change.unwrap_or_else(|| Rc::new(|_, _, _| {}));
        let ringed = stop
            .as_ref()
            .is_some_and(|stop| focus::shows_ring(stop, window, cx));
        let arrows = arrows(value, on_change.clone());
        let size = self.size;
        let height = size.pick(SLIDER_HEIGHT);
        let bar = size.pick(METER_HEIGHT);
        // The knob's center travels between half its resting size from
        // either end; dragged, it grows about that center.
        let inset = size.pick(SLIDER_KNOB) / 2.;
        let knob = size.pick(if dragging.get() {
            SLIDER_KNOB_DRAGGED
        } else {
            SLIDER_KNOB
        });
        // Where along it the mouse is, from 0 to 1, for a tip.
        let mouse = self
            .tip
            .is_some()
            .then(|| window.use_keyed_state(self.id.clone(), cx, |_, _| None::<f32>));
        let tip = self.tip.zip(mouse.as_ref()).and_then(|(tip, mouse)| {
            let at = (*mouse.read(cx))?;
            tip(at).map(|text| (at, text))
        });
        let over_tip = (self.over_tip)
            .zip(tip.as_ref())
            .and_then(|(over_tip, &(at, _))| over_tip(at, window, cx));

        // Tests find a slider by its id, and its knob and tip by names
        // made from it, which only test builds make.
        let selector = self.id.clone();
        let snap = self.snap.map(|within| (self.notches.clone(), within));
        div()
            .id(self.id)
            .debug_selector(|| selector.to_string())
            .relative()
            .flex()
            .items_center()
            .h(height)
            .w_full()
            .min_w(SLIDER_MIN_WIDTH)
            .child(
                Meter::new(value)
                    // Over the track, so as bright again.
                    .when_some(self.loaded, |meter, part| meter.loaded(part, theme.track))
                    .fill(fill)
                    .with_size(size),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(inset)
                    .right(inset)
                    .children(self.notches.iter().enumerate().map(|(index, &at)| {
                        div()
                            .debug_selector(move || format!("notch-{index}"))
                            .absolute()
                            .top((height - bar) / 2.)
                            .left(relative(at.clamp(0.0, 1.0)))
                            .ml(-SLIDER_NOTCH / 2.)
                            .w(SLIDER_NOTCH)
                            .h(bar)
                            .bg(theme.background)
                    }))
                    .children(self.part.map(|(start, end)| {
                        render_part(start, end, (height, bar, inset * 2.), theme.text)
                    }))
                    .child(
                        div()
                            .debug_selector(|| format!("{selector}-knob"))
                            .absolute()
                            .top((height - knob) / 2.)
                            .left(relative(value))
                            .ml(-knob / 2.)
                            .size(knob)
                            .rounded_full()
                            .bg(fill)
                            .when(ringed, |this| {
                                this.child(focus::ring(knob / 2., window, cx))
                            }),
                    )
                    .when_some(tip, |this, (at, text)| {
                        this.child(render_tip(text, over_tip, at, &selector))
                    }),
            )
            .child(drag_area(inset, snap, dragging, mouse, on_change))
            .when(stop.is_some(), |this| this.on_key_down(arrows))
            .key_focus(stop.as_ref(), None, window, cx)
    }
}

/// The part of a track marked from `start` to `end`, from 0 to 1, in
/// `color`: a mark across the track at each, as tall as the knob at rest,
/// and the track between them brighter; the mark at its start alone with no
/// end. In a slider and a track as high as `sizes` say, and a knob.
fn render_part(
    start: f32,
    end: Option<f32>,
    sizes: (Pixels, Pixels, Pixels),
    color: Hsla,
) -> impl IntoElement {
    let (height, bar, knob) = sizes;
    let start = start.clamp(0.0, 1.0);
    let end = end.map(|end| end.clamp(start, 1.0));
    let mark = |name: &'static str, at: f32| {
        div()
            .debug_selector(move || name.into())
            .absolute()
            .top((height - knob) / 2.)
            .left(relative(at))
            .ml(-SLIDER_NOTCH / 2.)
            .w(SLIDER_NOTCH)
            .h(knob)
            .rounded_full()
            .bg(color)
    };
    div()
        .absolute()
        .size_full()
        .children(end.map(|end| {
            div()
                .debug_selector(|| "part".into())
                .absolute()
                .top((height - bar) / 2.)
                .left(relative(start))
                .w(relative(end - start))
                .h(bar)
                .bg(color.opacity(PART_OPACITY))
        }))
        .child(mark("part-start", start))
        .children(end.map(|end| mark("part-end", end)))
}

/// What an arrow does to a slider at `value`: moves it a step, ← or ↓
/// down and → or ↑ up, as far as its ends, and lets go there.
fn arrows(
    value: f32,
    on_change: ChangeHandler,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        let by = match event.keystroke.key.as_str() {
            _ if event.keystroke.modifiers.modified() => return,
            "left" | "down" => -KEY_STEP,
            "right" | "up" => KEY_STEP,
            _ => return,
        };
        cx.stop_propagation();
        let moved = (value + by).clamp(0.0, 1.0);
        if moved != value {
            let event = SliderEvent {
                value: moved,
                slide: Slide::End,
            };
            on_change(&event, window, cx);
        }
    }
}

/// The tip over the point `at` along the track, from 0 to 1: a note
/// centered over it, with what's `over` it, over everything else, kept
/// inside the window. Its digits are as wide as each other, so it doesn't
/// shift as they change. Tests find it by the `slider`'s id.
fn render_tip(
    text: SharedString,
    over: Option<AnyElement>,
    at: f32,
    slider: &ElementId,
) -> impl IntoElement + use<> {
    // As wide as nothing, so what's in it is centered over the point.
    div()
        .absolute()
        .top(-SLIDER_TIP_GAP)
        .left(relative(at))
        .w_0()
        .flex()
        .justify_center()
        .child(deferred(
            anchored()
                .anchor(Corner::BottomLeft)
                .snap_to_window_with_margin(menu::WINDOW_MARGIN)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(SLIDER_OVER_TIP_GAP)
                        .children(over)
                        .child(
                            div()
                                .debug_selector(|| format!("{slider}-tip"))
                                .text_figures_even()
                                .child(Panel::note(text).with_size(ComponentSize::Small)),
                        ),
                ),
        ))
}

/// `value` on the notch nearest it within `within`, all from 0 to 1, if
/// any is: the first of two as near.
fn snapped(value: f32, notches: &[f32], within: f32) -> f32 {
    let distance = |notch: f32| (notch - value).abs();
    notches
        .iter()
        .copied()
        .filter(|&notch| distance(notch) <= within)
        .reduce(|nearest, notch| {
            if distance(notch) < distance(nearest) {
                notch
            } else {
                nearest
            }
        })
        .unwrap_or(value)
}

/// Where the mouse drags the slider: a press on it starts a slide, which
/// follows the mouse wherever it goes until the button is let go. With
/// `snap`, its notches and how near, a point near a notch is the notch.
fn drag_area(
    inset: Pixels,
    snap: Option<(Vec<f32>, Pixels)>,
    dragging: Rc<Cell<bool>>,
    mouse: Option<Entity<Option<f32>>>,
    on_change: ChangeHandler,
) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
            // Where the knob's center would be under the mouse.
            let fraction = Rc::new(move |position: Point<Pixels>| -> f32 {
                let travel = bounds.size.width - inset * 2.;
                if travel <= px(0.) {
                    return 0.0;
                }
                let value = ((position.x - bounds.left() - inset) / travel).clamp(0.0, 1.0);
                match &snap {
                    Some((notches, within)) => snapped(value, notches, *within / travel),
                    None => value,
                }
            });
            if let Some(mouse) = mouse {
                let fraction = fraction.clone();
                follow_mouse(
                    mouse,
                    hitbox.clone(),
                    dragging.clone(),
                    move |position| fraction(position),
                    window,
                );
            }

            window.on_mouse_event({
                let (dragging, on_change) = (dragging.clone(), on_change.clone());
                let fraction = fraction.clone();
                move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || event.button != MouseButton::Left
                        || !hitbox.is_hovered(window)
                    {
                        return;
                    }
                    dragging.set(true);
                    cx.stop_propagation();
                    let value = fraction(event.position);
                    on_change(
                        &SliderEvent {
                            value,
                            slide: Slide::Start,
                        },
                        window,
                        cx,
                    );
                }
            });

            window.on_mouse_event({
                let (dragging, on_change) = (dragging.clone(), on_change.clone());
                let fraction = fraction.clone();
                move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !dragging.get() {
                        return;
                    }
                    // The button was released somewhere we didn't see.
                    let released = event.pressed_button != Some(MouseButton::Left);
                    if released {
                        dragging.set(false);
                    }
                    let value = fraction(event.position);
                    let slide = if released { Slide::End } else { Slide::Move };
                    on_change(&SliderEvent { value, slide }, window, cx);
                }
            });

            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !dragging.get() {
                    return;
                }
                dragging.set(false);
                let value = fraction(event.position);
                on_change(
                    &SliderEvent {
                        value,
                        slide: Slide::End,
                    },
                    window,
                    cx,
                );
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Keep `mouse` where the mouse is along the slider, as `fraction` has
/// it, while it's over the slider or drags it, and nowhere otherwise.
/// Listening before the slide does, it hears the mouse after it, as
/// listeners hear the mouse from the last: by then, a slide let go has
/// ended.
fn follow_mouse(
    mouse: Entity<Option<f32>>,
    hitbox: Hitbox,
    dragging: Rc<Cell<bool>>,
    fraction: impl Fn(Point<Pixels>) -> f32 + 'static,
    window: &mut Window,
) {
    let follow = Rc::new(
        move |position: Option<Point<Pixels>>, window: &Window, cx: &mut App| {
            let at = position
                .filter(|_| hitbox.is_hovered(window) || dragging.get())
                .map(&fraction);
            mouse.update(cx, |mouse, cx| {
                if *mouse != at {
                    *mouse = at;
                    cx.notify();
                }
            });
        },
    );
    window.on_mouse_event({
        let follow = follow.clone();
        move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                follow(Some(event.position), window, cx);
            }
        }
    });
    window.on_mouse_event({
        let follow = follow.clone();
        move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                follow(Some(event.position), window, cx);
            }
        }
    });
    window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble {
            follow(None, window, cx);
        }
    });
}

#[cfg(test)]
#[path = "tests/slider.rs"]
mod tests;
