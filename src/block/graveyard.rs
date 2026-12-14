//! Frames that went off screen, kept a moment before they are released.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{BackgroundExecutor, Window};

use crate::media::Picture;

/// Frames that were on screen wait here for a few display frames before they
/// are released, so a frame still in flight on the GPU keeps its texture (or,
/// for a surface, its buffer isn't refilled with a newer frame). The time
/// they wait is the UI's (`ui::now`).
#[derive(Clone)]
pub struct Graveyard {
    buried: Rc<RefCell<Vec<Buried>>>,
    /// Where a test's UI reads the time, which it moves on.
    #[cfg(test)]
    executor: BackgroundExecutor,
    /// The images dropped from gpui's atlas so far, for tests to see.
    #[cfg(test)]
    dropped: Rc<RefCell<Vec<gpui::ImageId>>>,
}

/// A retired frame and when it went off screen.
type Buried = (Picture, Instant);

const RELEASE_DELAY: Duration = Duration::from_millis(60);

impl Graveyard {
    /// Empty, waiting by the time of the UI on `executor`.
    pub fn new(executor: &BackgroundExecutor) -> Self {
        #[cfg(not(test))]
        let _ = executor;
        Self {
            buried: Rc::default(),
            #[cfg(test)]
            executor: executor.clone(),
            #[cfg(test)]
            dropped: Rc::default(),
        }
    }

    /// The UI's time: in the app, the system's.
    #[cfg(not(test))]
    fn now(&self) -> Instant {
        Instant::now()
    }

    /// The UI's time: in a test, its executor's.
    #[cfg(test)]
    fn now(&self) -> Instant {
        self.executor.now()
    }

    pub fn bury(&self, picture: Picture) {
        let now = self.now();
        self.buried.borrow_mut().push((picture, now));
    }

    /// Keep `image` in gpui's atlas, buried but drawn again before it
    /// went.
    pub fn unbury(&self, image: gpui::ImageId) {
        (self.buried.borrow_mut()).retain(
            |(picture, _)| !matches!(picture, Picture::Image(buried) if buried.id == image),
        );
    }

    /// Release frames that have been off screen long enough. Returns whether any are left.
    pub fn collect(&self, window: &mut Window) -> bool {
        let now = self.now();
        let mut pictures = self.buried.borrow_mut();
        pictures.retain(|(picture, buried)| {
            let expired = now.saturating_duration_since(*buried) >= RELEASE_DELAY;
            // Images live in gpui's texture atlas until dropped from it;
            // surfaces only need their last reference to go.
            if expired && let Picture::Image(image) = picture {
                #[cfg(test)]
                self.dropped.borrow_mut().push(image.id);
                let _ = window.drop_image(image.clone());
            }
            !expired
        });
        !pictures.is_empty()
    }

    /// The images dropped from gpui's atlas so far.
    #[cfg(test)]
    pub fn dropped(&self) -> Vec<gpui::ImageId> {
        self.dropped.borrow().clone()
    }

    /// The images waiting to be dropped from it.
    #[cfg(test)]
    pub fn buried(&self) -> Vec<gpui::ImageId> {
        (self.buried.borrow().iter())
            .filter_map(|(picture, _)| match picture {
                Picture::Image(image) => Some(image.id),
                Picture::Frame(_) => None,
            })
            .collect()
    }
}
