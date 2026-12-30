//! A channel for events, with a limit on the memory that it uses.
//!
//! A device can send more events than the program reads. There are four ways
//! to send an event:
//!
//! - [`Events::send`] discards the event while too many wait.
//! - [`Events::tell`] is for [`News`], which carries state. News never gets
//!   lost. News about a thing joins the news about the same thing that still
//!   waits, so a slow reader does not use more and more memory.
//! - [`Events::replace`] removes the events that the new one makes useless, and
//!   then does the same as `send`.
//! - [`Events::last`] sends the last event, which says how the source ended. It
//!   always arrives.

use std::collections::VecDeque;
use std::future::poll_fn;
use std::pin::Pin;
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Wake, Waker};
#[cfg(any(test, feature = "testing"))]
use std::thread::{self, Thread};
use std::time::Instant;

use futures_core::Stream;

use crate::clock::Clock;
use crate::lock;
use crate::sync::Stop;

/// The number of events that can wait, after which [`Events::send`] discards
/// new ones.
pub const MAX_WAITING: usize = 64;

/// An event that carries state, so it must not get lost.
pub trait News: Sized {
    /// Returns `true` if `other` is about the same thing, such as the same
    /// device.
    fn is_about_the_same(&self, other: &Self) -> bool;

    /// Joins this event with a newer event about the same thing.
    ///
    /// The result leads to the same state as both events, one after the other.
    /// Returns `None` if the newer event undoes this one.
    fn then(self, newer: Self) -> Option<Self>;
}

/// Whether events are sent and read.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Sending {
    Open,
    /// The receiver is closed or gone, so nothing sent is kept.
    Unheard,
    /// The last event was sent, or nothing is left to send any.
    Ended,
}

/// What the senders and the receiver share.
struct Waiting<T> {
    events: VecDeque<T>,
    sending: Sending,
    /// Woken for the next event, once the receiver found none.
    reader: Option<Waker>,
}

/// The events of one source, as its senders and its receiver change them.
struct Queue<T>(Mutex<Waiting<T>>);

