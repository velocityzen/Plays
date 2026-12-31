//! Files and network streams, opened with limits on what they can reach.
//!
//! A media file can refer to other addresses, such as the segments and keys of
//! a playlist. Without limits, FFmpeg opens them with any protocol that it
//! has. A file can then load data from the network, and a network stream can
//! read local files. The functions in this module set a list of permitted
//! protocols.

use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::ptr;

use ffmpeg_next::format::context::Input;
use ffmpeg_next::util::error::{EINVAL, EIO, ENOMEM};
use ffmpeg_next::util::interrupt::{self, Interrupt};
use ffmpeg_next::{Dictionary, Error, Packet, ffi};

use crate::connection::{RECONNECT, option, set_option};
use crate::serving::input_pinned;

/// The protocols that a file on disk can use: other files, encrypted HLS
/// segments, and `data:` URIs.
pub const FILE_PROTOCOLS: &str = "file,crypto,data";

/// Opens the file at `path`. The file can use only [`FILE_PROTOCOLS`].
///
/// # Errors
///
/// Returns an error if the path contains a zero byte, or if FFmpeg cannot open
/// the file or find its streams.
pub fn input_file<P: AsRef<Path> + ?Sized>(path: &P) -> Result<Input, Error> {
    input_file_with(path, || false, Dictionary::new())
}

/// Opens the file at `path` with `options`. The file can use only
/// [`FILE_PROTOCOLS`].
///
/// FFmpeg calls `interrupt` regularly while it opens and reads the file. It
/// stops with an error when `interrupt` returns `true`. The input keeps
/// `interrupt` until it is dropped.
///
/// The path does not have to be UTF-8. This function replaces the value of the
/// option `protocol_whitelist`.
///
/// # Errors
///
/// Returns an error if the path contains a zero byte, if `interrupt` returns
/// `true`, or if FFmpeg cannot open the file or find its streams.
pub fn input_file_with<P: AsRef<Path> + ?Sized>(
    path: &P,
    interrupt: impl FnMut() -> bool + Send + 'static,
    mut options: Dictionary<'_>,
) -> Result<Input, Error> {
    let path = CString::new(path.as_ref().as_os_str().as_bytes())
        .map_err(|_| Error::Other { errno: EINVAL })?;
    options.set("protocol_whitelist", FILE_PROTOCOLS);
    open(&path, options, interrupt)
}

/// The input at `address`, opened with `options`, giving up once `interrupt`
/// says to.
fn open(
    address: &CStr,
    options: Dictionary<'_>,
    interrupt: impl FnMut() -> bool + Send + 'static,
) -> Result<Input, Error> {
    // SAFETY: making a context has no preconditions. Null means it failed.
    let context = unsafe { ffi::avformat_alloc_context() };
    if context.is_null() {
        return Err(Error::Other { errno: ENOMEM });
    }
    // SAFETY: the context was just made, and nothing else has it.
    unsafe {
        open_context(
            context,
            address,
            options,
            interrupt::new(Box::new(interrupt)),
        )
    }
}

/// The input `context` is once it has opened `address` with `options` and
/// found its streams, giving up once `stops` says to. The input keeps
/// `stops`, and drops it after it's closed.
///
/// # Safety
/// `context` was made by `avformat_alloc_context` and isn't open, and
/// nothing else has it: on failure it's freed.
pub(crate) unsafe fn open_context(
    mut context: *mut ffi::AVFormatContext,
    address: &CStr,
    options: Dictionary<'_>,
    stops: Interrupt,
) -> Result<Input, Error> {
    // SAFETY: the context is valid, as the caller promises.
    unsafe { (*context).interrupt_callback = stops.interrupt };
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
    // Before the streams are found, as that may read a small file to its end.
    // SAFETY: the context is open.
    unsafe { end_with_its_response(context) };
    // SAFETY: the context is open.
    let found = unsafe { ffi::avformat_find_stream_info(context, ptr::null_mut()) };
    if found < 0 {
        // SAFETY: the context is open, and closed once, here.
        unsafe { ffi::avformat_close_input(&raw mut context) };
        return Err(Error::from(found));
    }
    // Some formats say how long they play only in their first packets.
    // SAFETY: the context is open.
    unsafe { end_with_its_response(context) };
    // SAFETY: the context is open, and the input closes it before it drops
    // the closure its reads ask.
    Ok(unsafe { Input::wrap_with_interrupt(context, stops.guard) })
}

