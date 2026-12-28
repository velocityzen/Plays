use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{App, Axis, ElementId, Hsla, Pixels, Window, div, relative};

use super::slider::{ChangeHandler, SliderEvent, arrows, drag_area};
use super::{ComponentSize, Sizable};
use crate::focus::{self, KeyFocus};
use crate::theme::Theme;
use crate::theme::controls::{
    FADER_HEIGHT, METER_HEIGHT, SLIDER_HEIGHT, SLIDER_KNOB, SLIDER_KNOB_DRAGGED, SLIDER_NOTCH,
};

/// A vertical slider for a gain, from 0 at its lower end to 1 at its upper end.
///
/// The middle of the track is no gain. It has a notch, and the track is filled
/// between it and the knob. During a drag, the fader follows the mouse, also
/// outside its bounds. A double click puts it back in the middle.
///
/// In a window with keyboard navigation, each arrow key changes the value by
/// 0.05.
#[derive(IntoElement)]
pub struct Fader {
    id: ElementId,
    value: f32,
    dragging: Rc<Cell<bool>>,
    fill: Option<Hsla>,
    /// How near the middle the mouse lands it there.
    snap: Pixels,
    grows: bool,
    size: ComponentSize,
    on_change: Option<ChangeHandler>,
}

/// Where the notch is: in the middle.
const MIDDLE: f32 = 0.5;

impl Fader {
    /// Creates a fader of the medium size. A `value` outside the range from 0
    /// to 1 is clamped.
    ///
    /// The fader sets `dragging` to `true` during a drag. Store `dragging` in
    /// the view, because it must live longer than one frame.
    pub fn new(id: impl Into<ElementId>, value: f32, dragging: Rc<Cell<bool>>) -> Self {
        Self {
            id: id.into(),
            value,
            dragging,
            fill: None,
            snap: Pixels::ZERO,
            grows: false,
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

    /// Makes the fader snap to its middle if the mouse is at most `within`
    /// from it.
    pub fn snap(mut self, within: Pixels) -> Self {
        self.snap = within;
        self
    }

    /// Makes the fader take the spare height of the flex column that it is in.
    ///
    /// It is never shorter than the height of its size, which is its height
    /// without this.
    pub fn grow(mut self) -> Self {
        self.grows = true;
        self
    }

    /// Sets the function to call when the user changes the value.
    ///
    /// It is called when a drag starts, moves and ends, when an arrow key
    /// changes the value, and when a double click resets it.
    pub fn on_change(
        mut self,
        handler: impl Fn(&SliderEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Sizable for Fader {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for Fader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let fill = self.fill.unwrap_or(theme.accent);
        let value = self.value.clamp(0.0, 1.0);
        let on_change = self.on_change.unwrap_or_else(|| Rc::new(|_, _, _| {}));
        let stop = focus::tab_stop_handle(self.id.clone(), window, cx);
        let ringed = (stop.as_ref()).is_some_and(|stop| focus::shows_ring(stop, window, cx));
        let arrows = arrows(value, on_change.clone());
        let (width, bar) = (self.size.pick(SLIDER_HEIGHT), self.size.pick(METER_HEIGHT));
        // The knob's center travels between half its resting size from either
        // end; dragged, it grows about that center.
        let inset = self.size.pick(SLIDER_KNOB) / 2.;
        let knob = self.size.pick(if self.dragging.get() {
            SLIDER_KNOB_DRAGGED
        } else {
            SLIDER_KNOB
        });
        let (low, high) = (value.min(MIDDLE), value.max(MIDDLE));
        let stripe = || div().absolute().left((width - bar) / 2.).w(bar);
        // Tests find it and its knob by names made from its id.
        let selector = self.id.clone();
        div()
            .id(self.id)
            .debug_selector(|| selector.to_string())
            .relative()
            .flex_none()
            .w(width)
            .h(self.size.pick(FADER_HEIGHT))
            .when(self.grows, |this| this.flex_grow())
            .child(stripe().top_0().bottom_0().rounded_full().bg(theme.track))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(inset)
                    .bottom(inset)
                    .child(
                        stripe()
                            .bottom(relative(low))
                            .h(relative(high - low))
                            .bg(fill),
                    )
                    .child(
                        stripe()
                            .bottom(relative(MIDDLE))
                            .mb(-SLIDER_NOTCH / 2.)
                            .h(SLIDER_NOTCH)
                            .bg(theme.background),
                    )
                    .child(
                        div()
                            .debug_selector(|| format!("{selector}-knob"))
                            .absolute()
                            .left((width - knob) / 2.)
                            .bottom(relative(value))
                            .mb(-knob / 2.)
                            .size(knob)
                            .rounded_full()
                            .bg(fill)
                            .when(ringed, |this| {
                                this.child(focus::ring(knob / 2., window, cx))
                            }),
                    ),
            )
            .child(drag_area(
                Axis::Vertical,
                inset,
                Some((vec![MIDDLE], self.snap)),
                (self.dragging, None),
                Some(MIDDLE),
                None,
                on_change,
            ))
            .when(stop.is_some(), |this| this.on_key_down(arrows))
            .key_focus(stop.as_ref(), None, window, cx)
    }
}

#[cfg(test)]
#[path = "tests/fader.rs"]
mod tests;
