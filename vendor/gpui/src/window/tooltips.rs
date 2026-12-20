//! Plays: tooltips placed by the element they're for, rather than the
//! mouse, and fading in as they show and out once they go, over the times
//! the app sets (see PLAYS.md).

use crate::{
    AnyElement, AnyView, App, AvailableSpace, Bounds, Element, Pixels, Size, Window, point, px,
};
use std::{
    cmp,
    time::{Duration, Instant},
};

/// How far a tooltip keeps from the element it's for, under or over
/// it, and from the window's sides.
const TOOLTIP_GAP: Pixels = px(8.);

/// Where a tooltip of `size` goes for the element at `anchor`:
/// centered under it, or over it where there's no room under it but is
/// over it, kept `TOOLTIP_GAP` from it and inside the window across.
pub(super) fn anchored_tooltip_bounds(
    anchor: Bounds<Pixels>,
    size: Size<Pixels>,
    window: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let below = anchor.bottom() + TOOLTIP_GAP;
    let above = anchor.top() - TOOLTIP_GAP - size.height;
    let y = if below + size.height > window.bottom() && above >= window.top() {
        above
    } else {
        below
    };
    let x = anchor.center().x - size.width / 2.;
    let most = window.right() - TOOLTIP_GAP - size.width;
    let x = cmp::max(window.left() + TOOLTIP_GAP, cmp::min(x, most));
    Bounds::new(point(x, y), size)
}

/// The tooltip last shown, fading in as it shows and out once it
/// goes, where it was, as the app's `tooltip_fades` said as it set off.
pub(super) struct TooltipFade {
    view: AnyView,
    bounds: Bounds<Pixels>,
    /// Whether it's fading in or out, from how far in it was as it set off
    /// that way, and when, and how long all the way would take.
    shown: bool,
    from: f32,
    since: Instant,
    over: Duration,
}

impl TooltipFade {
    /// How far in it is at `now`, from 0 (gone) to 1.
    fn opacity(&self, now: Instant) -> f32 {
        let step = if self.over.is_zero() {
            1.
        } else {
            now.saturating_duration_since(self.since).as_secs_f32() / self.over.as_secs_f32()
        };
        if self.shown {
            (self.from + step).min(1.)
        } else {
            (self.from - step).max(0.)
        }
    }
}

impl Window {
    /// The tooltip to paint this frame, the one asked for, or the last
    /// one fading out where it was, and how far in it is.
    pub(super) fn prepaint_tooltip(&mut self, cx: &mut App) -> Option<(AnyElement, f32)> {
        let (fades, now) = (cx.tooltip_fades, cx.background_executor().now());
        let element = match self.prepaint_requested_tooltip(cx) {
            Some((element, view, bounds)) => {
                // Shown already, it carries on fading in; not, it sets off.
                let (from, since, over) = match &self.tooltip_fade {
                    Some(fade) if fade.shown => (fade.from, fade.since, fade.over),
                    _ => (0., now, fades.0),
                };
                self.tooltip_fade = Some(TooltipFade {
                    view,
                    bounds,
                    shown: true,
                    from,
                    since,
                    over,
                });
                element
            }
            None => {
                let fade = self.tooltip_fade.as_mut()?;
                if fade.shown {
                    fade.from = fade.opacity(now);
                    fade.shown = false;
                    fade.since = now;
                    fade.over = fades.1;
                }
                if fade.opacity(now) == 0. {
                    self.tooltip_fade = None;
                    return None;
                }
                let (view, origin) = (fade.view.clone(), fade.bounds.origin);
                let mut element = view.into_any();
                element.layout_as_root(AvailableSpace::min_size(), self, cx);
                self.with_absolute_element_offset(origin, |window| element.prepaint(window, cx));
                element
            }
        };
        let fade = self.tooltip_fade.as_ref()?;
        let opacity = fade.opacity(now);
        if opacity < 1. || !fade.shown {
            self.on_next_frame(|window, _| window.refresh());
        }
        Some((element, opacity))
    }
}

impl App {
    /// How long a tooltip takes to fade in as it shows, and out
    /// once it goes, from as far as it got; none (at once) unless set.
    pub fn set_tooltip_fades(&mut self, fade_in: Duration, fade_out: Duration) {
        self.tooltip_fades = (fade_in, fade_out);
    }

    /// How long a tooltip takes to fade in, and out, as set.
    pub fn tooltip_fades(&self) -> (Duration, Duration) {
        self.tooltip_fades
    }
}

#[cfg(test)]
#[path = "tests/tooltips.rs"]
mod tests;
