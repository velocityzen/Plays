//! A stream whose opens Plays may answer itself. Whatever FFmpeg opens as
//! it reads the stream, such as an HLS playlist's segments, goes first to
//! a function of Plays'. The function gives a reader for FFmpeg to read in
//! its place, or leaves it to FFmpeg to open as it would.

use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{self, Read};
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{ptr, slice};

use ffmpeg_next::format::context::Input;
use ffmpeg_next::util::error::{EINVAL, EIO, ENOMEM};
use ffmpeg_next::util::interrupt;
use ffmpeg_next::{Dictionary, Error, ffi};

/// What FFmpeg reads in place of what it opens.
pub type Reader = Box<dyn Read + Send>;

/// A reader FFmpeg reads in place of what it opens, and the byte of that
/// where the reader starts. FFmpeg seeks to where it wants to read in a
/// file it opens, and a seek to `at` stays where it is.
pub struct Served {
    pub reader: Reader,
    pub at: u64,
}

impl From<Reader> for Served {
    /// `reader`, from the start of what FFmpeg opens.
    fn from(reader: Reader) -> Self {
        Self { reader, at: 0 }
    }
}

/// Plays' answer to each open. It gets the address FFmpeg opens and the
/// options FFmpeg opens it with. It gives what to read instead, or `None`
/// to leave the open to FFmpeg.
pub type Serve = Box<dyn FnMut(&str, &[(String, String)]) -> Option<Served> + Send>;

/// How many bytes FFmpeg reads from a reader at once, at most.
const BUFFER: usize = 32 * 1024;

/// FFmpeg's open of what an input reads.
type Open = unsafe extern "C" fn(
    *mut ffi::AVFormatContext,
    *mut *mut ffi::AVIOContext,
    *const c_char,
    c_int,
    *mut *mut ffi::AVDictionary,
) -> c_int;

/// FFmpeg's close of what an input reads.
type Close = unsafe extern "C" fn(*mut ffi::AVFormatContext, *mut ffi::AVIOContext) -> c_int;

/// What the opens of one input go through: Plays' function first, then
/// FFmpeg's own open.
struct Server {
    serve: Mutex<Serve>,
    interrupt: Mutex<Box<dyn FnMut() -> bool + Send>>,
    /// FFmpeg's open and close, as the input had them.
    open: Open,
    close: Close,
    /// The address of each connection that reads one of Plays' readers.
    served: Mutex<HashSet<usize>>,
}

impl Server {
    fn interrupted(&self) -> bool {
        (locked(&self.interrupt))()
    }
}

/// `mutex` locked, also after a panic of another holder.
fn locked<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Open the stream at `url` with `options`, as `input_stream` opens one,
/// and give each open of the stream to `serve` first. It gives up once
/// `interrupt` says to: it does not connect at all if `interrupt` says so
/// before. FFmpeg's kept connections and parallel requests are off, as
/// they work only on connections that FFmpeg opened.
pub fn input_stream_serving(
    url: &str,
    mut interrupt: impl FnMut() -> bool + Send + 'static,
    mut options: Dictionary<'_>,
    serve: Serve,
) -> Result<Input, Error> {
    if interrupt() {
        return Err(Error::Exit);
    }
    let address = CString::new(url).map_err(|_| Error::InvalidData)?;
    options.set("http_persistent", "0");
    options.set("http_multiple", "0");
    // SAFETY: making a context has no preconditions. Null means it failed.
    let mut context = unsafe { ffi::avformat_alloc_context() };
    if context.is_null() {
        return Err(Error::Other { errno: ENOMEM });
    }
    // SAFETY: the context was just made, with FFmpeg's own open and close.
    let (Some(open), Some(close)) = (unsafe { (*context).io_open }, unsafe {
        (*context).io_close2
    }) else {
        // SAFETY: nothing else has the context.
        unsafe { ffi::avformat_free_context(context) };
        return Err(Error::Bug);
    };
    let server = Arc::new(Server {
        serve: Mutex::new(serve),
        interrupt: Mutex::new(Box::new(interrupt)),
        open,
        close,
        served: Mutex::new(HashSet::new()),
    });
    // The input keeps the closure FFmpeg calls to see whether to stop, and
    // drops it after the input is closed. The closure keeps the server, so
    // the server outlives every open and close of the input.
    let kept = Arc::clone(&server);
    let stops = interrupt::new(Box::new(move || kept.interrupted()));
    // SAFETY: the context is ours. `opaque` is ours to set, and points to
    // the server, which outlives the context as said above. The open and
    // close stand in for FFmpeg's, which they call.
    unsafe {
        (*context).interrupt_callback = stops.interrupt;
        (*context).opaque = Arc::as_ptr(&server).cast_mut().cast();
        (*context).io_open = Some(open_served);
        (*context).io_close2 = Some(close_served);
    }
    // SAFETY: ffmpeg-next hands over the dictionary it owns.
    let mut options = unsafe { options.disown() };
    // SAFETY: the context and the address are valid. On failure FFmpeg
    // frees the context, closing what it opened first.
    let opened = unsafe {
        ffi::avformat_open_input(
            &raw mut context,
            address.as_ptr(),
            ptr::null(),
            &raw mut options,
        )
    };
    // SAFETY: what FFmpeg left of the options is ours to free.
    drop(unsafe { Dictionary::own(options) });
    if opened < 0 {
        return Err(Error::from(opened));
    }
    // SAFETY: the context is open.
    let found = unsafe { ffi::avformat_find_stream_info(context, ptr::null_mut()) };
    if found < 0 {
        // SAFETY: the context is open, and closed once, here.
        unsafe { ffi::avformat_close_input(&raw mut context) };
        return Err(Error::from(found));
    }
    // SAFETY: the context is open, and the input closes it before it drops
    // the closure that keeps the server.
    Ok(unsafe { Input::wrap_with_interrupt(context, stops.guard) })
}

