use std::{
    cell::Cell,
    fs::File,
    io::{ErrorKind, Write},
    os::fd::{AsRawFd, BorrowedFd, OwnedFd},
};

use calloop::{LoopHandle, PostAction};
use filedescriptor::{FileDescriptor, Pipe};
use strum::IntoEnumIterator;
use wayland_client::{Connection, protocol::wl_data_offer::WlDataOffer};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1;

use crate::{
    ClipboardEntry, ClipboardItem, Image, ImageFormat, WaylandClientStatePtr, hash,
    platform::linux::platform::{FdRead, READ_FD_WAIT, read_fd_waiting},
};

/// Text mime types that we'll offer to other programs.
pub(crate) const TEXT_MIME_TYPES: [&str; 3] =
    ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
pub(crate) const FILE_LIST_MIME_TYPE: &str = "text/uri-list";

/// Text mime types that we'll accept from other programs.
pub(crate) const ALLOWED_TEXT_MIME_TYPES: [&str; 2] = ["text/plain;charset=utf-8", "UTF8_STRING"];

pub(crate) struct Clipboard {
    connection: Connection,
    loop_handle: LoopHandle<'static, WaylandClientStatePtr>,
    self_mime: String,

    // Internal clipboard
    contents: Option<ClipboardItem>,
    primary_contents: Option<ClipboardItem>,

    // External clipboard
    cached_read: Option<ClipboardItem>,
    current_offer: Option<DataOffer<WlDataOffer>>,
    cached_primary_read: Option<ClipboardItem>,
    current_primary_offer: Option<DataOffer<ZwpPrimarySelectionOfferV1>>,

    // Plays: reads of the offers above that gave up waiting for their owners
    late_read: Option<LateRead>,
    late_primary_read: Option<LateRead>,
}

pub(crate) trait ReceiveData {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>);
}

impl ReceiveData for WlDataOffer {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>) {
        self.receive(mime_type, fd);
    }
}

impl ReceiveData for ZwpPrimarySelectionOfferV1 {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>) {
        self.receive(mime_type, fd);
    }
}

#[derive(Clone, Debug)]
/// Wrapper for `WlDataOffer` and `ZwpPrimarySelectionOfferV1`, used to help track mime types.
pub(crate) struct DataOffer<T: ReceiveData> {
    pub inner: T,
    mime_types: Vec<String>,
    /// Plays: a read of the offer failed, so it isn't read again.
    failed: Cell<bool>,
}

impl<T: ReceiveData> DataOffer<T> {
    pub fn new(offer: T) -> Self {
        Self {
            inner: offer,
            mime_types: Vec::new(),
            failed: Cell::new(false),
        }
    }

    pub fn add_mime_type(&mut self, mime_type: String) {
        self.mime_types.push(mime_type)
    }

    fn has_mime_type(&self, mime_type: &str) -> bool {
        self.mime_types.iter().any(|t| t == mime_type)
    }

    // Plays: what the owner sent, or the read once it gave up waiting.
    fn read_bytes(&self, connection: &Connection, mime_type: &str) -> Option<FdRead> {
        // Plays
        if self.failed.get() {
            return None;
        }
        let pipe = Pipe::new().unwrap();
        self.inner.receive_data(mime_type.to_string(), unsafe {
            BorrowedFd::borrow_raw(pipe.write.as_raw_fd())
        });
        let fd = pipe.read;
        drop(pipe.write);

        connection.flush().unwrap();

        // Plays: gives up on an owner that sends nothing for a while.
        match read_fd_waiting(fd, READ_FD_WAIT) {
            Ok(read) => Some(read),
            Err(err) => {
                self.failed.set(true);
                log::error!("error reading clipboard pipe: {err:?}");
                None
            }
        }
    }

    /// Plays: upstream's `read_text`, or else its `read_image`, which this
    /// takes in, but a read that gave up waiting for the owner is returned
    /// as it is, with what it's of.
    fn read(&self, connection: &Connection) -> OfferRead {
        let text = self
            .mime_types
            .iter()
            .find(|&mime_type| {
                ALLOWED_TEXT_MIME_TYPES
                    .iter()
                    .any(|&allowed| allowed == mime_type)
            })
            .map(|mime_type| (mime_type.as_str(), Contents::Text));
        let images = ImageFormat::iter()
            .filter(|format| self.has_mime_type(format.mime_type()))
            .map(|format| (format.mime_type(), Contents::Image(format)));
        for (mime_type, contents) in text.into_iter().chain(images) {
            match self.read_bytes(connection, mime_type) {
                Some(FdRead::Done(bytes)) => {
                    if let Some(item) = contents.item(bytes) {
                        return OfferRead::Item(item);
                    }
                }
                Some(FdRead::Waiting(fd, read)) => return OfferRead::Waiting(fd, read, contents),
                None => {}
            }
        }
        OfferRead::Nothing
    }
}

/// Plays: what reading an offer got.
enum OfferRead {
    Item(ClipboardItem),
    Nothing,
    /// The read of one of its types gave up waiting for the owner: the
    /// pipe, what came before, and what it's of.
    Waiting(FileDescriptor, Vec<u8>, Contents),
}

