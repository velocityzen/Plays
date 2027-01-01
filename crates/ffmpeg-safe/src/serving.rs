//! Streams whose connections the caller can replace.
//!
//! FFmpeg opens several addresses while it reads some streams, such as the
//! segments of an HLS playlist. A value of the caller, which implements
//! [`Serve`], sees each address first. It can return a reader, which FFmpeg
//! then reads, or let FFmpeg open the address.
//!
//! The input owns that value. FFmpeg uses it only during a call that borrows
//! the input mutably. Between two calls, the caller can read and change it
//! through the input.

use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io;
use std::mem::ManuallyDrop;
use std::ops::Deref;
use std::panic::{self, AssertUnwindSafe};
use std::ptr::NonNull;
use std::{ptr, slice};

use ffmpeg_next::format::context::Input;
use ffmpeg_next::util::error::{EINVAL, EIO, ENOMEM};
use ffmpeg_next::util::interrupt;
use ffmpeg_next::util::range::Range;
use ffmpeg_next::{Dictionary, Error, Packet, ffi};

use crate::input::{
    forget_length, is_stopped, new_context, open_context, read_packet, seek_before,
};

/// Decides how each address of an input is opened, and reads those that
/// FFmpeg does not open.
///
/// An input owns the value. FFmpeg calls it on the thread that opens or reads
/// the input, one call at a time.
pub trait Serve: Send + 'static {
    /// The source of the bytes of one address.
    type Reader: Send;

    /// Decides how to open the address `url`.
    ///
    /// The `options` are those that FFmpeg opens it with, as names and values.
    /// Returns the data to read, or `None` to let FFmpeg open the address.
    fn serve(&mut self, url: &str, options: &[(String, String)]) -> Option<Served<Self::Reader>>;

    /// Reads the next bytes of `reader` into `buffer`, and returns their
    /// number. The number is 0 at the end.
    ///
    /// # Errors
    ///
    /// An error ends the read of FFmpeg with the same error code. After an
    /// error of the kind [`Interrupted`](io::ErrorKind::Interrupted), FFmpeg
    /// reads again.
    fn read(&mut self, reader: &mut Self::Reader, buffer: &mut [u8]) -> io::Result<usize>;
}

/// A reader for an address, and the position where it starts.
///
/// FFmpeg can ask for a part of a file. `at` tells it that the reader already
/// starts at that part, so that it does not seek.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Served<R> {
    /// The source of the bytes.
    pub reader: R,
    /// The position of the first byte of the reader in the resource at the
    /// address.
    pub at: u64,
}

impl<R> From<R> for Served<R> {
    /// `reader`, from the start of what FFmpeg opens.
    fn from(reader: R) -> Self {
        Self { reader, at: 0 }
    }
}

/// An input that did not open, and the value that was to serve it.
///
/// The value has what it noted until the input failed.
#[derive(Debug)]
pub struct NotOpened<S> {
    /// The reason.
    pub error: Error,
    /// The value that was given to [`input_stream_serving`].
    pub server: S,
}

/// How many bytes FFmpeg reads from a reader at once, at most.
const BUFFER: usize = 32 * 1024;

/// FFmpeg's open of what an input reads.
pub(crate) type Open = unsafe extern "C" fn(
    *mut ffi::AVFormatContext,
    *mut *mut ffi::AVIOContext,
    *const c_char,
    c_int,
    *mut *mut ffi::AVDictionary,
) -> c_int;

/// FFmpeg's close of what an input reads.
type Close = unsafe extern "C" fn(*mut ffi::AVFormatContext, *mut ffi::AVIOContext) -> c_int;

/// What the opens of one input go through: what serves it first, then
/// FFmpeg's own open.
///
/// FFmpeg has a pointer to it, and each of its calls borrows only the field
/// that it needs: `interrupt` may be asked while another one is in use.
struct Server<S> {
    serve: S,
    interrupt: Box<dyn FnMut() -> bool + Send>,
    /// FFmpeg's open and close, as the input had them.
    open: Open,
    close: Close,
    /// The address of each connection that reads one of the readers.
    served: HashSet<usize>,
}

/// The server of an input, at a place of its own, as FFmpeg points to it. It
/// is freed with this.
struct Kept<S>(NonNull<Server<S>>);

// SAFETY: it owns the server, which is `Send` where `S` is.
unsafe impl<S: Send> Send for Kept<S> {}

impl<S> Kept<S> {
    fn new(server: Server<S>) -> Self {
        Self(NonNull::from(Box::leak(Box::new(server))))
    }

    /// What serves, the rest of the server freed.
    fn into_inner(self) -> S {
        let kept = ManuallyDrop::new(self);
        // SAFETY: `new` made it of a box, and it's freed once: here, as what
        // would free it isn't dropped.
        let server = unsafe { Box::from_raw(kept.0.as_ptr()) };
        server.serve
    }
}