impl<T> Queue<T> {
    fn new() -> Self {
        Self(Mutex::new(Waiting {
            events: VecDeque::new(),
            sending: Sending::Open,
            reader: None,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Waiting<T>> {
        lock(&self.0)
    }
}

/// Ends the events with the last of their senders.
struct Source<T>(Arc<Queue<T>>);

impl<T> Source<T> {
    fn end(&self) {
        let reader = {
            let mut waiting = self.0.lock();
            waiting.sending = Sending::Ended;
            waiting.reader.take()
        };
        wake(reader);
    }
}

impl<T> Drop for Source<T> {
    fn drop(&mut self) {
        self.end();
    }
}

/// The sending side of the channel. You can clone it.
///
/// After the last event, no more events are sent.
pub struct Events<T>(Arc<Source<T>>);

/// Creates a channel for events. The receiver ends after the last event, or
/// when all senders are gone.
pub fn events<T>() -> (Events<T>, Receiver<T>) {
    let queue = Arc::new(Queue::new());
    let source = Source(Arc::clone(&queue));
    (Events(Arc::new(source)), Receiver(queue))
}

/// Wake `reader`, if it waits: with the events let go of, as it reads them.
fn wake(reader: Option<Waker>) {
    if let Some(reader) = reader {
        reader.wake();
    }
}

impl<T> Events<T> {
    /// Have `change` add an event to those that wait, while they are sent and
    /// read, and wake the receiver. `change` gives back an event it discards,
    /// to be dropped once the lock is let go of. Whether it took it.
    fn add(&self, change: impl FnOnce(&mut VecDeque<T>) -> Option<T>) -> bool {
        let (discarded, reader) = {
            let mut waiting = (self.0.0).lock();
            if waiting.sending != Sending::Open {
                return false;
            }
            (change(&mut waiting.events), waiting.reader.take())
        };
        wake(reader);
        discarded.is_none()
    }

    /// Sends `event`.
    ///
    /// Returns `false` if the event was discarded. This happens when
    /// [`MAX_WAITING`] events wait, when the last event was already sent, or
    /// when the receiver is gone.
    pub fn send(&self, event: T) -> bool {
        self.add(|events| {
            if events.len() >= MAX_WAITING {
                return Some(event);
            }
            events.push_back(event);
            None
        })
    }

    /// Returns `true` if [`MAX_WAITING`] events wait, so that
    /// [`send`](Self::send) discards the next one.
    ///
    /// A source that must not lose an event, and is the only sender, can wait
    /// until this returns `false`.
    pub fn is_full(&self) -> bool {
        (self.0.0).lock().events.len() >= MAX_WAITING
    }

    /// Sends `news`, no matter how many events wait.
    ///
    /// If older news about the same thing still waits, both become one event,
    /// which takes the place of the older one. The number of events that wait
    /// is thus limited by the number of things that they are about.
    ///
    /// Returns `false` if the last event was already sent, or if the receiver
    /// is gone.
    pub fn tell(&self, news: T) -> bool
    where
        T: News,
    {
        self.add(|events| {
            let older = events
                .iter()
                .position(|waiting| waiting.is_about_the_same(&news));
            match older.and_then(|at| Some((at, events.remove(at)?))) {
                Some((at, older)) => {
                    if let Some(joined) = older.then(news) {
                        events.insert(at, joined);
                    }
                }
                None => events.push_back(news),
            }
            None
        })
    }

    /// Sends `event` in place of the waiting events for which `is_outdated`
    /// returns `true`.
    ///
    /// Use it for an event that makes older ones useless, such as a new
    /// position. Unlike [`tell`](Self::tell), this keeps the order of events
    /// about different things, because `event` always goes last.
    ///
    /// Returns `false` if the event was discarded, for the same reasons as
    /// [`send`](Self::send).
    pub fn replace(&self, event: T, is_outdated: impl Fn(&T) -> bool) -> bool {
        let mut outdated = VecDeque::new();
        self.add(|events| {
            let (old, kept) = std::mem::take(events).into_iter().partition(is_outdated);
            (outdated, *events) = (old, kept);
            if events.len() >= MAX_WAITING {
                return Some(event);
            }
            events.push_back(event);
            None
        })
    }

    /// Sends `event` as the last event, no matter how many events wait.
    ///
    /// Returns `false` if a last event was already sent, or if the receiver is
    /// gone.
    pub fn last(&self, event: T) -> bool {
        let reader = {
            let mut waiting = (self.0.0).lock();
            let before = waiting.sending;
            // At once with the event: once they ended (`ended`), it's there.
            waiting.sending = Sending::Ended;
            if before != Sending::Open {
                return false;
            }
            waiting.events.push_back(event);
            waiting.reader.take()
        };
        wake(reader);
        true
    }

    /// Ends the events without a last one. Events that wait are still
    /// received, and all that is sent later is discarded.
    pub fn end(&self) {
        self.0.end();
    }

    /// Returns `true` if the last event was sent, or if the events were
    /// [ended](Self::end).
    pub fn ended(&self) -> bool {
        (self.0.0).lock().sending == Sending::Ended
    }
}

impl<T> Clone for Events<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// The receiving side of the channel.
///
/// It is a [`Stream`] of the events.
pub struct Receiver<T>(Arc<Queue<T>>);

impl<T> Receiver<T> {
    /// Returns the next event that waits. This does not wait for one.
    ///
    /// # Errors
    ///
    /// Returns [`TryRecvError::Empty`] if no event waits, and
    /// [`TryRecvError::Disconnected`] if no more events come.
    pub fn try_recv(&mut self) -> Result<T, TryRecvError> {
        let mut waiting = self.0.lock();
        match waiting.events.pop_front() {
            Some(event) => Ok(event),
            None if waiting.sending != Sending::Open => Err(TryRecvError::Disconnected),
            None => Err(TryRecvError::Empty),
        }
    }

    /// Waits for the next event. Returns `None` if no more events come.
    pub async fn recv(&mut self) -> Option<T> {
        poll_fn(|context| self.poll(context)).await
    }

    /// Waits on this thread for the next event, until `clock` shows `until`.
    ///
    /// # Errors
    ///
    /// Returns [`RecvTimeoutError::Timeout`] if no event comes in time, and
    /// [`RecvTimeoutError::Disconnected`] if no more events come.
    pub fn recv_until(&mut self, until: Instant, clock: &Clock) -> Result<T, RecvTimeoutError> {
        // Whoever waits for the next event otherwise is told to look again
        // after, as this waits in its place.
        let before = self.0.lock().reader.take();
        let next = loop {
            let come = Arc::new(Come {
                stop: Stop::default(),
                clock: clock.clone(),
            });
            let waker = Waker::from(Arc::clone(&come));
            match self.poll(&Context::from_waker(&waker)) {
                Poll::Ready(Some(event)) => break Ok(event),
                Poll::Ready(None) => break Err(RecvTimeoutError::Disconnected),
                Poll::Pending if clock.now() >= until => break Err(RecvTimeoutError::Timeout),
                Poll::Pending => {
                    clock.wait_until(until, &come.stop);
                }
            }
        };
        wake(before);
        next
    }

    /// Closes the channel. What is sent from now on is discarded, and the
    /// sender learns this. Events that wait can still be received.
    pub fn close(&mut self) {
        let mut waiting = self.0.lock();
        if waiting.sending == Sending::Open {
            waiting.sending = Sending::Unheard;
        }
    }

    fn poll(&mut self, context: &Context<'_>) -> Poll<Option<T>> {
        let mut waiting = self.0.lock();
        match waiting.events.pop_front() {
            Some(event) => Poll::Ready(Some(event)),
            None if waiting.sending != Sending::Open => Poll::Ready(None),
            None => {
                waiting.reader = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }
}

impl<T> Stream for Receiver<T> {
    type Item = T;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<T>> {
        self.get_mut().poll(context)
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        // Let go of with the lock given back, as an event may hold a sender.
        self.close();
        let _unread = {
            let mut waiting = self.0.lock();
            waiting.reader = None;
            std::mem::take(&mut waiting.events)
        };
    }
}

/// Ends a wait on a clock as an event comes.
struct Come {
    stop: Stop,
    clock: Clock,
}

impl Wake for Come {
    fn wake(self: Arc<Self>) {
        self.stop.stop();
        self.clock.wake();
    }
}

/// Wakes the thread waiting for an event.
#[cfg(any(test, feature = "testing"))]
struct Unpark(Thread);

#[cfg(any(test, feature = "testing"))]
impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

/// Waits for the next event of `events` on this thread, without a time limit.
///
/// `events` is a [`Receiver`], or anything else that is a stream of events.
/// Returns `None` after the last event, or when all senders are gone.
#[cfg(any(test, feature = "testing"))]
pub fn wait<S: Stream + Unpin>(events: &mut S) -> Option<S::Item> {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    loop {
        match Pin::new(&mut *events).poll_next(&mut context) {
            Poll::Ready(event) => return event,
            // Woken as one comes, or for nothing, it looks again.
            Poll::Pending => thread::park(),
        }
    }
}

/// Waits for the first event of `events` that `wanted` accepts, and discards
/// the events before it.
///
/// There is no time limit. Returns `None` if the events end first.
#[cfg(any(test, feature = "testing"))]
pub fn wait_for<S: Stream + Unpin>(
    events: &mut S,
    mut wanted: impl FnMut(&S::Item) -> bool,
) -> Option<S::Item> {
    while let Some(event) = wait(events) {
        if wanted(&event) {
            return Some(event);
        }
    }
    None
}

#[cfg(test)]
#[path = "tests/events.rs"]
mod tests;
