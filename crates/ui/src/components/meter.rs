use std::ops::Range;

use gpui::prelude::*;
use gpui::{App, Hsla, Refineable, StyleRefinement, Window, div, relative};

use super::{ComponentSize, Sizable};
use crate::theme::Theme;
use crate::theme::controls::METER_HEIGHT;

/// A rounded bar that is filled from the left to show a value from 0 to 1.
///
/// It can show the level of a sound, for example. The track of a
/// [`Slider`](super::Slider) is also a meter. The bar fills the available
/// width if you do not set a width. Styles that you set replace the styles of
/// the bar.
#[derive(IntoElement)]
pub struct Meter {
    value: f32,
    /// What's loaded, from 0 to 1, and its color.
    loaded: Option<(Range<f32>, Hsla)>,
    track: Option<Hsla>,
    fill: Option<Hsla>,
    /// How far it's over full, from 0 to 1, and the color of that.
    over: Option<(f32, Hsla)>,
    size: ComponentSize,
    style: StyleRefinement,
}

impl Meter {
    /// Creates a bar for a value from 0 to 1. Values outside this range are
    /// clamped.
    pub fn new(value: f32) -> Self {
        Self {
            value,
            loaded: None,
            track: None,
            fill: None,
            over: None,
            size: ComponentSize::Medium,
            style: StyleRefinement::default(),
        }
    }

    /// Marks a part of the bar as loaded, such as the buffered part of a
    /// stream.
    ///
    /// `loaded` is a range from 0 to 1. The part is drawn in `color`, over the
    /// bar and under the fill.
    pub fn loaded(mut self, loaded: Range<f32>, color: Hsla) -> Self {
        self.loaded = Some((loaded, color));
        self
    }

    /// Sets the color of the bar behind the fill. The default is
    /// [`Theme::track`].
    pub fn track(mut self, color: Hsla) -> Self {
        self.track = Some(color);
        self
    }

    /// Sets the color of the fill. The default is [`Theme::accent`].
    pub fn fill(mut self, color: Hsla) -> Self {
        self.fill = Some(color);
        self
    }

    /// Shows how far a value is above 1, such as a volume above 100%.
    ///
    /// The bar is filled again from the left, up to `over`, in `color`. Values
    /// from 0 to 1 show; larger ones are clamped.
    pub fn over(mut self, over: f32, color: Hsla) -> Self {
        self.over = Some((over, color));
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
        let over = (self.over).filter(|(over, _)| *over > 0.0);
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
            )
            .children(over.map(|(over, color)| {
                div()
                    .debug_selector(|| "over".into())
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(relative(over.min(1.0)))
                    .rounded_full()
                    .bg(color)
            }));
        meter.style().refine(&self.style);
        meter
    }
}
