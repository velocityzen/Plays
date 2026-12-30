//! The parts that the sessions of all protocols have in common.
//!
//! `Core` keeps the session of the protocol crate until it is stopped, and
//! collects its events. It remembers how the session ended. Where a crate
//! gives the events apart from the session, `Told` puts both together.
//! `Playback` is for a device that must get the media again to play it after
//! its end. It remembers the state of the playback, and where to start again.

use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::{Stream, StreamExt as _};
use network::events::Receiver;

use super::target::{Error, State};

/// A protocol's session with a device, as its crate has it: a stream of
/// what it says as it goes.
pub(super) trait Remote: Stream + Unpin {
    type Error;

    /// How the session ended, where `event` says it did.
    fn ended(event: &Self::Item) -> Option<Error>;

    /// What went wrong, as the block is told: `None` where it's that the
    /// session ended, which its events say how.
    fn failed(err: Self::Error) -> Option<Error>;

    /// Stop playing, and end the session.
    fn end(self);
}

/// A session with what it says, which its crate gives apart from it.
pub(super) struct Told<S, E> {
    session: S,
    events: Receiver<E>,
}

impl<S, E> Told<S, E> {
    pub(super) fn new((session, events): (S, Receiver<E>)) -> Self {
        Self { session, events }
    }

    /// The session, what it says heard no more.
    pub(super) fn into_session(self) -> S {
        self.session
    }
}

impl<S, E> Deref for Told<S, E> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.session
    }
}

impl<S, E> DerefMut for Told<S, E> {
    fn deref_mut(&mut self) -> &mut S {
        &mut self.session
    }
}

impl<S: Unpin, E> Stream for Told<S, E> {
    type Item = E;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<E>> {
        self.events.poll_next_unpin(context)
    }
}

/// A device's session, as each protocol's adapter keeps it.
pub(super) struct Core<R: Remote> {
    /// Until stopped.
    remote: Option<R>,
    /// What it said, but how it ended, not yet taken in.
    said: VecDeque<R::Item>,
    /// How it ended there, once it said.
    ended: Option<Error>,
}

impl<R: Remote> Core<R> {
    pub(super) fn new(remote: R) -> Self {
        Self {
            remote: Some(remote),
            said: VecDeque::new(),
            ended: None,
        }
    }

    /// The protocol's session, until stopped.
    pub(super) fn remote(&mut self) -> Result<&mut R, Error> {
        self.remote.as_mut().ok_or(Error::Gone)
    }

    /// The protocol's session, unless it ended there or was stopped.
    pub(super) fn live(&mut self) -> Result<&mut R, Error> {
        match self.over() {
            Some(over) => Err(over),
            None => self.remote(),
        }
    }

    /// Have it do `command`, unless it ended there or was stopped.
    pub(super) fn tell<T>(
        &mut self,
        command: impl FnOnce(&mut R) -> Result<T, R::Error>,
    ) -> Result<T, Error> {
        let told = command(self.live()?);
        told.map_err(|err| self.failed(err))
    }

    /// What it said next since last asked, but how it ended, which is kept.
    pub(super) fn heard(&mut self) -> Option<R::Item> {
        self.hear();
        self.said.pop_front()
    }

    fn hear(&mut self) {
        while let Some(event) = self.next_said() {
            match R::ended(&event) {
                Some(ended) => self.ended = Some(ended),
                None => self.said.push_back(event),
            }
        }
    }

    /// What it said next, if anything yet.
    fn next_said(&mut self) -> Option<R::Item> {
        let mut context = Context::from_waker(waker());
        match self.remote.as_mut()?.poll_next_unpin(&mut context) {
            Poll::Ready(event) => event,
            Poll::Pending => None,
        }
    }

    /// How the session ended there, if it said by now.
    pub(super) fn over(&mut self) -> Option<Error> {
        self.hear();
        self.ended.clone()
    }

    /// What went wrong, as the block is told: a session that ended says
    /// how.
    pub(super) fn failed(&mut self, err: R::Error) -> Error {
        R::failed(err).unwrap_or_else(|| self.over().unwrap_or(Error::Gone))
    }

    /// Stop it, which ends the session.
    pub(super) fn stop(&mut self) {
        self.hear();
        if let Some(remote) = self.remote.take() {
            remote.end();
        }
    }

    /// End the session without stopping what plays.
    pub(super) fn let_go(&mut self) {
        self.remote = None;
    }
}

/// Woken as a session says more: nothing is, as each is asked every so
/// often.
#[cfg(not(test))]
fn waker() -> &'static std::task::Waker {
    std::task::Waker::noop()
}

/// Woken as a session says more once all it said is heard: that's a change,
/// which a test waiting for what the device says looks again at.
#[cfg(test)]
fn waker() -> &'static std::task::Waker {
    use std::sync::{Arc, LazyLock};
    use std::task::{Wake, Waker};

    struct Changed;
    impl Wake for Changed {
        fn wake(self: Arc<Self>) {
            crate::testing::changed();
        }
    }
    static CHANGED: LazyLock<Waker> = LazyLock::new(|| Waker::from(Arc::new(Changed)));
    &CHANGED
}

/// Where a device is with what it was given, as told and as heard: once it
/// has played it to the end, it's given it again to play it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Playback {
    /// Told to play.
    Playing,
    /// Told to pause, or given it not to play.
    Paused,
    /// Played to the end, and sent since to `start_over`, if anywhere, to
    /// play from there.
    Finished { start_over: Option<f64> },
}

impl Playback {
    /// Given it anew, played as `play` says.
    pub(super) fn given(play: bool) -> Self {
        if play { Self::Playing } else { Self::Paused }
    }

    pub(super) fn is_finished(self) -> bool {
        matches!(self, Self::Finished { .. })
    }

    /// Told to play, which what it played to the end does once given
    /// again.
    pub(super) fn play(&mut self) {
        if !self.is_finished() {
            *self = Self::Playing;
        }
    }

    /// Heard to have played to the end: where it was sent since stays.
    pub(super) fn finish(&mut self) {
        if !self.is_finished() {
            *self = Self::Finished { start_over: None };
        }
    }

    /// Where it plays from given it again, once it played to the end.
    pub(super) fn start_over(self) -> Option<f64> {
        match self {
            Self::Finished { start_over } => Some(start_over.unwrap_or(0.0)),
            Self::Playing | Self::Paused => None,
        }
    }

    /// What it's doing, as the block is told, once it played to the end at
    /// `end`: paused where it was sent since, else ended there.
    pub(super) fn at_end(self, end: f64) -> Option<(State, f64)> {
        match self {
            Self::Finished {
                start_over: Some(time),
            } => Some((State::Paused, time)),
            Self::Finished { start_over: None } => Some((State::Ended, end)),
            Self::Playing | Self::Paused => None,
        }
    }
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
