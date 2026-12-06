//! A progressive MPEG-TS stream, made for each request from where it asks
//! and sent to the device in chunks as it is made.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::thread;
use std::time::Duration;

use super::pipeline::Pipeline;
use super::{Broken, EPSILON, Keys, Media, Start};
use crate::Error;
use crate::segments::Domain;

/// Packets written to a progressive stream between sends.
const STREAM_BATCH: usize = 24;
/// How long a stream waits at a time for its device to take what it's
/// made, before it looks again whether it's been stopped.
const STREAM_WAIT: Duration = Duration::from_millis(20);

/// A progressive MPEG-TS stream of the media from `start` seconds, sent
/// in chunks as it is made; it stops when the receiver is dropped or
/// `stop` is set.
pub(crate) fn stream(media: Arc<Media>, start: f64, stop: Arc<AtomicBool>) -> Receiver<Vec<u8>> {
    let (sender, receiver) = sync_channel(8);
    let spawned = thread::Builder::new()
        .name("stream-server stream".into())
        .spawn(move || {
            if let Err(err) = make_stream(&media, start, &stop, &sender)
                && !stop.load(Ordering::Relaxed)
            {
                log::warn!("streaming from {start:.1} s failed: {err}");
            }
        });
    if let Err(err) = spawned {
        log::warn!("can't start a stream: {err}");
    }
    receiver
}

fn make_stream(
    media: &Media,
    start: f64,
    stop: &Arc<AtomicBool>,
    sender: &SyncSender<Vec<u8>>,
) -> Result<(), Error> {
    let from = if start > media.info.start + EPSILON {
        Start::Time(start)
    } else {
        Start::Beginning
    };
    let keys = Keys::Every {
        period: media.segment,
        next: None,
    };
    let mut pipeline = Pipeline::open(media, from, keys, Domain::Pts, Arc::clone(stop))?;
    let mut written = 0;
    let mut outs = Vec::new();
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let more = pipeline.step(&mut outs, Broken::Ends)?;
        for out in outs.drain(..) {
            pipeline.write(out)?;
            written += 1;
        }
        if written >= STREAM_BATCH || !more {
            written = 0;
            let bytes = if more {
                pipeline.muxer.take()?
            } else {
                pipeline.muxer.finish()?
            };
            if !bytes.is_empty() && !send_chunk(sender, bytes, stop) {
                return Ok(());
            }
        }
        if !more {
            return Ok(());
        }
    }
}

/// Send `bytes` to the device, waiting while it hasn't taken what it was
/// sent before: false if it hangs up or the stream is stopped first, as a
/// device that never reads again would keep it waiting.
fn send_chunk(sender: &SyncSender<Vec<u8>>, mut bytes: Vec<u8>, stop: &AtomicBool) -> bool {
    loop {
        match sender.try_send(bytes) {
            Ok(()) => return true,
            Err(TrySendError::Disconnected(_)) => return false,
            Err(TrySendError::Full(unsent)) => {
                if stop.load(Ordering::Relaxed) {
                    return false;
                }
                bytes = unsent;
                thread::sleep(STREAM_WAIT);
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/stream.rs"]
mod tests;
