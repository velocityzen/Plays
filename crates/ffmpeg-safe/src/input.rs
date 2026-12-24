//! A file on disk, opened as itself, and a stream on the network, opened
//! as Plays waits on one. FFmpeg follows what a file names, a playlist's
//! segments and keys, over any protocol it has: a file opened without a
//! whitelist fetches from wherever it says, and a stream from this
//! computer's own files. An input opened can be made to say no length.

use std::path::Path;

use ffmpeg_next::format::context::Input;
use ffmpeg_next::util::error;
use ffmpeg_next::{Dictionary, Error, ffi, format};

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
/// A path that isn't UTF-8 is an error, as is one with a zero in it:
/// ffmpeg-next panics on either.
pub fn input_file_with<P: AsRef<Path> + ?Sized>(
    path: &P,
    interrupt: impl FnMut() -> bool + Send + 'static,
    mut options: Dictionary<'_>,
) -> Result<Input, Error> {
    let text = path.as_ref().to_str();
    if text.is_none_or(|text| text.contains('\0')) {
        return Err(Error::Other {
            errno: error::EINVAL,
        });
    }
    options.set("protocol_whitelist", FILE_PROTOCOLS);
    format::input_with_interrupt_and_dictionary(path, interrupt, options)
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
/// as FFmpeg connects before it first asks.
pub fn input_stream<P: AsRef<Path> + ?Sized>(
    url: &P,
    mut interrupt: impl FnMut() -> bool + Send + 'static,
) -> Result<Input, Error> {
    if interrupt() {
        return Err(Error::Exit);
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
