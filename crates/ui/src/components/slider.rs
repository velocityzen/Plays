use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Axis, Bounds, Corner, CursorStyle, DispatchPhase, Div, ElementId, Entity,
    Hitbox, HitboxBehavior, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Window, anchored, canvas, deferred,
    div, px, relative,
};

use super::slider_effects::{SliderEffects, render_effects};
use super::slider_part::{
    Part, PartDrag, PartEvent, PartHandler, Sizes, bright, dot_area, render_dots, render_stretch,
};
use super::slider_wave::{Bend, Track, render_bent};
use super::{ComponentSize, Meter, Panel, Sizable};
use crate::focus::{self, KeyFocus};
use crate::theme::controls::{
    METER_HEIGHT, SLIDER_DOT, SLIDER_DOT_DRAGGED, SLIDER_HEIGHT, SLIDER_KNOB, SLIDER_KNOB_DRAGGED,
    SLIDER_MIN_WIDTH, SLIDER_NOTCH, SLIDER_OVER_TIP_GAP, SLIDER_TIP_GAP,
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
    /// The user released the mouse button, moved the slider with an arrow key,
    /// or clicked a dot of its part.
    End,
}

/// A change that a slider reports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderEvent {
    /// The new value, from 0 to 1.
    pub value: f32,
    /// The phase of the change.
    pub slide: Slide,
}

pub(super) type ChangeHandler = Rc<dyn Fn(&SliderEvent, &mut Window, &mut App) + 'static>;