impl<S> Drop for Kept<S> {
    fn drop(&mut self) {
        // SAFETY: `new` made it of a box, and it's freed once, here.
        drop(unsafe { Box::from_raw(self.0.as_ptr()) });
    }
}

/// An input that [`input_stream_serving`] opened, and the value that serves
/// it.
///
/// It can be used as an [`Input`] that does not change. To read it, use the
/// methods of this type. [`into_input`](Self::into_input) gives the input
/// alone.
pub struct ServedInput<S> {
    /// Never handed out as `&mut Input`: swapped for another, its server would
    /// go with it.
    input: Input,
    /// The server of `input`, which owns it.
    server: NonNull<Server<S>>,
}

// SAFETY: an input can be used on any one thread at a time, and the server it
// owns is `Send` where `S` is.
unsafe impl<S: Send> Send for ServedInput<S> {}

impl<S> ServedInput<S> {
    /// Returns the value that serves the input.
    pub fn server(&self) -> &S {
        // SAFETY: the input owns the server, and lives as long as this. FFmpeg
        // uses the server only as it opens, reads, seeks or closes the input,
        // on the thread that does, and each of these borrows this mutably or
        // takes it.
        unsafe { &(*self.server.as_ptr()).serve }
    }

    /// Returns the value that serves the input, to change it.
    pub fn server_mut(&mut self) -> &mut S {
        // SAFETY: as in `server`, and nothing else borrows this.
        unsafe { &mut (*self.server.as_ptr()).serve }
    }

    /// Reads the next packet, as [`read_packet`] does.
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`read_packet`].
    pub fn read_packet(&mut self) -> Result<Packet, Error> {
        read_packet(&mut self.input)
    }

    /// Goes to a keyframe near `target`, within `range`, both in
    /// `AV_TIME_BASE` units.
    ///
    /// # Errors
    ///
    /// Returns an error if the input cannot go there.
    pub fn seek(&mut self, target: i64, range: impl Range<i64>) -> Result<(), Error> {
        self.input.seek(target, range)
    }

    /// Goes to the keyframe at or before `target`, as [`seek_before`] does.
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`seek_before`].
    pub fn seek_before(&mut self, target: i64, by: Option<usize>) -> Result<(), Error> {
        seek_before(&mut self.input, target, by)
    }

    /// Removes the duration, as [`forget_length`] does.
    pub fn forget_length(&mut self) {
        forget_length(&mut self.input);
    }

    /// Returns the input alone. It keeps the value that serves it until it is
    /// dropped.
    pub fn into_input(self) -> Input {
        self.input
    }
}

impl<S> Deref for ServedInput<S> {
    type Target = Input;

    fn deref(&self) -> &Input {
        &self.input
    }
}

/// Opens the stream at `url` with `options`, and asks `server` about each
/// address that FFmpeg opens to read the stream.
///
/// FFmpeg calls `interrupt` regularly while it opens and reads the stream. It
/// stops with an error when `interrupt` returns `true`. If `interrupt` returns
/// `true` at the start, the function does not connect at all. The input keeps
/// `interrupt` and `server` until it is dropped.
///
/// This function turns off the options `http_persistent` and `http_multiple`,
/// because they work only with connections that FFmpeg opened itself.
///
/// If `server` panics, the open or the read fails with an input/output error.
///
/// # Errors
///
/// Returns [`Error::Exit`] if `interrupt` returns `true` at the start. Returns
/// another error if the URL contains a zero byte, or if FFmpeg cannot open the
/// stream or find its content. `server` comes back with the error.
pub fn input_stream_serving<S: Serve>(
    url: &str,
    interrupt: impl FnMut() -> bool + Send + 'static,
    mut options: Dictionary<'_>,
    server: S,
) -> Result<ServedInput<S>, NotOpened<S>> {
    let failed = |error, server| Err(NotOpened { error, server });
    let Ok(address) = CString::new(url) else {
        return failed(Error::InvalidData, server);
    };
    options.set("http_persistent", "0");
    options.set("http_multiple", "0");
    let context = match new_context() {
        Ok(context) => context,
        Err(error) => return failed(error, server),
    };
    // SAFETY: the context was just made, with FFmpeg's own open and close.
    let (Some(open), Some(close)) = (unsafe { (*context).io_open }, unsafe {
        (*context).io_close2
    }) else {
        // SAFETY: nothing else has the context.
        unsafe { ffi::avformat_free_context(context) };
        return failed(Error::Bug, server);
    };
    let kept = Kept::new(Server {
        serve: server,
        interrupt: Box::new(interrupt),
        open,
        close,
        served: HashSet::new(),
    });
    let server = kept.0;
    let interrupts = ffi::AVIOInterruptCB {
        callback: Some(interrupted::<S>),
        opaque: server.as_ptr().cast(),
    };
    // SAFETY: the context is ours. `opaque` is ours to set, and points to the
    // server, which outlives the context: here if it does not open, and else
    // as the input closes it before it drops what it keeps. The open and close
    // stand in for FFmpeg's, which they call.
    let opened = unsafe {
        (*context).opaque = server.as_ptr().cast();
        (*context).io_open = Some(open_served::<S>);
        (*context).io_close2 = Some(close_served::<S>);
        open_context(context, &address, options, interrupts)
    };
    let context = match opened {
        Ok(context) => context,
        // FFmpeg closed what it opened, and has the server no more.
        Err(error) => return failed(error, kept.into_inner()),
    };
    // The input drops a closure once it's closed. This one is never called, and
    // keeps the server till then.
    let keeps = interrupt::new(Box::new(move || {
        let _kept = &kept;
        false
    }));
    Ok(ServedInput {
        // SAFETY: the context is open, and nothing else has it.
        input: unsafe { Input::wrap_with_interrupt(context, keeps.guard) },
        server,
    })
}

