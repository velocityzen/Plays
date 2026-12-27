//! The marked part of a slider: a dot at each end, which the user can drag,
//! and a brighter track between them.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, CursorStyle, DispatchPhase, Hitbox, HitboxBehavior, Hsla, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Window, canvas, div, point, px, relative, size,
};

use super::slider::{ChangeHandler, Slide, SliderEvent, Travel};
use crate::theme::controls::SLIDER_DOT_REACH;

/// How much brighter a part marked is than the rest of the track.
const PART_OPACITY: f32 = 0.35;
/// How far the mouse moves before it drags a dot: less is a click on it.
const DRAG_STARTS: Pixels = px(2.);

/// Where the marked part of a slider starts and ends, from 0 to 1, each if
/// it's set.
pub(super) type Part = (Option<f32>, Option<f32>);

/// An end of the marked part of a slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartEnd {
    /// The dot on the left.
    Start,
    /// The dot on the right.
    End,
}

/// A change to the marked part that a slider reports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartEvent {
    /// The dot that the user drags.
    pub end: PartEnd,
    /// The new value of the dot, from 0 to 1. The slider does not keep the
    /// two dots in order, so the function that gets the event does. If it
    /// makes them change places, it calls [`PartDrag::switch_ends`].
    pub value: f32,
    /// The phase of the change.
    pub slide: Slide,
}

pub(super) type PartHandler = Rc<dyn Fn(&PartEvent, &mut Window, &mut App) + 'static>;

/// The drag of a dot of a slider.
///
/// Store it in the view, because it must live longer than one frame.
#[derive(Clone, Default)]
pub struct PartDrag(Rc<Cell<Option<Grab>>>);

impl PartDrag {
    /// Returns `true` while the user holds a dot.
    pub fn is_dragging(&self) -> bool {
        self.0.get().is_some()
    }

    /// Makes the user hold the other dot, without the end of the drag.
    ///
    /// Call it when a dot was dragged past the other one, and the two changed
    /// places. It does nothing without a drag.
    pub fn switch_ends(&self) {
        let switched = self.0.get().map(|grab| Grab {
            end: match grab.end {
                PartEnd::Start => PartEnd::End,
                PartEnd::End => PartEnd::Start,
            },
            ..grab
        });
        self.0.set(switched);
    }

    /// Whether the dot held is `end`.
    fn holds(&self, end: PartEnd) -> bool {
        self.0.get().is_some_and(|grab| grab.end == end)
    }

    /// The value of the dot held, one of `part`. One that's no longer there
    /// is let go, as a part cleared during a drag has nothing to drag.
    pub(super) fn held(&self, (start, end): Part) -> Option<f32> {
        let held = self.0.get().and_then(|grab| match grab.end {
            PartEnd::Start => start,
            PartEnd::End => end,
        });
        if held.is_none() {
            self.0.set(None);
        }
        held
    }
}

/// A dot held by the mouse.
#[derive(Clone, Copy)]
struct Grab {
    end: PartEnd,
    /// Where along the slider the mouse took it.
    from: Pixels,
    /// How far right of its center that was, which stays so.
    off_center: Pixels,
    /// It was dragged, not only pressed.
    moves: bool,
}

/// How high a slider and its track are, and how wide its dots, at rest and
/// dragged.
#[derive(Clone, Copy)]
pub(super) struct Sizes {
    pub height: Pixels,
    pub bar: Pixels,
    pub dot: Pixels,
    pub dot_dragged: Pixels,
}

/// The track between `start` and `end`, if it has both, and what makes it
/// brighter in the color of the `text`.
pub(super) fn bright((start, end): Part, text: Hsla) -> Option<(Range<f32>, Hsla)> {
    let start = start?.clamp(0.0, 1.0);
    Some((start..end?.clamp(start, 1.0), text.opacity(PART_OPACITY)))
}

/// The track `along` a stretch of it, from 0 to 1, in `color`. Tests find it
/// by its `name`.
pub(super) fn render_stretch(
    name: &'static str,
    along: Range<f32>,
    sizes: Sizes,
    color: Hsla,
) -> impl IntoElement {
    div()
        .debug_selector(move || name.into())
        .absolute()
        .top((sizes.height - sizes.bar) / 2.)
        .left(relative(along.start))
        .w(relative(along.end - along.start))
        .h(sizes.bar)
        .bg(color)
}

/// A dot at `start` and one at `end`, each if it's set, the one that `drag`
/// holds larger.
pub(super) fn render_dots(
    (start, end): Part,
    drag: Option<&PartDrag>,
    sizes: Sizes,
    color: Hsla,
) -> impl IntoElement {
    let dot = |name: &'static str, which: PartEnd, at: f32| {
        let held = drag.is_some_and(|drag| drag.holds(which));
        let width = if held { sizes.dot_dragged } else { sizes.dot };
        div()
            .debug_selector(move || name.into())
            .absolute()
            .top((sizes.height - width) / 2.)
            .left(relative(at))
            .ml(-width / 2.)
            .size(width)
            .rounded_full()
            .bg(color)
    };
    let start = start.map(|start| start.clamp(0.0, 1.0));
    let end = end.map(|end| end.clamp(start.unwrap_or(0.0), 1.0));
    div()
        .absolute()
        .size_full()
        .children(start.map(|start| dot("part-start", PartEnd::Start, start)))
        .children(end.map(|end| dot("part-end", PartEnd::End, end)))
}

