use std::ops::Range;

use gpui::prelude::*;
use gpui::{App, Hsla, Refineable, StyleRefinement, Window, div, relative};

use super::{ComponentSize, Sizable};
use crate::theme::Theme;
use crate::theme::controls::METER_HEIGHT;

/// A rounded bar filled from the left to show a value from 0 to 1, such as
/// a sound's level; a slider's track is one. It is as wide as it can be
/// unless it is given a width; styles set on it win over its own.
#[derive(IntoElement)]
pub struct Meter {
    value: f32,
    /// What's loaded, from 0 to 1, and its color.
    loaded: Option<(Range<f32>, Hsla)>,
    track: Option<Hsla>,
    fill: Option<Hsla>,
    size: ComponentSize,
    style: StyleRefinement,
}

impl Meter {
    pub fn new(value: f32) -> Self {
        Self {
            value,
            loaded: None,
            track: None,
            fill: None,
            size: ComponentSize::Medium,
            style: StyleRefinement::default(),
        }
    }

    /// The part of the bar that's loaded, from 0 to 1, under the fill, and
    /// its color over the bar's.
    pub fn loaded(mut self, loaded: Range<f32>, color: Hsla) -> Self {
        self.loaded = Some((loaded, color));
        self
    }

    /// The color of the bar behind the fill; defaults to the theme's track.
    pub fn track(mut self, color: Hsla) -> Self {
        self.track = Some(color);
        self
    }

    /// The fill's color; defaults to the accent.
    pub fn fill(mut self, color: Hsla) -> Self {
        self.fill = Some(color);
        self
    }
}

impl Sizable for Meter {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl Styled for Meter {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Meter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let loaded = (self.loaded)
            .map(|(loaded, color)| {
                let (from, to) = (loaded.start.clamp(0.0, 1.0), loaded.end.clamp(0.0, 1.0));
                (from, to, color)
            })
            .filter(|(from, to, _)| from < to);
        let mut meter = div()
            .relative()
            .w_full()
            .h(self.size.pick(METER_HEIGHT))
            .rounded_full()
            .bg(self.track.unwrap_or(theme.track))
            .children(loaded.map(|(from, to, color)| {
                div()
                    .debug_selector(|| "loaded".into())
                    .absolute()
                    .h_full()
                    .left(relative(from))
                    .w(relative(to - from))
                    .rounded_full()
                    .bg(color)
            }))
            .child(
                div()
                    .h_full()
                    .w(relative(self.value.clamp(0.0, 1.0)))
                    .rounded_full()
                    .bg(self.fill.unwrap_or(theme.accent)),
            );
        meter.style().refine(&self.style);
        meter
    }
}
