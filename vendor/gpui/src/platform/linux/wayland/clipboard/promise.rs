//! Plays: a picture offered to other programs before it's ready. A program
//! that asks for it waits.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use calloop::LoopHandle;
use parking_lot::Mutex;
use wayland_client::protocol::wl_data_source::WlDataSource;

use super::send_down;
use crate::{ClipboardPromise, Image, WaylandClientStatePtr};

/// What a data source gives, once it's there.
#[derive(Clone)]
pub(crate) struct Promised(Arc<Mutex<State>>);

enum State {
    /// The programs that asked for it.
    Awaited(Vec<OwnedFd>),
    Kept(Vec<u8>),
    /// It never comes.
    Broken,
}

impl Promised {
    pub(crate) fn new() -> Self {
        Self(Arc::new(Mutex::new(State::Awaited(Vec::new()))))
    }

    /// Sends it down `fd`, at once or when it's there. If it never comes, `fd`
    /// is closed.
    pub(crate) fn send<D>(&self, loop_handle: &LoopHandle<'_, D>, fd: OwnedFd) {
        match &mut *self.0.lock() {
            State::Awaited(asking) => asking.push(fd),
            State::Kept(bytes) => send(loop_handle, fd, bytes.clone()),
            State::Broken => {}
        }
    }

    fn keep<D>(&self, loop_handle: &LoopHandle<'_, D>, bytes: Vec<u8>) {
        let before = std::mem::replace(&mut *self.0.lock(), State::Kept(bytes.clone()));
        if let State::Awaited(asking) = before {
            for fd in asking {
                send(loop_handle, fd, bytes.clone());
            }
        }
    }

    /// Closes the pipes of the programs that wait for it, if it isn't there.
    /// Returns whether it isn't.
    fn break_off(&self) -> bool {
        let mut state = self.0.lock();
        let awaited = matches!(*state, State::Awaited(_));
        if awaited {
            *state = State::Broken;
        }
        awaited
    }
}

fn send<D>(loop_handle: &LoopHandle<'_, D>, fd: OwnedFd, bytes: Vec<u8>) {
    if let Err(err) = send_down(loop_handle, fd, bytes) {
        log::error!("error sending a picture from the clipboard: {err:?}");
    }
}

/// The side of the app that has the picture. `source` offers it.
pub(crate) fn promise(
    promised: Promised,
    source: WlDataSource,
    loop_handle: LoopHandle<'static, WaylandClientStatePtr>,
) -> ClipboardPromise {
    let promise = Promise { promised, source };
    ClipboardPromise::new(move |image: Image| promise.promised.keep(&loop_handle, image.bytes))
}

struct Promise {
    promised: Promised,
    source: WlDataSource,
}

impl Drop for Promise {
    fn drop(&mut self) {
        if self.promised.break_off() {
            self.source.destroy();
        }
    }
}

#[cfg(test)]
#[path = "tests/promise.rs"]
mod tests;
