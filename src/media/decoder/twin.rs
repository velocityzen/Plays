//! Every other run of a player's frames decoded on a second decoder, on a
//! thread of its own, while its own decoder decodes the runs between:
//! played faster than real time on hardware that decodes a frame at a
//! time, waiting for each, two decoders at once decode more frames a
//! second than one. A run goes from a keyframe that closes off those
//! before it (`Keyframes::closes`) to the next, and each decoder decodes
//! its runs to their end, so neither needs anything of the other's.

use std::collections::VecDeque;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use ffmpeg::{Discard, Packet, codec, frame};
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use super::{HARDWARE_ERROR_LIMIT, Threading, opened};
use crate::media::decoder::{Shared, guarded};
use crate::media::details::sample_bits;

/// How many bytes of frames a decoder decodes ahead of those being
/// queued, at most, while the other's are: 4K at 60 fps with a keyframe
/// every 0.2 s, its runs 12 frames, has 21, so each decoder decodes a run
/// whole while the other's is queued.
const AHEAD_BYTES: usize = 256 << 20;

/// How many frames a decoder decodes ahead of those being queued, at
/// least and at most, however big they are.
const AHEAD_FRAMES: std::ops::RangeInclusive<usize> = 6..=60;

/// How many packets the twin's given ahead of those it's decoded, at most:
/// enough for its runs to be given whole, so its decoder decodes the next
/// run of its own meanwhile.
pub(super) const PACKETS_AHEAD: usize = 120;

/// How many frames a decoder decodes ahead of those being queued, at most,
/// of the stream of `parameters`: as many as `AHEAD_BYTES` holds of them.
pub(super) fn most_ahead(parameters: &codec::Parameters) -> usize {
    // SAFETY: the parameters are a stream's, read while they're borrowed.
    let (width, height, bits) = unsafe {
        let raw = parameters.as_ptr();
        let bits = sample_bits((*raw).bits_per_raw_sample, (*raw).codec_id);
        ((*raw).width, (*raw).height, bits)
    };
    frames_ahead(width, height, bits)
}

/// How many frames of `width` by `height`, of samples `bits` long, fit in
/// `AHEAD_BYTES` decoded on the GPU, within `AHEAD_FRAMES`: their chroma
/// half as big as their luma, a sample of more than 8 bits taking 2 bytes.
fn frames_ahead(width: i32, height: i32, bits: Option<u32>) -> usize {
    let pixels = usize::try_from(width).unwrap_or(0) * usize::try_from(height).unwrap_or(0);
    let sample = if bits.is_some_and(|bits| bits > 8) {
        2
    } else {
        1
    };
    let frame = pixels * sample * 3 / 2;
    (AHEAD_BYTES / frame.max(1)).clamp(*AHEAD_FRAMES.start(), *AHEAD_FRAMES.end())
}

/// What the decoder's given: a packet of its run, which frames others
/// refer to alone are decoded of where it's `left_out`; or its run's end.
pub(super) enum Job {
    Packet { packet: Packet, left_out: bool },
    End,
}

/// What comes out of a decoder: a frame of its run, in turn, or its run's
/// end, once all its frames are out.
pub(super) enum Out {
    Frame(frame::Video),
    Ended,
}

/// The thread, stopped once this is let go of.
pub(super) struct Twin {
    control: Arc<Control>,
    thread: Option<JoinHandle<()>>,
}

struct Control {
    state: Mutex<State>,
    changed: Condvar,
    /// How many frames it decodes ahead of those taken, at most.
    most_ahead: usize,
}

#[derive(Default)]
struct State {
    /// Given, not yet decoded.
    jobs: VecDeque<Job>,
    /// Decoded, not yet taken.
    out: VecDeque<Out>,
    /// Decoding a job taken off `jobs`.
    busy: bool,
    stop: bool,
    /// The thread's ended: it couldn't decode on the GPU, kept failing,
    /// or panicked.
    gone: bool,
    /// How many times what it was given was let go of, for the thread to
    /// let go of the job it's decoding.
    generation: u64,
    /// How many jobs the thread has taken and done, for tests.
    #[cfg(test)]
    changes: u64,
}

impl State {
    fn frames_out(&self) -> usize {
        (self.out.iter())
            .filter(|out| matches!(out, Out::Frame(_)))
            .count()
    }
}

