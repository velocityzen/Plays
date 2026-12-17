//! A test's hooks into a graveyard: the UI's time, which the test moves
//! on, and the images dropped from gpui's atlas, for it to see.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use gpui::BackgroundExecutor;

use super::{Graveyard, Hooks};
use crate::media::Picture;

/// A test's hooks: the images dropped so far, shared by its clones.
#[derive(Clone, Default)]
pub(crate) struct Hooked {
    dropped: Rc<RefCell<Vec<gpui::ImageId>>>,
}

impl Hooks for Hooked {
    /// The executor's, which the test moves on.
    fn now(executor: &BackgroundExecutor) -> Instant {
        executor.now()
    }

    /// Noted, for `dropped`.
    fn dropping(&self, image: gpui::ImageId) {
        self.dropped.borrow_mut().push(image);
    }
}

impl Graveyard {
    /// The images dropped from gpui's atlas so far.
    pub fn dropped(&self) -> Vec<gpui::ImageId> {
        self.hooks.dropped.borrow().clone()
    }

    /// The images waiting to be dropped from it.
    pub fn buried(&self) -> Vec<gpui::ImageId> {
        (self.buried.borrow().iter())
            .filter_map(|(picture, _)| match picture {
                Picture::Image(image) => Some(image.id),
                Picture::Frame(_) => None,
            })
            .collect()
    }
}
