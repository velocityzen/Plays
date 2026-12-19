//! Plays: a window's renderer asks its layer for drawables on a thread of
//! its own, and a frame waits for one at most `DRAWABLE_WAIT` (see
//! PLAYS.md).

use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

/// How long a frame waits for a drawable before it's left out, the
/// screen not having let one go: three frames at 60 Hz. While the screen
/// takes frames, one comes within a frame.
const DRAWABLE_WAIT: Duration = Duration::from_millis(50);

/// Asks the layer for drawables on a thread of its own. With every
/// drawable holding a frame the screen hasn't taken, `nextDrawable` blocks
/// until it takes one: up to a second for a window just gone under
/// another, before macOS says it's covered and gpui stops drawing it.
/// Asked on the main thread, that held up all else the app does there.
pub(crate) struct DrawableAsker<D = metal::MetalDrawable> {
    ask: Arc<dyn Fn() -> Option<D> + Send + Sync>,
    asks: mpsc::Sender<()>,
    answers: mpsc::Receiver<Option<D>>,
    /// Whether an earlier frame's ask is unanswered.
    asked: bool,
}

/// No drawable came in time for the frame.
pub(crate) struct Late;

impl DrawableAsker {
    pub(crate) fn for_layer(layer: metal::MetalLayer) -> Self {
        Self::new(move || {
            objc::rc::autoreleasepool(|| layer.next_drawable().map(ToOwned::to_owned))
        })
    }
}

impl<D: Send + 'static> DrawableAsker<D> {
    /// One asking with `ask`, which may block until there's one to give.
    fn new(ask: impl Fn() -> Option<D> + Send + Sync + 'static) -> Self {
        let ask = Arc::new(ask);
        let (asks, asked) = mpsc::channel::<()>();
        let (answer, answers) = mpsc::channel();
        let asking = ask.clone();
        let started = std::thread::Builder::new()
            .name("drawables".into())
            .spawn(move || {
                for () in asked {
                    if answer.send(asking()).is_err() {
                        break;
                    }
                }
            });
        // Without it, the main thread asks, as gpui did.
        if let Err(error) = started {
            log::error!("failed to start asking for drawables: {error}");
        }
        Self {
            ask,
            asks,
            answers,
            asked: false,
        }
    }

    /// A drawable for this frame, or none, the layer failing to make one;
    /// or `Late`, the screen letting none go in `DRAWABLE_WAIT`, or since
    /// an earlier frame asked.
    pub(crate) fn next(&mut self) -> Result<Option<D>, Late> {
        if self.asked {
            // That frame's answer is let go: it may be for another size.
            match self.answers.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return Err(Late),
                _ => self.asked = false,
            }
        }
        if self.asks.send(()).is_err() {
            return Ok((self.ask)());
        }
        match self.answers.recv_timeout(DRAWABLE_WAIT) {
            Ok(drawable) => Ok(drawable),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.asked = true;
                Err(Late)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok((self.ask)()),
        }
    }
}

#[cfg(test)]
#[path = "tests/drawables.rs"]
mod tests;