/// Take the end of the response that `context` reads as the end of the file,
/// where the file says how long it plays and its server does not say how many
/// bytes it has.
///
/// FFmpeg cannot tell the end of such a response from a lost connection. It
/// would connect again, read the file from its start, and so go on for ever.
/// Only a live stream, which plays for no known time, still connects again.
///
/// # Safety
/// `context` is open, and nothing else has it.
unsafe fn end_with_its_response(context: *mut ffi::AVFormatContext) {
    // SAFETY: as the caller promises. The streams, `nb_streams` of them, live
    // as long as the context, and so does its reader.
    unsafe {
        let streams = (*context).nb_streams as usize;
        let plays = (*context).duration > 0
            || (0..streams).any(|at| (**(*context).streams.add(at)).duration > 0);
        let reader = (*context).pb;
        if plays && is_unsized(reader) {
            set_option(reader, RECONNECT, c"0");
        }
    }
}

/// Whether the last read of `input` came to the end of a response that is
/// taken as the end of the file (`end_with_its_response`). FFmpeg says so as
/// it says that a read failed.
fn ended_with_its_response(input: &Input) -> bool {
    // SAFETY: the context is valid. Its reader is null for a format that opens
    // its own connections, and else lives as long as it does.
    unsafe {
        let reader = (*input.as_ptr()).pb;
        is_unsized(reader)
            && (*reader).error == ffi::AVERROR(EIO)
            && option(reader, RECONNECT).as_deref() == Some("false")
    }
}

/// Whether `reader` reads a response that does not say how many bytes it has.
///
/// # Safety
/// `reader` is open, or null as for a format that opens its own connections.
unsafe fn is_unsized(reader: *mut ffi::AVIOContext) -> bool {
    // SAFETY: as the caller promises.
    !reader.is_null() && unsafe { ffi::avio_size(reader) } < 0
}

/// Reads the next packet of `input`.
///
/// # Errors
///
/// Returns [`Error::Eof`] at the end of the input. That includes the end of a
/// file on the network whose server does not state its length, which FFmpeg
/// reports as a failed read. Returns the error of FFmpeg if the read fails.
pub fn read_packet(input: &mut Input) -> Result<Packet, Error> {
    let mut packet = Packet::empty();
    match packet.read(input) {
        Ok(()) => Ok(packet),
        Err(_) if ended_with_its_response(input) => Err(Error::Eof),
        Err(err) => Err(err),
    }
}

/// Returns `true` if `input` can go back in what it reads.
///
/// It is `false` for a file on the network whose server does not accept byte
/// ranges. A seek back can then fail without an error, because some formats
/// only read on. It is `true` for HLS and for each format that opens its own
/// connections, because the format then finds the place itself.
pub fn can_seek(input: &Input) -> bool {
    // The reader of HLS is of its playlist, not of its segments.
    if input.format().name() == "hls" {
        return true;
    }
    // SAFETY: the context is valid. Its reader is null for a format that opens
    // its own connections, and else lives as long as it does.
    unsafe {
        let reader = (*input.as_ptr()).pb;
        reader.is_null() || (*reader).seekable != 0
    }
}

/// The protocols that a network stream can use. The list has all supported
/// network protocols, encrypted HLS segments and `data:` URIs, but no local
/// files.
pub const NETWORK_PROTOCOLS: &str = "http,https,httpproxy,tls,tcp,udp,rtp,srtp,\
    rtmp,rtmps,rtmpe,rtmpt,rtmpte,rtmpts,ffrtmpcrypt,ffrtmphttp,mmsh,mmst,ftp,crypto,data";

/// Network reads and connections give up after this long without data.
const NETWORK_TIMEOUT_MICROS: &str = "15000000";

/// Returns the options for opening a network stream.
///
/// - The stream can use only [`NETWORK_PROTOCOLS`].
/// - A connection or a read fails after 15 seconds without data.
/// - FFmpeg connects again after a connection is lost.
/// - RTSP uses TCP, because routers and firewalls often block UDP.
pub fn network_options() -> Dictionary<'static> {
    let mut options = Dictionary::new();
    options.set("protocol_whitelist", NETWORK_PROTOCOLS);
    options.set("rw_timeout", NETWORK_TIMEOUT_MICROS);
    options.set("timeout", NETWORK_TIMEOUT_MICROS);
    options.set("reconnect", "1");
    options.set("reconnect_streamed", "1");
    options.set("reconnect_delay_max", "5");
    options.set("rtsp_transport", "tcp");
    options
}