/// Plays: what an offer's bytes are read as.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Contents {
    Text,
    Image(ImageFormat),
}

impl Contents {
    /// Plays: upstream's `read_text` and `read_image` from the bytes on.
    fn item(self, bytes: Vec<u8>) -> Option<ClipboardItem> {
        match self {
            Contents::Text => {
                let text_content = match String::from_utf8(bytes) {
                    Ok(content) => content,
                    Err(e) => {
                        log::error!("Failed to convert clipboard content to UTF-8: {}", e);
                        return None;
                    }
                };

                // Normalize the text to unix line endings, otherwise
                // copying from eg: firefox inserts a lot of blank
                // lines, and that is super annoying.
                let result = text_content.replace("\r\n", "\n");
                Some(ClipboardItem::new_string(result))
            }
            Contents::Image(format) => {
                let id = hash(&bytes);
                Some(ClipboardItem {
                    entries: vec![ClipboardEntry::Image(Image { format, bytes, id })],
                })
            }
        }
    }
}

// Plays: see `LateRead`.
mod late_read;
use late_read::{LateRead, read_offer};

impl Clipboard {
    pub fn new(
        connection: Connection,
        loop_handle: LoopHandle<'static, WaylandClientStatePtr>,
    ) -> Self {
        Self {
            connection,
            loop_handle,
            self_mime: format!("pid/{}", std::process::id()),

            contents: None,
            primary_contents: None,

            cached_read: None,
            current_offer: None,
            cached_primary_read: None,
            current_primary_offer: None,

            late_read: None,
            late_primary_read: None,
        }
    }

    pub fn set(&mut self, item: ClipboardItem) {
        self.contents = Some(item);
    }

    pub fn set_primary(&mut self, item: ClipboardItem) {
        self.primary_contents = Some(item);
    }

    pub fn set_offer(&mut self, data_offer: Option<DataOffer<WlDataOffer>>) {
        self.cached_read = None;
        self.current_offer = data_offer;
        // Plays
        if let Some(late) = self.late_read.take() {
            late.cancel(&self.loop_handle);
        }
    }

    pub fn set_primary_offer(&mut self, data_offer: Option<DataOffer<ZwpPrimarySelectionOfferV1>>) {
        self.cached_primary_read = None;
        self.current_primary_offer = data_offer;
        // Plays
        if let Some(late) = self.late_primary_read.take() {
            late.cancel(&self.loop_handle);
        }
    }

    pub fn self_mime(&self) -> String {
        self.self_mime.clone()
    }

    pub fn send(&self, _mime_type: String, fd: OwnedFd) {
        if let Some(text) = self.contents.as_ref().and_then(|contents| contents.text()) {
            self.send_internal(fd, text.as_bytes().to_owned());
        }
    }

    pub fn send_primary(&self, _mime_type: String, fd: OwnedFd) {
        if let Some(text) = self
            .primary_contents
            .as_ref()
            .and_then(|contents| contents.text())
        {
            self.send_internal(fd, text.as_bytes().to_owned());
        }
    }

    pub fn read(&mut self) -> Option<ClipboardItem> {
        let offer = self.current_offer.as_ref()?;
        if let Some(cached) = self.cached_read.clone() {
            return Some(cached);
        }

        if offer.has_mime_type(&self.self_mime) {
            return self.contents.clone();
        }

        // Plays
        let item = read_offer(
            &self.connection,
            &self.loop_handle,
            offer,
            &mut self.late_read,
        )?;

        self.cached_read = Some(item.clone());
        Some(item)
    }

    pub fn read_primary(&mut self) -> Option<ClipboardItem> {
        let offer = self.current_primary_offer.as_ref()?;
        if let Some(cached) = self.cached_primary_read.clone() {
            return Some(cached);
        }

        if offer.has_mime_type(&self.self_mime) {
            return self.primary_contents.clone();
        }

        // Plays
        let item = read_offer(
            &self.connection,
            &self.loop_handle,
            offer,
            &mut self.late_primary_read,
        )?;

        self.cached_primary_read = Some(item.clone());
        Some(item)
    }

    fn send_internal(&self, fd: OwnedFd, bytes: Vec<u8>) {
        let mut written = 0;
        self.loop_handle
            .insert_source(
                calloop::generic::Generic::new(
                    File::from(fd),
                    calloop::Interest::WRITE,
                    calloop::Mode::Level,
                ),
                move |_, file, _| {
                    let mut file = unsafe { file.get_mut() };
                    loop {
                        match file.write(&bytes[written..]) {
                            Ok(n) if written + n == bytes.len() => {
                                written += n;
                                break Ok(PostAction::Remove);
                            }
                            Ok(n) => written += n,
                            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                                break Ok(PostAction::Continue);
                            }
                            Err(_) => break Ok(PostAction::Remove),
                        }
                    }
                },
            )
            .unwrap();
    }
}

// Plays
#[cfg(test)]
#[path = "tests/clipboard.rs"]
mod tests;
