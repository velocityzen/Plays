//! A continuous stream of MPEG-TS, AAC or FLAC.
//!
//! A new stream starts for each request, at the time that the request gives.
//! The device gets the data in chunks.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use network::lock;

use super::pipeline::Pipeline;
use super::{Broken, EPSILON, Keys, Media, Start};
use crate::Error;
use crate::segments::Domain;
use crate::sync;

/// Packets written to a progressive stream between sends.
const STREAM_BATCH: usize = 24;
/// Chunks a stream holds till its device takes them.
const HELD: usize = 8;

/// A progressive stream's way to its device: the chunks made and not yet
/// sent, and its word to stop, which wakes it where it waits for room.
pub(crate) struct Stream {
    /// Set to stop it, as what reads the media looks at too.
    stop: Arc<AtomicBool>,
    queue: Mutex<Queue>,
    changed: Condvar,
    /// Chunks it holds at most.
    held: usize,
}

#[derive(Default)]
struct Queue {
    chunks: VecDeque<Vec<u8>>,
    stage: Stage,
    /// How many times it waited for room, for the tests to see.
    #[cfg(test)]
    waits: usize,
}

/// How far a stream is, by its two halves.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Stage {
    #[default]
    Making,
    /// The device's connection let go of it, what makes it not yet.
    HungUp,
    /// What makes it let go of it: no more chunks are coming.
    Made,
}

impl Default for Stream {
    fn default() -> Self {
        Self::holding(HELD)
    }
}

impl Stream {
    /// One holding `held` chunks at most.
    pub(super) fn holding(held: usize) -> Self {
        Self {
            stop: Arc::default(),
            queue: Mutex::default(),
            changed: Condvar::new(),
            held,
        }
    }

    /// Stops the stream, also while it waits for the device to take more data.
    pub fn stop(&self) {
        let _queue = lock(&self.queue);
        self.stop.store(true, Ordering::Relaxed);
        self.changed.notify_all();
    }

    /// Returns `true` if [`stop`](Self::stop) was called.
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Returns `true` if the job of the stream ended or stopped.
    pub fn made(&self) -> bool {
        lock(&self.queue).stage == Stage::Made
    }
}

/// A stream's chunks as they're made, for its device, till it ends.
pub(crate) struct Chunks(Arc<Stream>);

impl Chunks {
    /// Creates a stream without chunks.
    pub fn none() -> Self {
        let stream = Stream::holding(0);
        lock(&stream.queue).stage = Stage::Made;
        Self(Arc::new(stream))
    }
}

impl Iterator for Chunks {
    type Item = Vec<u8>;

    /// The next chunk, waiting till it's made: none once it ends.
    fn next(&mut self) -> Option<Vec<u8>> {
        let mut queue = lock(&self.0.queue);
        loop {
            if let Some(chunk) = queue.chunks.pop_front() {
                self.0.changed.notify_all();
                return Some(chunk);
            }
            if queue.stage == Stage::Made {
                return None;
            }
            queue = sync::wait(&self.0.changed, queue);
        }
    }
}

impl Drop for Chunks {
    fn drop(&mut self) {
        let mut queue = lock(&self.0.queue);
        if queue.stage == Stage::Making {
            queue.stage = Stage::HungUp;
        }
        drop(queue);
        self.0.changed.notify_all();
    }
}

/// The making half of a stream: dropped, the stream ends.
pub(super) struct Sending(Arc<Stream>);

impl Sending {
    /// Whether it's been told to stop.
    pub(super) fn stopped(&self) -> bool {
        self.0.stopped()
    }

    /// What's set once it is, as what reads the media looks at.
    pub(super) fn stopping(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.0.stop)
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        lock(&self.0.queue).stage = Stage::Made;
        self.0.changed.notify_all();
    }
}

/// A progressive MPEG-TS stream of the media from `start` seconds, sent
/// in chunks as it is made; it stops when the chunks are let go of or
/// `stream` is stopped.
pub(crate) fn stream(media: Arc<Media>, start: f64, stream: Arc<Stream>) -> Chunks {
    let (sending, chunks) = channel(stream);
    let spawned = thread::Builder::new()
        .name("stream-server stream".into())
        .spawn(move || {
            if let Err(err) = make_stream(&media, start, &sending)
                && !sending.0.stopped()
            {
                log::warn!("streaming from {start:.1} s failed: {err}");
            }
        });
    if let Err(err) = spawned {
        log::warn!("can't start a stream: {err}");
    }
    chunks
}

/// The two halves of `stream`.
pub(super) fn channel(stream: Arc<Stream>) -> (Sending, Chunks) {
    (Sending(Arc::clone(&stream)), Chunks(stream))
}

fn make_stream(media: &Media, start: f64, sending: &Sending) -> Result<(), Error> {
    let stop = &sending.0.stop;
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
                pipeline.muxer(0)?.take()?
            } else {
                pipeline.muxer(0)?.finish()?
            };
            if !bytes.is_empty() && !send_chunk(sending, bytes) {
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
pub(super) fn send_chunk(sending: &Sending, bytes: Vec<u8>) -> bool {
    let stream = &sending.0;
    let mut queue = lock(&stream.queue);
    loop {
        if queue.stage == Stage::HungUp {
            return false;
        }
        if queue.chunks.len() < stream.held {
            queue.chunks.push_back(bytes);
            stream.changed.notify_all();
            return true;
        }
        if stream.stopped() {
            return false;
        }
        #[cfg(test)]
        {
            queue.waits += 1;
            stream.changed.notify_all();
        }
        queue = sync::wait(&stream.changed, queue);
    }
}

#[cfg(test)]
#[path = "tests/stream.rs"]
mod tests;