/// How far an arrow moves a slider, from 0 to 1.
const KEY_STEP: f32 = 0.05;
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
    /// Where the filled part of the track starts, from 0 to 1.
    zero: Option<f32>,
    /// What's loaded, from 0 to 1.
    loaded: Option<Range<f32>>,
    /// Where notches are cut across the track, from 0 to 1.
    notches: Vec<f32>,
    /// Points from 0 to 1, and how near one the mouse lands it on the point.
    snap: Option<(Vec<f32>, Pixels)>,
    /// Where a part of the track marked starts and ends, from 0 to 1.
    part: Part,
    /// The part is only marked, and does nothing now.
    part_dimmed: bool,
    /// The drag of its ends, and who hears of it.
    part_drag: Option<(PartDrag, PartHandler)>,
    effects: Option<SliderEffects>,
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
            zero: None,
            loaded: None,
            notches: Vec::new(),
            snap: None,
            part: Part::default(),
            part_dimmed: false,
            part_drag: None,
            effects: None,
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

    /// Fills the track between `zero` and the knob, and not from the left end.
    ///
    /// Use it for a value that can be negative, such as a gain in decibels.
    /// `zero` is from 0 to 1. A [`part`](Self::part) takes precedence.
    pub fn zero(mut self, zero: f32) -> Self {
        self.zero = Some(zero);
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

    /// Makes the slider snap to `points`, which are from 0 to 1.
    ///
    /// If the mouse is at most `within` from a point, the value and the tip
    /// are exactly those of the point.
    pub fn snap(mut self, points: Vec<f32>, within: Pixels) -> Self {
        self.snap = Some((points, within));
        self
    }

    /// Marks a part of the track, such as the part of a video that repeats.
    ///
    /// `start` and `end` are from 0 to 1. Each has a dot on the track, unless
    /// it is `None`. With both, the track between them is brighter, and the
    /// filled part starts at `start`, not at the left end of the track.
    pub fn part(mut self, start: Option<f32>, end: Option<f32>) -> Self {
        self.part = (start, end);
        self
    }

    /// Dims the dots of the [`part`](Self::part), and draws the track as if
    /// no part was marked.
    ///
    /// Use it while the part has no effect. The user can still drag the dots.
    pub fn part_dimmed(mut self, dimmed: bool) -> Self {
        self.part_dimmed = dimmed;
        self
    }

    /// Lets the user drag the dots of the [`part`](Self::part), and sets the
    /// function to call when they do.
    ///
    /// Store `drag` in the view, because it must live longer than one frame.
    /// A click on a dot does not call the function. It moves the knob to the
    /// dot. A drag ends if the slider is drawn without the dot.
    pub fn on_part_change(
        mut self,
        drag: PartDrag,
        handler: impl Fn(&PartEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.part_drag = Some((drag, Rc::new(handler)));
        self
    }

    /// Shows the sparkles and the waves of `effects` on the track.
    pub fn effects(mut self, effects: SliderEffects) -> Self {
        self.effects = Some(effects);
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
        // The knob's center travels between half its resting size from
        // either end; dragged, it grows about that center.
        let inset = size.pick(SLIDER_KNOB) / 2.;
        let dots = Sizes {
            height: size.pick(SLIDER_HEIGHT),
            bar: size.pick(METER_HEIGHT),
            dot: size.pick(SLIDER_DOT),
            dot_dragged: size.pick(SLIDER_DOT_DRAGGED),
        };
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
        let part_drag = self.part_drag.as_ref().map(|(drag, _)| drag.clone());
        let held = part_drag.as_ref().and_then(|drag| drag.held(self.part));
        let tip = self.tip.zip(mouse.as_ref()).and_then(|(tip, mouse)| {
            // Of the dot it drags, wherever that stops.
            let at = held.or(*mouse.read(cx))?;
            tip(at).map(|text| (at, text))
        });
        let over_tip = (self.over_tip)
            .zip(tip.as_ref())
            .and_then(|(over_tip, &(at, _))| over_tip(at, window, cx));

        // Tests find a slider by its id, and its knob and tip by names
        // made from it, which only test builds make.
        let selector = self.id.clone();
        let track = Track {
            track: theme.track,
            loaded: self.loaded,
            value: (value, fill),
            zero: self.zero,
            notches: (self.notches, theme.background),
            part: bright(self.part, theme.text).filter(|_| !self.part_dimmed),
        };
        let dot_color = if self.part_dimmed {
            theme.text_muted
        } else {
            theme.text
        };
        let bend = (self.effects.as_ref()).and_then(|effects| effects.bend(crate::now(cx)));
        let dot_area = (self.part_drag)
            .filter(|_| self.part != Part::default())
            .map(|drag| {
                let knob = (value, knob / 2.);
                dot_area(self.part, drag, inset, knob, on_change.clone())
            });
        div()
            .id(self.id)
            .debug_selector(|| selector.to_string())
            .relative()
            .flex()
            .items_center()
            .h(dots.height)
            .w_full()
            .min_w(SLIDER_MIN_WIDTH)
            .children(render_track(track, bend, inset, dots, size))
            .children((self.effects).map(|effects| {
                render_effects(effects, inset, dots.dot, [theme.accent, theme.text])
            }))
            .child(
                over_travel(inset)
                    .child(render_dots(self.part, part_drag.as_ref(), dots, dot_color))
                    .child(
                        render_knob(value, knob, dots.height, fill)
                            .debug_selector(|| format!("{selector}-knob"))
                            .when(ringed, |this| {
                                this.child(focus::ring(knob / 2., window, cx))
                            }),
                    )
                    .when_some(tip, |this, (at, text)| {
                        this.child(render_tip(text, over_tip, at, &selector))
                    }),
            )
            .child(drag_area(
                Axis::Horizontal,
                inset,
                self.snap,
                (dragging, part_drag),
                None,
                mouse,
                on_change,
            ))
            // Over the slide's, so a press on a dot is the dot's.
            .children(dot_area)
            .when(stop.is_some(), |this| this.on_key_down(arrows))
            .key_focus(stop.as_ref(), None, window, cx)
    }
}

/// The area over a slider that its knob's center goes along, `inset` from
/// either end, for what's placed by a value.
fn over_travel(inset: Pixels) -> Div {
    div().absolute().top_0().bottom_0().left(inset).right(inset)
}

/// The `track` of a slider: elements at rest, and drawn as one while a wave
/// bends it.
fn render_track(
    track: Track,
    bend: Option<Bend>,
    inset: Pixels,
    sizes: Sizes,
    size: ComponentSize,
) -> Vec<AnyElement> {
    if let Some(bend) = bend {
        return vec![render_bent(track, bend, inset, sizes.bar).into_any_element()];
    }
    let (value, fill) = track.value;
    let filled = track.filled();
    let (notches, gap) = track.notches;
    // The meter fills from its left end, so a fill from elsewhere is over it.
    let meter = Meter::new(if filled.is_some() { 0.0 } else { value })
        .track(track.track)
        // Over the track, so as bright again.
        .when_some(track.loaded, |meter, part| meter.loaded(part, track.track))
        .fill(fill)
        .with_size(size);
    let filled = filled.filter(|filled| filled.start < filled.end);
    let over = over_travel(inset)
        .children(filled.map(|filled| render_stretch("filled", filled, sizes, fill)))
        .children(render_notches(&notches, sizes, gap))
        .children((track.part).map(|(part, color)| render_stretch("part", part, sizes, color)));
    vec![meter.into_any_element(), over.into_any_element()]
}

/// A gap in the track at each of `notches`, from 0 to 1, in `color`.
fn render_notches(notches: &[f32], sizes: Sizes, color: Hsla) -> impl Iterator<Item = Div> {
    let Sizes { height, bar, .. } = sizes;
    notches.iter().enumerate().map(move |(index, &at)| {
        div()
            .debug_selector(move || format!("notch-{index}"))
            .absolute()
            .top((height - bar) / 2.)
            .left(relative(at.clamp(0.0, 1.0)))
            .ml(-SLIDER_NOTCH / 2.)
            .w(SLIDER_NOTCH)
            .h(bar)
            .bg(color)
    })
}

/// The knob of a slider as high as `height`, `width` wide, its center at
/// `value`, in `color`.
fn render_knob(value: f32, width: Pixels, height: Pixels, color: Hsla) -> Div {
    div()
        .absolute()
        .top((height - width) / 2.)
        .left(relative(value))
        .ml(-width / 2.)
        .size(width)
        .rounded_full()
        .bg(color)
}

/// What an arrow does to a slider at `value`: moves it a step, ← or ↓
/// down and → or ↑ up, as far as its ends, and lets go there.
pub(super) fn arrows(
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

/// `value` on the one of `points` nearest it within `within`, all from 0 to
/// 1, if any is: the first of two as near.
fn snapped(value: f32, points: &[f32], within: f32) -> f32 {
    let distance = |point: f32| (point - value).abs();
    points
        .iter()
        .copied()
        .filter(|&point| distance(point) <= within)
        .reduce(|nearest, point| {
            if distance(point) < distance(nearest) {
                point
            } else {
                nearest
            }
        })
        .unwrap_or(value)
}

/// Where the center of a slider's knob goes, from one end to the other.
#[derive(Clone, Copy)]
pub(super) struct Travel {
    left: Pixels,
    width: Pixels,
}

impl Travel {
    /// Between `inset` from either end of `bounds`.
    pub(super) fn within(bounds: Bounds<Pixels>, inset: Pixels) -> Self {
        Self::along(Axis::Horizontal, bounds, inset)
    }

    /// Between `inset` from either end of `bounds`, to the right or up.
    fn along(axis: Axis, bounds: Bounds<Pixels>, inset: Pixels) -> Self {
        let (from, length) = match axis {
            Axis::Horizontal => (bounds.origin, bounds.size.width),
            Axis::Vertical => (bounds.bottom_left(), bounds.size.height),
        };
        Self {
            left: place(axis, from) + inset,
            width: (length - inset * 2.).max(px(0.)),
        }
    }

    /// The value with the knob's center at `x`, from 0 to 1.
    pub(super) fn value(self, x: Pixels) -> f32 {
        if self.width <= px(0.) {
            return 0.0;
        }
        ((x - self.left) / self.width).clamp(0.0, 1.0)
    }

    /// Where the knob's center is at `value`, from 0 to 1.
    pub(super) fn x(self, value: f32) -> Pixels {
        self.left + self.width * value
    }
}

/// How far `position` is along `axis`, which goes to the right or up.
fn place(axis: Axis, position: Point<Pixels>) -> Pixels {
    match axis {
        Axis::Horizontal => position.x,
        Axis::Vertical => -position.y,
    }
}

/// Where the mouse drags the slider along `axis`: a press on it starts a slide, which
/// follows the mouse wherever it goes until the button is let go. With
/// `snap`, some points and how near, the mouse near a point is on it. With
/// `reset`, a double click sets that value, and starts no slide. The tip
/// follows a drag of a dot too.
pub(super) fn drag_area(
    axis: Axis,
    inset: Pixels,
    snap: Option<(Vec<f32>, Pixels)>,
    (dragging, part_drag): (Rc<Cell<bool>>, Option<PartDrag>),
    reset: Option<f32>,
    mouse: Option<Entity<Option<f32>>>,
    on_change: ChangeHandler,
) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
            // Where the knob's center would be under the mouse.
            let travel = Travel::along(axis, bounds, inset);
            let fraction = Rc::new(move |position: Point<Pixels>| -> f32 {
                let value = travel.value(place(axis, position));
                match &snap {
                    Some((points, within)) if travel.width > px(0.) => {
                        snapped(value, points, *within / travel.width)
                    }
                    _ => value,
                }
            });
            if let Some(mouse) = mouse {
                let fraction = fraction.clone();
                let dragging = dragging.clone();
                let drags =
                    move || dragging.get() || part_drag.as_ref().is_some_and(PartDrag::is_dragging);
                follow_mouse(
                    mouse,
                    hitbox.clone(),
                    drags,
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
                    cx.stop_propagation();
                    let (value, slide) = match reset {
                        Some(value) if event.click_count > 1 => (value, Slide::End),
                        _ => (fraction(event.position), Slide::Start),
                    };
                    dragging.set(slide == Slide::Start);
                    on_change(&SliderEvent { value, slide }, window, cx);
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
/// it, while it's over the slider or `drags` it, and nowhere otherwise.
/// Listening before the slide does, it hears the mouse after it, as
/// listeners hear the mouse from the last: by then, a slide let go has
/// ended.
fn follow_mouse(
    mouse: Entity<Option<f32>>,
    hitbox: Hitbox,
    drags: impl Fn() -> bool + 'static,
    fraction: impl Fn(Point<Pixels>) -> f32 + 'static,
    window: &mut Window,
) {
    let follow = Rc::new(
        move |position: Option<Point<Pixels>>, window: &Window, cx: &mut App| {
            let at = position
                .filter(|_| hitbox.is_hovered(window) || drags())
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