/// What a test sees of the thread from another, while the thread that
/// gives it packets may wait on it.
#[cfg(test)]
#[derive(Clone)]
pub(in crate::media::decoder) struct Watch(Arc<Control>);

#[cfg(test)]
impl Watch {
    /// Whether the thread has work: a job it's decoding, or one it can
    /// take, fewer frames out than it decodes ahead.
    pub(in crate::media::decoder) fn at_work(&self) -> bool {
        let state = self.0.state.lock();
        let can_take = !state.jobs.is_empty() && state.frames_out() < self.0.most_ahead;
        !state.gone && !state.stop && (state.busy || can_take)
    }

    /// How many jobs the thread has taken and done: what it holds and
    /// lets out changes with each.
    pub(in crate::media::decoder) fn changes(&self) -> u64 {
        self.0.state.lock().changes
    }
}

impl Twin {
    /// Decode the stream of `parameters` on the GPU, for the player
    /// `name`, whose decode thread `shared` wakes as frames come out, no
    /// more than `most_ahead` frames ahead of those taken; `None` where no
    /// thread can be had.
    pub(super) fn spawn(
        parameters: codec::Parameters,
        shared: Arc<Shared>,
        name: &str,
        most_ahead: usize,
    ) -> Option<Self> {
        let control = Arc::new(Control {
            state: Mutex::default(),
            changed: Condvar::new(),
            most_ahead,
        });
        let thread_control = control.clone();
        let own_name = name.to_owned();
        let spawned = thread::Builder::new()
            .name(format!("decode {name} 2"))
            .spawn(move || {
                // Gone once why is said, however it ends.
                let _gone = Gone(&thread_control);
                guarded(&shared, &own_name, || {
                    run(&thread_control, &shared, &own_name, &parameters);
                    Ok(())
                });
            });
        match spawned {
            Ok(thread) => Some(Self {
                control,
                thread: Some(thread),
            }),
            Err(err) => {
                log::warn!("{name}: couldn't start a second video decoder: {err}");
                None
            }
        }
    }

    /// Give it `job`: whether it's taken, not where it's gone.
    pub(super) fn give(&self, job: Job) -> bool {
        let mut state = self.control.state.lock();
        if state.gone {
            return false;
        }
        state.jobs.push_back(job);
        self.control.changed.notify_all();
        true
    }

    /// What's come out first, if anything has.
    pub(super) fn take(&self) -> Option<Out> {
        let mut state = self.control.state.lock();
        let out = state.out.pop_front();
        if out.is_some() {
            self.control.changed.notify_all();
        }
        out
    }

    /// How many packets it's given that it hasn't started decoding.
    pub(super) fn waiting(&self) -> usize {
        let state = self.control.state.lock();
        (state.jobs.iter())
            .filter(|job| matches!(job, Job::Packet { .. }))
            .count()
    }

    /// How many frames it decodes ahead of those taken, at most.
    pub(super) fn most_ahead(&self) -> usize {
        self.control.most_ahead
    }

    /// Whether everything given is out and taken, as far as it goes: what
    /// it decodes is in its frames' order, and a packet's frame may come
    /// out after the next is given.
    pub(super) fn idle(&self) -> bool {
        let state = self.control.state.lock();
        state.gone || (state.jobs.is_empty() && !state.busy && state.out.is_empty())
    }

    /// Let go of what it's given and hasn't taken: after a seek.
    pub(super) fn let_go(&self) {
        let mut state = self.control.state.lock();
        state.jobs.clear();
        state.out.clear();
        state.generation += 1;
        self.control.changed.notify_all();
    }

    /// Whether the thread's ended.
    pub(super) fn gone(&self) -> bool {
        self.control.state.lock().gone
    }

    /// How many frames are out, not taken.
    #[cfg(all(test, target_os = "macos"))]
    fn frames_out(&self) -> usize {
        self.control.state.lock().frames_out()
    }

    /// What a test sees of it from another thread.
    #[cfg(test)]
    pub(super) fn watch(&self) -> Watch {
        Watch(self.control.clone())
    }
}

