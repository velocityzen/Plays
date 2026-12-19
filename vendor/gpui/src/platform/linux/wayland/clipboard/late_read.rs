//! Plays: a read of the clipboard that gave up waiting for its owner goes
//! on on the event loop, and its offer isn't read again till it ends, so an
//! owner that never answers costs one wait, and what it sends late is what
//! the next read gets (see PLAYS.md).

use std::{cell::RefCell, rc::Rc};

use calloop::{LoopHandle, PostAction, RegistrationToken};
use filedescriptor::FileDescriptor;
use wayland_client::Connection;

use super::{Contents, DataOffer, OfferRead, ReceiveData};
use crate::{ClipboardItem, platform::linux::platform::read_ready};

/// A read of an offer that gave up waiting for its owner, its pipe
/// left on the event loop to take what the owner sends late.
pub(super) struct LateRead {
    token: RegistrationToken,
    contents: Contents,
    state: Rc<RefCell<Late>>,
}

/// Where a `LateRead` is.
#[derive(Debug, PartialEq)]
enum Late {
    Reading,
    Read(Vec<u8>),
    Failed,
}

impl LateRead {
    /// Reads on from `fd`, after `read`, on `loop_handle`'s loop.
    fn start<D>(
        loop_handle: &LoopHandle<'static, D>,
        fd: FileDescriptor,
        mut read: Vec<u8>,
        contents: Contents,
    ) -> Option<Self> {
        let state = Rc::new(RefCell::new(Late::Reading));
        let token = loop_handle
            .insert_source(
                calloop::generic::Generic::new(fd, calloop::Interest::READ, calloop::Mode::Level),
                {
                    let state = state.clone();
                    move |_, fd, _| {
                        // SAFETY: the pipe is only read, never replaced or
                        // dropped here, so the loop's registration of it holds.
                        let fd = unsafe { fd.get_mut() };
                        let ended = match read_ready(fd, &mut read) {
                            Ok(false) => return Ok(PostAction::Continue),
                            Ok(true) => Late::Read(std::mem::take(&mut read)),
                            Err(err) => {
                                log::error!("error reading clipboard pipe: {err:?}");
                                Late::Failed
                            }
                        };
                        *state.borrow_mut() = ended;
                        Ok(PostAction::Remove)
                    }
                },
            )
            .map_err(|err| log::error!("error reading clipboard pipe: {:?}", err.error))
            .ok()?;
        Some(Self {
            token,
            contents,
            state,
        })
    }

    /// Stops reading, unless it's done.
    pub(super) fn cancel<D>(self, loop_handle: &LoopHandle<'static, D>) {
        if *self.state.borrow() == Late::Reading {
            loop_handle.remove(self.token);
        }
    }
}

/// `offer`'s item, as upstream read it, but a read that gives up
/// waiting for the owner goes on on the event loop, in `late`, and `offer`
/// isn't read again till it ends: an owner that never answers costs one
/// wait, and what one sends late is what a read after gets.
pub(super) fn read_offer<T: ReceiveData, D>(
    connection: &Connection,
    loop_handle: &LoopHandle<'static, D>,
    offer: &DataOffer<T>,
    late: &mut Option<LateRead>,
) -> Option<ClipboardItem> {
    if let Some(reading) = late.take() {
        match reading.state.replace(Late::Reading) {
            Late::Reading => {
                *late = Some(reading);
                return None;
            }
            Late::Read(bytes) => {
                if let Some(item) = reading.contents.item(bytes) {
                    return Some(item);
                }
            }
            Late::Failed => {
                offer.failed.set(true);
                return None;
            }
        }
    }
    match offer.read(connection) {
        OfferRead::Item(item) => Some(item),
        OfferRead::Nothing => None,
        OfferRead::Waiting(fd, read, contents) => {
            *late = LateRead::start(loop_handle, fd, read, contents);
            if late.is_none() {
                offer.failed.set(true);
            }
            None
        }
    }
}

#[cfg(test)]
#[path = "tests/late_read.rs"]
mod tests;
