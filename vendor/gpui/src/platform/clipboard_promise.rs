//! Plays: a picture that the clipboard gets once it's ready.

use crate::Image;

/// A picture that is on its way to the clipboard. See
/// [`App::promise_to_clipboard`](crate::App::promise_to_clipboard).
///
/// If this is dropped, no picture comes.
pub struct ClipboardPromise(Box<dyn FnOnce(Image)>);

impl ClipboardPromise {
    pub(crate) fn new(keep: impl FnOnce(Image) + 'static) -> Self {
        Self(Box::new(keep))
    }

    /// Puts `image` on the clipboard. It has the format that was promised.
    pub fn keep(self, image: Image) {
        (self.0)(image)
    }
}