impl Drop for Twin {
    fn drop(&mut self) {
        {
            let mut state = self.control.state.lock();
            state.stop = true;
            state.jobs.clear();
            state.out.clear();
        }
        self.control.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Control {
    /// The next job given, with what's given's generation then, once
    /// there's one and fewer than `most_ahead` frames out; `None` once it
    /// stops.
    fn next(&self) -> Option<(Job, u64)> {
        let mut state = self.state.lock();
        loop {
            if state.stop {
                return None;
            }
            if state.frames_out() < self.most_ahead
                && let Some(job) = state.jobs.pop_front()
            {
                state.busy = true;
                #[cfg(test)]
                {
                    state.changes += 1;
                    crate::testing::changed();
                }
                return Some((job, state.generation));
            }
            self.changed.wait(&mut state);
        }
    }

    /// The job taken last, of `generation`, is decoded into `out`, which
    /// goes where nothing given was let go of since.
    fn done(&self, generation: u64, out: Vec<Out>) {
        let mut state = self.state.lock();
        state.busy = false;
        if state.generation == generation {
            state.out.extend(out);
        }
        #[cfg(test)]
        {
            state.changes += 1;
        }
        self.changed.notify_all();
        #[cfg(test)]
        crate::testing::changed();
    }

    fn generation(&self) -> u64 {
        self.state.lock().generation
    }
}

/// Says the thread's gone however it ends, so its decoder thread never
/// waits on it.
struct Gone<'a>(&'a Control);

impl Drop for Gone<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock();
        state.gone = true;
        state.busy = false;
        state.jobs.clear();
        #[cfg(test)]
        {
            state.changes += 1;
        }
        self.0.changed.notify_all();
        #[cfg(test)]
        crate::testing::changed();
    }
}

fn run(control: &Control, shared: &Arc<Shared>, name: &str, parameters: &codec::Parameters) {
    let (mut decoder, base) = match opened(parameters, true, Threading::Playback) {
        Ok((decoder, Some(_), base)) => (decoder, base),
        Ok((_, None, _)) => {
            log::info!("{name}: no second video decoder on the GPU");
            return;
        }
        Err(err) => {
            log::warn!("{name}: opening a second video decoder: {err:#}");
            return;
        }
    };
    let mut generation = control.generation();
    let mut decoded = frame::Video::empty();
    let mut errors = 0;
    while let Some((job, now)) = control.next() {
        // What it held of what was let go of goes too.
        if now != generation {
            decoder.flush();
            generation = now;
        }
        let mut out = Vec::new();
        let end = matches!(job, Job::End);
        match job {
            Job::Packet { packet, left_out } => {
                #[cfg(test)]
                {
                    shared.take(shared.slowed());
                    assert!(!shared.panics_twin(), "panicking for a test");
                }
                decoder.skip_frame(if left_out {
                    Discard::NonReference
                } else {
                    Discard::Default
                });
                let sent = match base.as_ref().and_then(|base| base.packet(&packet)) {
                    // None of it is the base layer's: an empty packet would
                    // be an error, or the end.
                    Some(base) if base.size() == 0 => Ok(()),
                    Some(base) => decoder.send_packet(&base),
                    None => decoder.send_packet(&packet),
                };
                if let Err(err) = sent {
                    log::debug!("{name}: second video decoder: {err}");
                    errors += 1;
                }
            }
            Job::End => {
                let _ = decoder.send_eof();
            }
        }
        loop {
            match decoder.receive_frame(&mut decoded) {
                Ok(()) => {
                    errors = 0;
                    #[cfg(test)]
                    shared.decoded_twinned_one();
                    out.push(Out::Frame(std::mem::replace(
                        &mut decoded,
                        frame::Video::empty(),
                    )));
                }
                Err(ffmpeg::Error::Eof) => break,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    break;
                }
                Err(err) => {
                    log::debug!("{name}: second video decoder: {err}");
                    errors += 1;
                    break;
                }
            }
        }
        // Its run's frames all out, it's ready for its next.
        if end {
            decoder.flush();
            out.push(Out::Ended);
        }
        control.done(generation, out);
        shared.ring();
        if errors >= HARDWARE_ERROR_LIMIT {
            log::warn!("{name}: the second video decoder keeps failing; decoding on one");
            return;
        }
    }
}

#[cfg(test)]
#[path = "tests/twin.rs"]
mod tests;
