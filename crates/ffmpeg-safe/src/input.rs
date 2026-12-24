//! A file on disk, opened as itself, and a stream on the network, opened
//! as Plays waits on one. FFmpeg follows what a file names, a playlist's
//! segments and keys, over any protocol it has: a file opened without a
//! whitelist fetches from wherever it says, and a stream from this
//! computer's own files. An input opened can be made to say no length.

use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::ptr;

use ffmpeg_next::format::context::Input;
use ffmpeg_next::util::error::{EINVAL, ENOMEM};
use ffmpeg_next::util::interrupt::{self, Interrupt};
use ffmpeg_next::{Dictionary, Error, ffi, format};

use crate::pinned::pinned;
use crate::serving::input_stream_serving;

/// What a file on disk may reach: files, the decryption of an HLS
/// segment's, and `data:` URIs.
pub const FILE_PROTOCOLS: &str = "file,crypto,data";

/// Open the file at `path`, reaching only `FILE_PROTOCOLS`.
pub fn input_file<P: AsRef<Path> + ?Sized>(path: &P) -> Result<Input, Error> {
    input_file_with(path, || false, Dictionary::new())
}

/// Open the file at `path` with `options`, reaching only
/// `FILE_PROTOCOLS`, giving up once `interrupt` says to.
///
/// Opened by the bytes of its path, whatever they are, as a name on Linux
/// needn't be UTF-8: ffmpeg-next panics on one that isn't. A path with a
/// zero in it, which no file has, is an error.
pub fn input_file_with<P: AsRef<Path> + ?Sized>(
    path: &P,
    interrupt: impl FnMut() -> bool + Send + 'static,
    mut options: Dictionary<'_>,
) -> Result<Input, Error> {
    let path = CString::new(path.as_ref().as_os_str().as_bytes())
        .map_err(|_| Error::Other { errno: EINVAL })?;
    options.set("protocol_whitelist", FILE_PROTOCOLS);
    // SAFETY: making a context has no preconditions. Null means it failed.
    let context = unsafe { ffi::avformat_alloc_context() };
    if context.is_null() {
        return Err(Error::Other { errno: ENOMEM });
    }
    // SAFETY: the context was just made, and nothing else has it.
    unsafe { open_context(context, &path, options, interrupt::new(Box::new(interrupt))) }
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
    // SAFETY: the context is open.
    let found = unsafe { ffi::avformat_find_stream_info(context, ptr::null_mut()) };
    if found < 0 {
        // SAFETY: the context is open, and closed once, here.
        unsafe { ffi::avformat_close_input(&raw mut context) };
        return Err(Error::from(found));
    }
    // SAFETY: the context is open, and the input closes it before it drops
    // the closure its reads ask.
    Ok(unsafe { Input::wrap_with_interrupt(context, stops.guard) })
}

/// What a stream on the network may reach: every protocol Plays streams
/// over, with what each opens under it (RTMPE's encryption, RTMPT's HTTP),
/// the decryption of an HLS segment's and `data:` URIs, but no file.
pub const NETWORK_PROTOCOLS: &str = "http,https,httpproxy,tls,tcp,udp,rtp,srtp,\
    rtmp,rtmps,rtmpe,rtmpt,rtmpte,rtmpts,ffrtmpcrypt,ffrtmphttp,mmsh,mmst,ftp,crypto,data";

/// Network reads and connections give up after this long without data.
const NETWORK_TIMEOUT_MICROS: &str = "15000000";

/// What a stream on the network is opened with: it reaches only
/// `NETWORK_PROTOCOLS`, reads and connections give up after 15 seconds
/// without data, a dropped connection is made again, and RTSP comes over
/// TCP, as most players have it, since UDP rarely makes it through NAT and
/// firewalls.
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

/// Open the stream at `url` with `network_options`, giving up once
/// `interrupt` says to: not connecting at all where it says so already,
/// as FFmpeg connects before it first asks. Its server proves itself with
/// the certificate pinned to `url`, if one is.
pub fn input_stream<P: AsRef<Path> + ?Sized>(
    url: &P,
    mut interrupt: impl FnMut() -> bool + Send + 'static,
) -> Result<Input, Error> {
    if interrupt() {
        return Err(Error::Exit);
    }
    let address = url.as_ref().to_str();
    if let Some(address) = address.filter(|address| pinned(address.as_bytes()).is_some()) {
        // Through opens that take the certificate for this URL alone.
        return input_stream_serving(address, interrupt, network_options(), Box::new(|_, _| None));
    }
    format::input_with_interrupt_and_dictionary(url, interrupt, network_options())
}

/// Make `input` say no length, nor any of its streams, as a live stream's
/// input says none: as one opened from what its server listed, cut to a
/// list that ends, would.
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

#[cfg(test)]
#[path = "tests/input.rs"]
mod tests;
