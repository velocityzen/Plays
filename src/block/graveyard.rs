//! Pictures that are no longer on screen, which are kept for a moment before
//! they are released.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{BackgroundExecutor, Window};

use crate::hooks::Unhooked;
use media::Picture;

/// A place where pictures wait after they leave the screen.
///
/// The GPU can still use a picture for a few display frames. The wait keeps
/// the texture or the buffer of the picture unchanged until then. It is
/// measured with the clock of the UI (`ui::now`).
#[derive(Clone)]
pub struct Graveyard {
    buried: Rc<RefCell<Vec<Buried>>>,
    /// Where the UI runs, whose time a test moves on.
    executor: BackgroundExecutor,
    /// What a test sees of it: nothing outside tests.
    hooks: Hooked,
}

/// A retired frame and when it went off screen.
type Buried = (Picture, Instant);

const RELEASE_DELAY: Duration = Duration::from_millis(60);

impl Graveyard {
    /// Creates an empty graveyard. It uses the time of the UI that runs on
    /// `executor`.
    pub fn new(executor: &BackgroundExecutor) -> Self {
        Self {
            buried: Rc::default(),
            executor: executor.clone(),
            hooks: Hooked::default(),
        }
    }

    /// The UI's time.
    fn now(&self) -> Instant {
        Hooked::now(&self.executor)
    }

    /// Adds a picture that left the screen.
    pub fn bury(&self, picture: Picture) {
        let now = self.now();
        self.buried.borrow_mut().push((picture, now));
    }

    /// Takes `image` out of the graveyard, because it is drawn again. It then
    /// stays in the texture atlas of gpui.
    pub fn unbury(&self, image: gpui::ImageId) {
        (self.buried.borrow_mut()).retain(
            |(picture, _)| !matches!(picture, Picture::Image(buried) if buried.id == image),
        );
    }

    /// Releases the pictures that have waited long enough. Returns `true` if
    /// any pictures are left.
    pub fn collect(&self, window: &mut Window) -> bool {
        let now = self.now();
        let mut pictures = self.buried.borrow_mut();
        pictures.retain(|(picture, buried)| {
            let expired = now.saturating_duration_since(*buried) >= RELEASE_DELAY;
            // Images live in gpui's texture atlas until dropped from it;
            // surfaces only need their last reference to go.
            if expired && let Picture::Image(image) = picture {
                self.hooks.dropping(image.id);
                let _ = window.drop_image(image.clone());
            }
            !expired
        });
        !pictures.is_empty()
    }
}

/// The hooks a graveyard calls: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a graveyard tells a test, and asks of it.
trait Hooks {
    /// The UI's time, where `executor` runs it: the system's.
    fn now(_executor: &BackgroundExecutor) -> Instant {
        Instant::now()
    }

    /// `image` is dropped from gpui's atlas.
    fn dropping(&self, _image: gpui::ImageId) {}
}

#[cfg(test)]
#[path = "tests/graveyard_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/graveyard.rs"]
mod tests;
