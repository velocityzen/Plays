//! Plays: what's dragged, as a `T`, in the app and in a window, for a
//! view to show where it was dragged from, or lay itself out for a drag
//! over it.

use crate::{App, Window};

impl App {
    /// What's being dragged, if it's a `T`: for the element it was
    /// dragged from to show it gone while it is.
    pub fn active_drag_value<T: 'static>(&self) -> Option<&T> {
        self.active_drag
            .as_ref()
            .and_then(|drag| drag.value.downcast_ref::<T>())
    }
}

impl Window {
    /// What's dragged in this window, if it's a `T`: none while
    /// something's dragged in another. For a window laid out for a drag
    /// over it, as an element's `drag_over` styles apply only as it paints.
    pub fn active_drag_value<'a, T: 'static>(&self, cx: &'a App) -> Option<&'a T> {
        cx.active_drag
            .as_ref()
            .filter(|drag| drag.window == self.handle.window_id())
            .and_then(|drag| drag.value.downcast_ref::<T>())
    }
}

#[cfg(test)]
#[path = "tests/drag_value.rs"]
mod tests;