/// Opens the network stream at `url` with [`network_options`].
///
/// FFmpeg calls `interrupt` regularly while it opens and reads the stream. It
/// stops with an error when `interrupt` returns `true`. If `interrupt` returns
/// `true` at the start, the function does not connect at all. The input keeps
/// `interrupt` until it is dropped.
///
/// If there is a `certificate`, in PEM format, the server at `url` must prove
/// its identity with it. It has no effect on the other addresses that the
/// stream refers to. It is kept in a file until the input is dropped.
///
/// If the server does not state the length of a file, FFmpeg cannot tell the
/// end of the file from a lost connection. A file that says how long it plays
/// then ends where the server ends it, and [`read_packet`] says so. Any other
/// input is taken as a live stream, and FFmpeg connects again.
///
/// # Errors
///
/// Returns [`Error::Exit`] if `interrupt` returns `true` at the start. Returns
/// another error if `url` contains a zero byte, if the certificate cannot be
/// written, or if FFmpeg cannot open the stream or find its content.
pub fn input_stream<P: AsRef<Path> + ?Sized>(
    url: &P,
    certificate: Option<&str>,
    mut interrupt: impl FnMut() -> bool + Send + 'static,
) -> Result<Input, Error> {
    if interrupt() {
        return Err(Error::Exit);
    }
    let invalid = Error::Other { errno: EINVAL };
    let address = url.as_ref().as_os_str().as_bytes();
    let address = CString::new(address).map_err(|_| invalid)?;
    if let Some(certificate) = certificate {
        // Through opens that take the certificate for this URL alone.
        return input_pinned(&address, certificate, interrupt);
    }
    open(&address, network_options(), interrupt)
}

/// Removes the duration of `input` and of each of its streams, so that it
/// looks like a live stream.
///
/// Use it for a live stream that was opened from a playlist with an end.
/// FFmpeg reports the length of such a playlist as the duration.
pub fn forget_length(input: &mut Input) {
    // SAFETY: the context is valid and borrowed mutably, and its streams,
    // `nb_streams` of them, live as long as it does. Their lengths are
    // plain numbers.
    unsafe {
        let context = input.as_mut_ptr();
        (*context).duration = ffi::AV_NOPTS_VALUE;
        for at in 0..(*context).nb_streams as usize {
            (**(*context).streams.add(at)).duration = ffi::AV_NOPTS_VALUE;
        }
    }
}

/// Returns the error that ended the last read of the bytes of `input`, or
/// `None` if there was none.
///
/// Many formats report the end of the file for both an end and a broken
/// connection. This function tells them apart. It cannot do so for a file on
/// the network whose server does not state its length: what came is then
/// taken as the whole file.
pub fn read_error(input: &Input) -> Option<Error> {
    // SAFETY: the context is valid. Its reader is null for a format that opens
    // its own connections, and else lives as long as it does.
    let error = unsafe {
        let reader = (*input.as_ptr()).pb;
        if reader.is_null() { 0 } else { (*reader).error }
    };
    (error < 0 && !ended_with_its_response(input))
        .then(|| Error::from(error))
        .filter(|error| *error != Error::Eof)
}

/// Tells `input` to read only the packets of the stream with the index
/// `stream`.
///
/// Packets of the other streams are passed over. For many formats, they are
/// then not even read from the disk. Those that were read as the file opened
/// still come, until a seek.
pub fn read_only(input: &mut Input, stream: usize) {
    // SAFETY: the context is valid and borrowed mutably, and its streams,
    // `nb_streams` of them, live as long as it does. What to pass over is a
    // plain number.
    unsafe {
        let context = input.as_mut_ptr();
        for at in 0..(*context).nb_streams as usize {
            (**(*context).streams.add(at)).discard = if at == stream {
                ffi::AVDiscard::AVDISCARD_DEFAULT
            } else {
                ffi::AVDiscard::AVDISCARD_ALL
            };
        }
    }
}

#[cfg(test)]
#[path = "tests/input.rs"]
mod tests;