/// FFmpeg's question whether to stop, of an input that `opaque` serves.
///
/// # Safety
/// `opaque` points to a `Server<S>`, and nothing else has its `interrupt`.
unsafe extern "C" fn interrupted<S>(opaque: *mut c_void) -> c_int {
    // SAFETY: as the caller promises. It is a field of its own: what serves
    // may be in use, as it is asked while that reads.
    let interrupt = unsafe { &mut (*opaque.cast::<Server<S>>()).interrupt };
    c_int::from(interrupt())
}

/// The open an input served by `input_stream_serving` makes: a reader of
/// what serves it if that gives one, else FFmpeg's own open.
///
/// FFmpeg calls this, `read_served` and `close_served` only in a call that
/// opens, reads, seeks or closes the input, on the thread of that call:
/// - Its demuxers start no threads, so that they open, read and close what an
///   input reads on the thread that called them.
/// - The protocols with a thread of their own (`async`, `udp`, `libcurl`) read
///   only what they opened themselves, through no input.
/// - What a demuxer opens within another, as HLS does for each playlist, has an
///   open that refuses, and reads through the outer one's.
///
/// Nor does it call one of these from another: none of what serves calls
/// FFmpeg for the same input. So each has what serves alone.
unsafe extern "C" fn open_served<S: Serve>(
    context: *mut ffi::AVFormatContext,
    connection: *mut *mut ffi::AVIOContext,
    url: *const c_char,
    flags: c_int,
    options: *mut *mut ffi::AVDictionary,
) -> c_int {
    // SAFETY: FFmpeg gives the context it opens something for. Told to stop,
    // an open fails, as FFmpeg's own do.
    if unsafe { is_stopped(context) } {
        return ffi::AVERROR_EXIT;
    }
    // SAFETY: only an input made by `input_stream_serving` has this open, and
    // its `opaque` points to its server, alive while it is open.
    let server = unsafe { (*context).opaque }.cast::<Server<S>>();
    let served = if url.is_null() || flags & ffi::AVIO_FLAG_WRITE != 0 {
        None
    } else {
        // SAFETY: FFmpeg gives a nul-terminated address, and options that
        // are null or a dictionary of nul-terminated strings.
        let (address, options) =
            unsafe { (CStr::from_ptr(url).to_string_lossy(), entries(options)) };
        // SAFETY: nothing else has what serves, as said above.
        let serve = unsafe { &mut (*server).serve };
        let asked = panic::catch_unwind(AssertUnwindSafe(|| serve.serve(&address, &options)));
        match asked {
            Ok(reader) => reader,
            Err(_) => {
                log::error!("serving {address} failed");
                return ffi::AVERROR(EIO);
            }
        }
    };
    let Some(served) = served else {
        // SAFETY: as FFmpeg called this, so this calls its own.
        return unsafe { ((*server).open)(context, connection, url, flags, options) };
    };
    // SAFETY: the server outlives every connection of its input.
    match unsafe { connect(served, server) } {
        Some(opened) => {
            // SAFETY: nothing else has the field, as said above, and FFmpeg
            // gives a place for the connection it opens.
            unsafe {
                let served = &mut (*server).served;
                served.insert(opened as usize);
                *connection = opened;
            }
            0
        }
        None => ffi::AVERROR(ENOMEM),
    }
}

