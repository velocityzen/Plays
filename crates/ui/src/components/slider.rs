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
use crate::theme::{Theme, menu, overlay};

/// Where a drag is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slide {
    Start,
    Move,
    End,
}

/// What a slider reports while it is dragged.
#[derive(Clone, Copy, Debug)]
pub struct SliderEvent {
    /// From 0 to 1.
    pub value: f32,
    pub slide: Slide,
}

type ChangeHandler = Rc<dyn Fn(&SliderEvent, &mut Window, &mut App) + 'static>;

/// How far an arrow moves a slider, from 0 to 1.
const KEY_STEP: f32 = 0.05;
type Tip = Box<dyn Fn(f32) -> Option<SharedString> + 'static>;
type OverTip = Box<dyn Fn(f32, &mut Window, &mut App) -> Option<AnyElement> + 'static>;

/// A horizontal 0..1 slider that keeps tracking the mouse while dragging,
/// even outside its own bounds. Its knob stays within the track, so at
/// either end it lines up with what is above or below the slider.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    value: f32,
    dragging: Rc<Cell<bool>>,
    overlay: bool,
    fill: Option<Hsla>,
    /// What's loaded, from 0 to 1.
    loaded: Option<Range<f32>>,
    /// Where notches are cut across the track, from 0 to 1.
    notches: Vec<f32>,
    /// How near a notch the mouse lands it on the notch.
    snap: Option<Pixels>,
    tip: Option<Tip>,
    over_tip: Option<OverTip>,
    size: ComponentSize,
    on_change: Option<ChangeHandler>,
}

impl Slider {
    /// `dragging` is set while the slider is dragged; it must live as long as
    /// the view, which can also read it.
    pub fn new(id: impl Into<ElementId>, value: f32, dragging: Rc<Cell<bool>>) -> Self {
        Self {
            id: id.into(),
            value,
            dragging,
            overlay: false,
            fill: None,
            loaded: None,
            notches: Vec::new(),
            snap: None,
            tip: None,
            over_tip: None,
            size: ComponentSize::Medium,
            on_change: None,
        }
    }

    /// Colors for drawing over video, which is dark in both themes.
    pub fn overlay(mut self) -> Self {
        self.overlay = true;
        self
    }

    /// The color of the part of the track up to the knob.
    pub fn fill(mut self, color: Hsla) -> Self {
        self.fill = Some(color);
        self
    }

    /// The part of the track that's loaded, from 0 to 1, as of a stream:
    /// brighter than the rest.
    pub fn loaded(mut self, loaded: Range<f32>) -> Self {
        self.loaded = Some(loaded);
        self
    }

    /// Notches cut across the track at these points, from 0 to 1, as where
    /// a chapter starts; they line up with the knob there.
    pub fn notches(mut self, notches: Vec<f32>) -> Self {
        self.notches = notches;
        self
    }

    /// Pressed or dragged within `within` of a notch, it's on the notch:
    /// the knob lands on it, and the tip is of it.
    pub fn snap(mut self, within: Pixels) -> Self {
        self.snap = Some(within);
        self
    }

    /// A tip over the point the mouse is at while it's over the slider or
    /// drags it: what `tip` says of that point, from 0 to 1, if anything.
    pub fn tip(mut self, tip: impl Fn(f32) -> Option<SharedString> + 'static) -> Self {
        self.tip = Some(Box::new(tip));
        self
    }

    /// What shows over the tip, centered, for the point it's of: what
    /// `over_tip` makes for that point, from 0 to 1, if anything.
    pub fn over_tip(
        mut self,
        over_tip: impl Fn(f32, &mut Window, &mut App) -> Option<AnyElement> + 'static,
    ) -> Self {
        self.over_tip = Some(Box::new(over_tip));
        self
    }

    /// Called when a drag starts, moves and ends.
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

/// The colors a slider is drawn in.
struct Colors {
    track: Hsla,
    /// What's loaded, over the track.
    loaded: Hsla,
    fill: Hsla,
    knob: Hsla,
    notch: Hsla,
}

impl Colors {
    /// Over video, as `overlay` says, or in the `theme`.
    fn of(overlay: bool, theme: &Theme) -> Self {
        if overlay {
            Self {
                track: overlay::track(),
                loaded: overlay::loaded(),
                fill: overlay::text(),
                knob: overlay::text(),
                notch: overlay::notch(),
            }
        } else {
            Self {
                track: theme.track,
                loaded: theme.track,
                fill: theme.accent,
                knob: theme.accent,
                notch: theme.background,
            }
        }
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let colors = Colors::of(self.overlay, &theme);
        let fill = self.fill.unwrap_or(colors.fill);
        let value = self.value.clamp(0.0, 1.0);
        let dragging = self.dragging;
        // A tab stop where it changes something, an arrow moving it a step
        // and letting go there, as a drag does.
        let stop = self
            .on_change
            .is_some()
            .then(|| focus::stop(self.id.clone(), window, cx))
            .flatten();
        let on_change = self.on_change.unwrap_or_else(|| Rc::new(|_, _, _| {}));
        let ringed = stop
            .as_ref()
            .is_some_and(|stop| focus::ringed(stop, window, cx));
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
                    .when_some(self.loaded, |meter, part| meter.loaded(part, colors.loaded))
                    .track(colors.track)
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
                            .bg(colors.notch)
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
                            .bg(colors.knob)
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
