//! A test's reads of a text field: whether it hides its text, and where
//! its line was last drawn.

use gpui::Pixels;

use super::TextInput;

impl TextInput {
    /// Whether it hides its text.
    pub fn is_masked(&self) -> bool {
        self.masked
    }

    /// Where its line's baseline was last drawn, as its line puts it, for
    /// tests to line things up with it.
    pub(crate) fn baseline(&self) -> Option<Pixels> {
        let (bounds, layout) = self.last_bounds.zip(self.last_layout.as_ref())?;
        let (_, line) = layout.lines.first()?;
        let padding_top = (layout.line_height - line.ascent - line.descent) / 2.;
        Some(bounds.top() + padding_top + line.ascent)
    }

    /// How far its lines are scrolled up, as last drawn.
    pub(crate) fn scrolled(&self) -> Pixels {
        self.scroll_y
    }
}