/// The options FFmpeg opens something with, as strings.
///
/// # Safety
/// `options` is null, or points to null or to a dictionary.
unsafe fn entries(options: *mut *mut ffi::AVDictionary) -> Vec<(String, String)> {
    let mut found = Vec::new();
    if options.is_null() {
        return found;
    }
    // SAFETY: as the caller promises.
    let dictionary = unsafe { *options };
    let mut entry = ptr::null();
    loop {
        // SAFETY: the dictionary is null or valid, and `entry` is null or
        // the last entry it gave.
        entry = unsafe { ffi::av_dict_iterate(dictionary, entry) };
        if entry.is_null() {
            return found;
        }
        // SAFETY: an entry's key and value are nul-terminated strings.
        let (key, value) = unsafe {
            (
                CStr::from_ptr((*entry).key).to_string_lossy().into_owned(),
                CStr::from_ptr((*entry).value)
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        found.push((key, value));
    }
}

/// A reader that FFmpeg reads through a connection, and the server that reads
/// it.
struct Reading<S: Serve> {
    reader: S::Reader,
    server: *mut Server<S>,
}

/// A connection FFmpeg reads what is `served` through, at its start;
/// `None` out of memory.
///
/// # Safety
/// The connection is closed by `close_served`, and nothing else, and `server`
/// outlives it.
unsafe fn connect<S: Serve>(
    served: Served<S::Reader>,
    server: *mut Server<S>,
) -> Option<*mut ffi::AVIOContext> {
    let Served { reader, at } = served;
    // SAFETY: allocating has no preconditions. Null means it failed.
    let buffer = unsafe { ffi::av_malloc(BUFFER) }.cast::<u8>();
    if buffer.is_null() {
        return None;
    }
    let opaque = Box::into_raw(Box::new(Reading { reader, server }));
    // SAFETY: the buffer holds `BUFFER` bytes, and `opaque` is the reading
    // that `read_served` reads, freed by `close_served`.
    let connection = unsafe {
        ffi::avio_alloc_context(
            buffer,
            BUFFER as c_int,
            0,
            opaque.cast(),
            Some(read_served::<S>),
            None,
            None,
        )
    };
    if connection.is_null() {
        // SAFETY: neither was handed on.
        unsafe {
            ffi::av_free(buffer.cast());
            drop(Box::from_raw(opaque));
        }
        return None;
    }
    // Where the reader starts, as FFmpeg's own connection to that byte
    // says, with nothing read into its buffer yet.
    // SAFETY: the connection was just made, and nothing reads it yet.
    unsafe { (*connection).pos = i64::try_from(at).unwrap_or(i64::MAX) };
    Some(connection)
}

/// FFmpeg's read of a reader: up to `size` bytes into `buffer`.
unsafe extern "C" fn read_served<S: Serve>(
    opaque: *mut c_void,
    buffer: *mut u8,
    size: c_int,
) -> c_int {
    let Ok(length) = usize::try_from(size) else {
        return ffi::AVERROR(EINVAL);
    };
    // SAFETY: `opaque` is the reading `connect` boxed, and FFmpeg reads one
    // connection on one thread at a time.
    let reading = unsafe { &mut *opaque.cast::<Reading<S>>() };
    // SAFETY: the server outlives the connection, and nothing else has what
    // serves, as `open_served` says.
    let serve = unsafe { &mut (*reading.server).serve };
    // SAFETY: FFmpeg gives room for `size` bytes.
    let bytes = unsafe { slice::from_raw_parts_mut(buffer, length) };
    let read = panic::catch_unwind(AssertUnwindSafe(|| {
        loop {
            match serve.read(&mut reading.reader, bytes) {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                read => return read,
            }
        }
    }));
    match read {
        Ok(Ok(0)) => ffi::AVERROR_EOF,
        Ok(Ok(read)) => c_int::try_from(read).unwrap_or(size),
        Ok(Err(err)) => ffi::AVERROR(err.raw_os_error().unwrap_or(EIO)),
        Err(_) => {
            log::error!("reading what Plays serves failed");
            ffi::AVERROR(EIO)
        }
    }
}

/// The close an input served by `input_stream_serving` makes: of a reader
/// of what serves it, freeing it, else FFmpeg's own close.
unsafe extern "C" fn close_served<S: Serve>(
    context: *mut ffi::AVFormatContext,
    connection: *mut ffi::AVIOContext,
) -> c_int {
    // SAFETY: as in `open_served`.
    let (served, close) = unsafe {
        let server = (*context).opaque.cast::<Server<S>>();
        let served = &mut (*server).served;
        (served.remove(&(connection as usize)), (*server).close)
    };
    if !served {
        // SAFETY: FFmpeg opened it, so FFmpeg closes it.
        return unsafe { close(context, connection) };
    }
    // SAFETY: `connect` made it, with the reading as its `opaque` and a
    // buffer FFmpeg may have made anew; both are freed once, here.
    unsafe {
        let reading = (*connection).opaque.cast::<Reading<S>>();
        ffi::av_freep((&raw mut (*connection).buffer).cast());
        let mut connection = connection;
        ffi::avio_context_free(&raw mut connection);
        drop(Box::from_raw(reading));
    }
    0
}

#[cfg(test)]
#[path = "tests/serving.rs"]
mod tests;
