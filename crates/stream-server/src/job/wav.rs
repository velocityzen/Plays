//! The bytes of a WAV file that the server makes while it sends them.
//!
//! A job starts for each request, at the first byte that the request asks for.
//! Each sample is at its correct place in the file. Where the source has no
//! sound, the file has silence. The file always has the length that its header
//! gives.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;

use super::pipeline::Pipeline;
use super::stream::{Sending, channel, send_chunk};
use super::{Broken, Chunks, EPSILON, Keys, Media, Start, Stream};
use crate::Error;
use crate::segments::Domain;
use crate::wav::Wav;

/// How long before where it starts the sound is decoded from, in seconds:
/// what's compressed is made of what came before it, a little.
const BEFORE: f64 = 0.25;
/// Bytes sent at once.
const CHUNK: usize = 64 * 1024;

/// Bytes `from` to `from + count` of the `wav` of the media's sound, sent
/// in chunks as they're made; it stops when the chunks are let go of or
/// `stream` is stopped.
pub(crate) fn wav(
    media: Arc<Media>,
    wav: Wav,
    (from, count): (u64, u64),
    stream: Arc<Stream>,
) -> Chunks {
    let (sending, chunks) = channel(stream);
    let spawned = thread::Builder::new()
        .name("stream-server wav".into())
        .spawn(move || {
            let mut out = Part {
                sending,
                chunk: Vec::new(),
                at: 0,
                from,
                to: from.saturating_add(count),
            };
            if let Err(err) = make(&media, &wav, &mut out)
                && !out.sending.stopped()
            {
                log::warn!("sending a WAV from byte {from} failed: {err}");
            }
        });
    if let Err(err) = spawned {
        log::warn!("can't start a WAV: {err}");
    }
    chunks
}

/// The part of a WAV that's asked for, sent as what's made of the whole
/// reaches it.
struct Part {
    sending: Sending,
    /// Made and not yet sent.
    chunk: Vec<u8>,
    /// Where in the WAV what's made next goes.
    at: u64,
    /// What's asked for: from this byte to before that one.
    from: u64,
    to: u64,
}

impl Part {
    /// Put `bytes` next: whether more is wanted.
    fn put(&mut self, bytes: &[u8]) -> bool {
        let length = bytes.len() as u64;
        // Of these, those asked for.
        let within = |place: u64| place.saturating_sub(self.at).min(length) as usize;
        let (first, last) = (within(self.from), within(self.to));
        self.chunk.extend_from_slice(&bytes[first..last.max(first)]);
        self.at += length;
        self.at < self.to && (self.chunk.len() < CHUNK || self.send())
    }

    /// Put silence to `place`: whether more is wanted.
    fn silence(&mut self, place: u64) -> bool {
        const SILENCE: [u8; 4096] = [0; 4096];
        // What's before the part isn't put at all.
        self.at = self.at.max(self.from.min(place));
        while self.at < place {
            let length = (place - self.at).min(SILENCE.len() as u64) as usize;
            if !self.put(&SILENCE[..length]) {
                return false;
            }
        }
        true
    }

    /// Send what's put: whether the device takes more.
    fn send(&mut self) -> bool {
        let chunk = std::mem::take(&mut self.chunk);
        chunk.is_empty() || send_chunk(&self.sending, chunk)
    }
}

fn make(media: &Media, wav: &Wav, out: &mut Part) -> Result<(), Error> {
    let header = wav.header();
    let sound = header.len() as u64;
    out.put(&header);
    if out.to > sound {
        put_sound(media, wav, sound, out)?;
        out.silence(out.to);
    }
    out.send();
    Ok(())
}

/// Put the sound, which starts at byte `sound` of the WAV, from the first
/// sample asked for, till the last is or the media ends.
fn put_sound(media: &Media, wav: &Wav, sound: u64, out: &mut Part) -> Result<(), Error> {
    let (block, rate) = (wav.pcm.block(), f64::from(wav.pcm.rate));
    let first = out.from.saturating_sub(sound) / block;
    let time = first as f64 / rate - BEFORE;
    let start = if time > EPSILON {
        Start::Time(media.info.start + time)
    } else {
        Start::Beginning
    };
    let keys = Keys::Every {
        period: media.segment,
        next: None,
    };
    let stop = out.sending.stopping();
    let mut pipeline = Pipeline::open(media, start, keys, Domain::Pts, Arc::clone(&stop))?;
    // The sample the media starts at, as the packets number them.
    let origin = (media.info.start * rate).round() as i64;
    let mut outs = Vec::new();
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let more = pipeline.step(&mut outs, Broken::Ends)?;
        for made in outs.drain(..) {
            let (Some(sample), Some(bytes)) = (made.packet.pts(), made.packet.data()) else {
                continue;
            };
            // What's before the media's start, or was put already, isn't.
            let place = i128::from(sample - origin) * i128::from(block) + i128::from(sound);
            let put = (i128::from(out.at) - place).max(0);
            let Some(bytes) = usize::try_from(put).ok().and_then(|put| bytes.get(put..)) else {
                continue;
            };
            let place = u64::try_from(place + put).unwrap_or(u64::MAX);
            if !out.silence(place.min(out.to)) || !out.put(bytes) {
                return Ok(());
            }
        }
        if !more {
            return Ok(());
        }
    }
}

#[cfg(test)]
#[path = "tests/wav.rs"]
mod tests;
