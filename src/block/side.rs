//! A window of its own that a block opens beside its video, one of a kind
//! at a time: its console window, or its playlist window. Only these
//! methods change which is open: one that closes is forgotten only if it
//! is the one open, not one closed before another took its place.

use gpui::{Render, WindowHandle};

pub(in crate::block) struct Side<V: 'static> {
    /// The one open.
    open: Option<WindowHandle<V>>,
}

impl<V: 'static + Render> Side<V> {
    /// None open.
    pub(in crate::block) fn new() -> Self {
        Self { open: None }
    }

    /// The one open.
    pub(in crate::block) fn open(&self) -> Option<WindowHandle<V>> {
        self.open
    }

    pub(in crate::block) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// `handle` opened: it's the one open now.
    pub(in crate::block) fn opened(&mut self, handle: WindowHandle<V>) {
        self.open = Some(handle);
    }

    /// `handle` closed: unless another took its place, none is open.
    /// Whether it was the one open.
    pub(in crate::block) fn closed(&mut self, handle: WindowHandle<V>) -> bool {
        let was = self.open == Some(handle);
        if was {
            self.open = None;
        }
        was
    }
}

#[cfg(test)]
#[path = "tests/side.rs"]
mod tests;
