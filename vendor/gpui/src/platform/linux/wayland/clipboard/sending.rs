//! Plays: what the clipboard gives other programs: its text, or a picture.
//! Upstream gives text only.

use std::{
    io::{ErrorKind, Write as _},
    os::fd::{FromRawFd as _, IntoRawFd as _, OwnedFd},
};

use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken, generic::Generic};
use filedescriptor::FileDescriptor;

use super::TEXT_MIME_TYPES;
use crate::{ClipboardEntry, ClipboardItem, Image, Result};

/// The types that other programs can take `item` in.
pub(crate) fn mime_types(item: &ClipboardItem) -> Vec<&'static str> {
    let pictures = pictures(item).map(|image| image.format.mime_type());
    let text = item.text().map(|_| TEXT_MIME_TYPES);
    pictures.chain(text.into_iter().flatten()).collect()
}

/// What a program gets that asks for `item` as `mime_type`.
pub(super) fn bytes_as(item: &ClipboardItem, mime_type: &str) -> Option<Vec<u8>> {
    pictures(item)
        .find(|image| image.format.mime_type() == mime_type)
        .map(|image| image.bytes.clone())
        .or_else(|| item.text().map(String::into_bytes))
}

fn pictures(item: &ClipboardItem) -> impl Iterator<Item = &Image> {
    item.entries().iter().filter_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(image),
        ClipboardEntry::String(_) => None,
    })
}

/// Sends `bytes` down `fd` on the event loop, as fast as the other program
/// reads them. Returns what is on the loop until all is sent.
///
/// A pipe holds 64 KB, and a picture is bigger. A write to a pipe that waits
/// for its reader would hang the app with a program that reads nothing.
pub(super) fn send_down<D>(
    loop_handle: &LoopHandle<'_, D>,
    fd: OwnedFd,
    bytes: Vec<u8>,
) -> Result<RegistrationToken> {
    // SAFETY: `into_raw_fd` gives the descriptor away, so this is its only
    // owner.
    let mut fd = unsafe { FileDescriptor::from_raw_fd(fd.into_raw_fd()) };
    fd.set_non_blocking(true)?;
    let mut sent = 0;
    let pipe = Generic::new(fd, Interest::WRITE, Mode::Level);
    let sending = loop_handle.insert_source(pipe, move |_, pipe, _| {
        // SAFETY: the pipe is only written to, never replaced or closed.
        let pipe = unsafe { pipe.get_mut() };
        while sent < bytes.len() {
            match pipe.write(&bytes[sent..]) {
                Ok(written) => sent += written,
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => return Ok(PostAction::Continue),
                // The other program has closed its end.
                Err(_) => break,
            }
        }
        Ok(PostAction::Remove)
    });
    Ok(sending.map_err(|err| err.error)?)
}

#[cfg(test)]
#[path = "tests/sending.rs"]
mod tests;