/// The dot that a press at `mouse` takes, and its center, each of `dots`
/// with its own: the nearest within `reach`, and of two in one place, the
/// one on the side of the mouse. None where the mouse is on the `knob`, by
/// its center and radius, as that lies over them.
fn taken(
    mouse: Pixels,
    dots: &[(PartEnd, Pixels)],
    knob: (Pixels, Pixels),
    reach: Pixels,
) -> Option<(PartEnd, Pixels)> {
    let (center, radius) = knob;
    if (mouse - center).abs() <= radius {
        return None;
    }
    let far = |at: Pixels| (mouse - at).abs();
    let near = dots.iter().filter(|&&(_, at)| far(at) <= reach);
    near.reduce(|nearest, dot| {
        let closer = far(dot.1) < far(nearest.1);
        let beside = far(dot.1) == far(nearest.1) && mouse > dot.1;
        if closer || beside { dot } else { nearest }
    })
    .copied()
}

/// Where the mouse drags the dots of a `part`, whose centers go between
/// `inset` from either end: over the slider's own area, so it hears the
/// mouse first. The `knob`, by its value and radius, lies over them. A dot
/// that is only clicked moves the knob to it, as `on_change` hears.
pub(super) fn dot_area(
    (start, end): Part,
    (drag, on_part): (PartDrag, PartHandler),
    inset: Pixels,
    knob: (f32, Pixels),
    on_change: ChangeHandler,
) -> impl IntoElement {
    let reach = SLIDER_DOT_REACH;
    let ends = [(PartEnd::Start, start), (PartEnd::End, end)];
    let values: Vec<(PartEnd, f32)> = (ends.into_iter())
        .filter_map(|(end, at)| Some((end, at?.clamp(0.0, 1.0))))
        .collect();
    let areas = values.clone();
    canvas(
        move |bounds, window, _| -> Vec<Hitbox> {
            let travel = Travel::within(bounds, inset);
            (areas.iter())
                .map(|&(_, at)| {
                    let origin = point(travel.x(at) - reach, bounds.top());
                    let area = gpui::bounds(origin, size(reach * 2., bounds.size.height));
                    window.insert_hitbox(area, HitboxBehavior::Normal)
                })
                .collect()
        },
        move |bounds, hitboxes, window, _| {
            let travel = Travel::within(bounds, inset);
            let centers: Vec<(PartEnd, Pixels)> = (values.into_iter())
                .map(|(end, at)| (end, travel.x(at)))
                .collect();
            let (knob, radius) = knob;
            let knob = (travel.x(knob), radius);
            let taken = move |mouse: Pixels| taken(mouse, &centers, knob, reach);
            if drag.is_dragging() || taken(window.mouse_position().x).is_some() {
                for hitbox in &hitboxes {
                    window.set_cursor_style(CursorStyle::ResizeLeftRight, hitbox);
                }
            }
            press(drag.clone(), taken, hitboxes, window);
            follow(drag, (start, end), (on_part, on_change), travel, window);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Hold the dot that a press of the mouse on one of `hitboxes` has `taken`.
fn press(
    drag: PartDrag,
    taken: impl Fn(Pixels) -> Option<(PartEnd, Pixels)> + 'static,
    hitboxes: Vec<Hitbox>,
    window: &mut Window,
) {
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble
            || event.button != MouseButton::Left
            || !hitboxes.iter().any(|hitbox| hitbox.is_hovered(window))
        {
            return;
        }
        let mouse = event.position.x;
        let Some((end, center)) = taken(mouse) else {
            return;
        };
        drag.0.set(Some(Grab {
            end,
            from: mouse,
            off_center: mouse - center,
            moves: false,
        }));
        cx.stop_propagation();
        window.refresh();
    });
}

/// Have the dot held, one of `part`, follow the mouse until the button is
/// let go. Only clicked, the knob goes to the dot's own value, which one
/// worked out from where it's drawn can be a hair beside.
fn follow(
    drag: PartDrag,
    part: Part,
    (on_part, on_change): (PartHandler, ChangeHandler),
    travel: Travel,
    window: &mut Window,
) {
    let moved = Rc::new(
        move |mouse: Pixels, released: bool, window: &mut Window, cx: &mut App| {
            let Some(mut grab) = drag.0.get() else {
                return;
            };
            let clicked = drag.held(part).filter(|_| released);
            let starts = !grab.moves && (mouse - grab.from).abs() > DRAG_STARTS;
            grab.moves |= starts;
            drag.0.set((!released).then_some(grab));
            let value = travel.value(mouse - grab.off_center);
            let slide = match (released, starts) {
                (true, _) => Slide::End,
                (false, true) => Slide::Start,
                (false, false) => Slide::Move,
            };
            if grab.moves {
                let end = grab.end;
                on_part(&PartEvent { end, value, slide }, window, cx);
            } else if let Some(value) = clicked {
                let value = value.clamp(0.0, 1.0);
                on_change(&SliderEvent { value, slide }, window, cx);
            }
            window.refresh();
        },
    );
    window.on_mouse_event({
        let moved = moved.clone();
        move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                // The button was released somewhere we didn't see.
                let released = event.pressed_button != Some(MouseButton::Left);
                moved(event.position.x, released, window, cx);
            }
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble {
            moved(event.position.x, true, window, cx);
        }
    });
}

#[cfg(test)]
#[path = "tests/slider_part.rs"]
mod tests;
