use gpui::prelude::*;
use gpui::{App, DefiniteLength, Hsla, SharedString, Window, svg};

use super::{ComponentSize, Sizable};
use crate::theme::{Theme, controls};

/// An icon from the assets of the app, drawn in one color.
#[derive(IntoElement)]
pub struct Icon {
    name: SharedString,
    size: DefiniteLength,
    color: Option<Hsla>,
    selector: Option<&'static str>,
}

impl Icon {
    /// Creates an icon of the medium size.
    ///
    /// `name` is the name of the file without its extension. The icon is the
    /// asset `icons/{name}.svg`.
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            size: ComponentSize::Medium.pick(controls::ICON).into(),
            color: None,
            selector: None,
        }
    }

    /// Sets another size than the three sizes of [`Sizable`].
    ///
    /// The size can also be a part of the size of the parent, with
    /// `gpui::relative`.
    pub fn size(mut self, size: impl Into<DefiniteLength>) -> Self {
        self.size = size.into();
        self
    }

    /// Sets the color. The default is the text color of the theme.
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    /// Sets the debug selector, by which tests find the icon.
    pub fn debug_selector(mut self, selector: &'static str) -> Self {
        self.selector = Some(selector);
        self
    }
}

impl Sizable for Icon {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size.pick(controls::ICON).into();
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.color.unwrap_or_else(|| Theme::get(window, cx).text);
        svg()
            .path(SharedString::from(format!("icons/{}.svg", self.name)))
            .flex_none()
            .size(self.size)
            .text_color(color)
            .when_some(self.selector, |icon, selector| {
                icon.debug_selector(|| selector.into())
            })
    }
}
