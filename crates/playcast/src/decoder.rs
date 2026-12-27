//! The decoder thread of a device.
//!
//! The thread decodes the media in the buffer from the playback position, and
//! sends the output to the screen. After a seek, it continues at the new
//! position. A file is decoded while it is fetched. If bytes are missing, the
//! thread waits, and the loader fetches them first.

use std::io::{self, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use ffmpeg_next::format;
use ffmpeg_next::format::context::{Input, StreamIo};

use crate::buffer::{self, Buffer, File, Kind, Sought};
use crate::decode::{Decoding, Skipped};
use crate::screen::Screen;

/// Starts a thread that decodes the media in `buffer` and sends the output to
/// `screen`.
///
/// `rate` is the sample rate of the decoded sound, in Hz. The function returns
/// at once. The thread ends when the buffer is stopped.
///
/// # Panics
///
/// Panics if the thread cannot start.
pub fn start(buffer: Arc<Buffer>, screen: Arc<Screen>, rate: u32) {
    // Before what plays goes on without it.
    buffer.set_decodes(true);
    thread::Builder::new()
        .name("decoder".into())
        .spawn(move || {
            run(&buffer, &screen, rate);
            buffer.set_decodes(false);
        })
        .expect("a thread for the decoder");
}

fn run(buffer: &Arc<Buffer>, screen: &Screen, rate: u32) {
    if let Err(err) = ffmpeg_safe::init() {
        log::error!("FFmpeg doesn't start: {err}");
        return;
    }
    let mut decoding = Decoding::new(rate);
    match buffer.wait_kind() {
        Some(Kind::Segments) => segments(buffer, screen, &mut decoding),
        Some(Kind::File(file)) => self::file(buffer, screen, &mut decoding, file),
        None => {}
    }
}

/// The seek it was told last: none, from the start.
fn sought(buffer: &Buffer) -> Sought {
    buffer.sought().unwrap_or(Sought { seeks: 0, to: 0.0 })
}

/// Decode the segments kept, one after another, from where it plays.
fn segments(buffer: &Buffer, screen: &Screen, decoding: &mut Decoding) {
    let Sought { mut seeks, to } = sought(buffer);
    let mut at = to;
    // Where the seek went, till the segment there is decoded.
    let mut from = Some(to);
    screen.reset_for_seek(seeks);
    loop {
        if let Some(segment) = buffer.wait_segment_from(at, seeks) {
            let went_on = decoding.segment(&segment, from, &mut screen.out(seeks));
            screen.set_skipped(decoding.skipped());
            if went_on {
                buffer.skip_seek_output(seeks);
                at = segment.end();
                from = None;
                continue;
            }
        }
        if buffer.stopped() {
            return;
        }
        // Sought: from there.
        let now = sought(buffer);
        seeks = now.seeks;
        at = now.to;
        from = Some(now.to);
        decoding.reset();
        screen.reset_for_seek(seeks);
    }
}

/// Decode a file as it's read from what's kept.
fn file(buffer: &Arc<Buffer>, screen: &Screen, decoding: &mut Decoding, file: File) {
    let armed = Arc::new(AtomicU64::new(sought(buffer).seeks));
    let Some(mut input) = open(buffer, file, &armed) else {
        if !buffer.stopped() {
            let skipped = Skipped {
                name: "what plays".into(),
                why: "it doesn't open".into(),
            };
            screen.set_skipped(&[skipped].into());
        }
        return;
    };
    let duration = input.duration();
    if duration > 0 {
        buffer.found_duration(duration as f64 / f64::from(ffmpeg_next::ffi::AV_TIME_BASE));
    }
    let mut first = true;
    loop {
        let Sought { seeks, to } = sought(buffer);
        armed.store(seeks, Ordering::Relaxed);
        screen.reset_for_seek(seeks);
        decoding.reset();
        // A stream goes on from where it is.
        let from = if file.ranged {
            if to > 0.0 || !first {
                let at = (decoding.file_time(&input, to) * 1e6) as i64;
                if let Err(err) = input.seek(at, ..at) {
                    log::warn!("can't seek to {to}: {err}");
                }
            }
            to
        } else {
            0.0
        };
        first = false;
        match decoding.file(&mut input, from, &mut screen.out(seeks)) {
            Ok(_) => {}
            Err(why) => {
                screen.set_skipped(
                    &[Skipped {
                        name: "what plays".into(),
                        why,
                    }]
                    .into(),
                );
            }
        }
        buffer.skip_seek_output(seeks);
        if !buffer.wait_sought(seeks) {
            return;
        }
    }
}

/// Open the file kept: again where a seek interrupts it.
fn open(buffer: &Arc<Buffer>, file: File, armed: &Arc<AtomicU64>) -> Option<Input> {
    loop {
        let reader = Reader {
            buffer: Arc::clone(buffer),
            at: 0,
            whole: file.whole,
            armed: Arc::clone(armed),
        };
        let io = if file.ranged {
            StreamIo::from_read_seek(reader)
        } else {
            StreamIo::from_read(reader)
        };
        let interrupted = {
            let buffer = Arc::clone(buffer);
            let armed = Arc::clone(armed);
            move || buffer.stopped() || sought(&buffer).seeks != armed.load(Ordering::Relaxed)
        };
        let opened =
            io.and_then(|io| format::input_from_stream_with_interrupt(io, None, None, interrupted));
        match opened {
            Ok(input) => return Some(input),
            Err(_) if buffer.stopped() => return None,
            Err(_) if sought(buffer).seeks != armed.load(Ordering::Relaxed) => {
                armed.store(sought(buffer).seeks, Ordering::Relaxed);
            }
            Err(err) => {
                log::warn!("what plays doesn't open: {err}");
                return None;
            }
        }
    }
}

/// A file's bytes as they're kept, read as FFmpeg reads them: a read of
/// what isn't there waits for it, till a seek it wasn't armed for.
struct Reader {
    buffer: Arc<Buffer>,
    at: u64,
    whole: Option<u64>,
    /// The seek it reads for.
    armed: Arc<AtomicU64>,
}

impl io::Read for Reader {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let seeks = self.armed.load(Ordering::Relaxed);
        match self.buffer.wait_read(self.at, into, seeks) {
            buffer::Read::Bytes(count) => {
                self.at += count as u64;
                Ok(count)
            }
            buffer::Read::End => Ok(0),
            // FFmpeg asks its interrupt, which says to stop.
            buffer::Read::Interrupted => Err(io::ErrorKind::Interrupted.into()),
        }
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.whole.and_then(|whole| whole.checked_add_signed(by)),
        };
        let at = at.ok_or_else(|| io::Error::other("no such place in it"))?;
        self.at = at;
        Ok(at)
    }
}

#[cfg(test)]
#[path = "tests/decoder.rs"]
mod tests;