/// The open an input served by `input_stream_serving` makes: a reader of
/// Plays' if its function gives one, else FFmpeg's own open.
unsafe extern "C" fn open_served(
    context: *mut ffi::AVFormatContext,
    connection: *mut *mut ffi::AVIOContext,
    url: *const c_char,
    flags: c_int,
    options: *mut *mut ffi::AVDictionary,
) -> c_int {
    // SAFETY: only an input made by `input_stream_serving` has this open,
    // and its `opaque` points to its server, alive while it is open.
    let server = unsafe { &*(*context).opaque.cast::<Server>() };
    // Told to stop, an open fails, as FFmpeg's own do.
    if server.interrupted() {
        return ffi::AVERROR_EXIT;
    }
    let served = if url.is_null() || flags & ffi::AVIO_FLAG_WRITE != 0 {
        None
    } else {
        // SAFETY: FFmpeg gives a nul-terminated address, and options that
        // are null or a dictionary of nul-terminated strings.
        let (address, options) =
            unsafe { (CStr::from_ptr(url).to_string_lossy(), entries(options)) };
        let asked = panic::catch_unwind(AssertUnwindSafe(|| {
            (locked(&server.serve))(&address, &options)
        }));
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
        return unsafe { (server.open)(context, connection, url, flags, options) };
    };
    // SAFETY: FFmpeg gives a place for the connection it opens.
    match unsafe { connect(served) } {
        Some(opened) => {
            locked(&server.served).insert(opened as usize);
            // SAFETY: as above.
            unsafe { *connection = opened };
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

/// A connection FFmpeg reads what is `served` through, at its start;
/// `None` out of memory.
///
/// # Safety
/// The connection is closed by `close_served`, and nothing else.
unsafe fn connect(served: Served) -> Option<*mut ffi::AVIOContext> {
    let Served { reader, at } = served;
    // SAFETY: allocating has no preconditions. Null means it failed.
    let buffer = unsafe { ffi::av_malloc(BUFFER) }.cast::<u8>();
    if buffer.is_null() {
        return None;
    }
    let opaque = Box::into_raw(Box::new(reader));
    // SAFETY: the buffer holds `BUFFER` bytes, and `opaque` is the reader
    // `read_served` reads, freed by `close_served`.
    let connection = unsafe {
        ffi::avio_alloc_context(
            buffer,
            BUFFER as c_int,
            0,
            opaque.cast(),
            Some(read_served),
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

/// FFmpeg's read of a reader of Plays': up to `size` bytes into `buffer`.
unsafe extern "C" fn read_served(opaque: *mut c_void, buffer: *mut u8, size: c_int) -> c_int {
    // SAFETY: `opaque` is the reader `connect` boxed, and FFmpeg reads one
    // connection on one thread at a time.
    let reader = unsafe { &mut *opaque.cast::<Reader>() };
    let Ok(length) = usize::try_from(size) else {
        return ffi::AVERROR(EINVAL);
    };
    // SAFETY: FFmpeg gives room for `size` bytes.
    let bytes = unsafe { slice::from_raw_parts_mut(buffer, length) };
    let read = panic::catch_unwind(AssertUnwindSafe(|| {
        loop {
            match reader.read(bytes) {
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
/// of Plays', freeing it, else FFmpeg's own close.
unsafe extern "C" fn close_served(
    context: *mut ffi::AVFormatContext,
    connection: *mut ffi::AVIOContext,
) -> c_int {
    // SAFETY: as in `open_served`.
    let server = unsafe { &*(*context).opaque.cast::<Server>() };
    if !locked(&server.served).remove(&(connection as usize)) {
        // SAFETY: FFmpeg opened it, so FFmpeg closes it.
        return unsafe { (server.close)(context, connection) };
    }
    // SAFETY: `connect` made it, with the reader as its `opaque` and a
    // buffer FFmpeg may have made anew; both are freed once, here.
    unsafe {
        let reader = (*connection).opaque.cast::<Reader>();
        ffi::av_freep((&raw mut (*connection).buffer).cast());
        let mut connection = connection;
        ffi::avio_context_free(&raw mut connection);
        drop(Box::from_raw(reader));
    }
    0
}

#[cfg(test)]
#[path = "tests/serving.rs"]
mod tests;
