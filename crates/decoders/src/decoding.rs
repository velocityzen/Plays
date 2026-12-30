//! A video decoder on its own thread, with a queue of packets and a queue of
//! frames.
//!
//! [`Decoding`] accepts packets without delay, and the caller takes the frames
//! when they are ready. The thread pauses while too many frames wait in the
//! queue ([`Options::max_ahead`]). The number of frames can be higher than
//! this limit, because one packet can give several frames.
//!
//! After a seek, [`Decoding::clear`] removes all waiting packets and frames.

use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use ffmpeg::{Discard, Packet, frame};
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use crate::{Decoder, thread_name};

/// A task for the decoding thread.
pub enum Job {
    /// Decode `packet`. If `left_out` is `true`, the picture is decoded only
    /// if other pictures refer to it.
    Packet { packet: Packet, left_out: bool },
    /// Return all frames of the packets so far. The decoder then starts again
    /// for new packets.
    End,
}

/// A result of the decoding thread.
pub enum Out {
    /// A decoded frame. The frames come in the order in which they are shown.
    Frame(frame::Video),
    /// The answer to [`Job::End`], after all frames before it.
    Ended,
}

/// Gets reports from the decoding thread. The methods run on that thread, and
/// do nothing by default.
pub trait Watch: Send + Sync {
    /// Runs after a job is done and its frames are in the queue. It also runs
    /// when the thread ends.
    fn ring(&self) {}
    /// Runs if the thread stops because of a panic. `why` is the message of
    /// the panic.
    fn failed(&self, why: &str) {
        let _ = why;
    }
    /// Runs before a packet is decoded.
    fn packet(&self) {}
    /// Runs after a frame is decoded.
    fn frame(&self) {}
    /// Runs if the decoder changed to software although [`Options::gpu_only`]
    /// is set. The thread stops after the current job.
    fn declined(&self) {}
}

/// Gets no reports.
impl Watch for () {}

/// The options of the decoding thread.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// The number of frames in the queue at which the thread stops taking
    /// packets. The minimum is 1.
    pub max_ahead: usize,
    /// Whether to copy the frames from the GPU to main memory.
    pub in_memory: bool,
    /// Whether the thread stops if the decoder works in software, from the
    /// start or after a change.
    pub gpu_only: bool,
    /// Whether the video plays at normal speed. The thread then tells the
    /// pool, so that decoding in the background leaves enough capacity.
    pub playing: bool,
}

/// A decoder that runs on its own thread. The thread stops when this value is
/// dropped.
pub struct Decoding {
    control: Arc<Control>,
    thread: Option<JoinHandle<()>>,
}

struct Control {
    state: Mutex<State>,
    changed: Condvar,
    max_ahead: usize,
}

#[derive(Default)]
struct State {
    /// Given, not yet decoded.
    jobs: VecDeque<Job>,
    /// Decoded, not yet taken.
    out: VecDeque<Out>,
    stage: Stage,
    /// Why the thread panicked, where it did.
    failure: Option<String>,
    /// How many times what it was given was let go of, for the thread to
    /// let go of the job it's decoding.
    generation: u64,
    /// How many jobs the thread took and did, and whether it's gone.
    changes: u64,
}

/// How far the thread is.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Stage {
    /// It opens its decoder.
    #[default]
    Opening,
    /// Its decoder's open, and it waits for a job, or for room.
    Ready,
    /// Decoding a job taken off `jobs`.
    Decoding,
    /// Let go of: it ends once it did the job it's at.
    Stopping,
    /// It ended: let go of, or its decoder couldn't be opened, left the
    /// GPU where it decodes there alone, or panicked.
    Gone,
}

impl State {
    fn frames_out(&self) -> usize {
        (self.out.iter())
            .filter(|out| matches!(out, Out::Frame(_)))
            .count()
    }

    /// Whether everything given is out and taken, or the thread's gone.
    fn idle(&self) -> bool {
        self.stage == Stage::Gone
            || (self.jobs.is_empty() && self.stage != Stage::Decoding && self.out.is_empty())
    }
}

/// A view of a decoding thread for another thread.
///
/// It is useful for tests that advance a clock while the thread decodes.
#[derive(Clone)]
pub struct Seen(Arc<Control>);

impl Seen {
    /// Returns `true` if the thread decodes a job, or can start one now. It
    /// cannot start one while too many frames wait in the queue.
    pub fn is_working(&self) -> bool {
        let state = self.0.state.lock();
        match state.stage {
            Stage::Opening | Stage::Ready => {
                !state.jobs.is_empty() && state.frames_out() < self.0.max_ahead
            }
            Stage::Decoding => true,
            Stage::Stopping | Stage::Gone => false,
        }
    }

    /// Returns a number that grows each time the thread starts or completes a
    /// job, and when it ends.
    ///
    /// The content of the queues changes with each of these steps.
    pub fn changes(&self) -> u64 {
        self.0.state.lock().changes
    }
}

impl Decoding {
    /// Starts a thread that decodes with the decoder from `open`.
    ///
    /// `open` runs on the new thread. If it returns `None`, the thread ends
    /// immediately. `name` is a part of the thread name and of the log
    /// messages. `watch` gets the reports of the thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the system cannot start the thread.
    pub fn spawn(
        name: &str,
        open: impl FnOnce() -> Option<Decoder> + Send + 'static,
        options: Options,
        watch: Arc<dyn Watch>,
    ) -> std::io::Result<Self> {
        let control = Arc::new(Control {
            state: Mutex::default(),
            changed: Condvar::new(),
            max_ahead: options.max_ahead.max(1),
        });
        let thread_control = control.clone();
        let own_name = name.to_owned();
        let thread = thread::Builder::new()
            .name(thread_name("decode", name))
            .spawn(move || {
                let control = &*thread_control;
                // Gone however it ends.
                let _gone = Gone(control, &*watch);
                let ran = panic::catch_unwind(AssertUnwindSafe(|| {
                    run(control, &own_name, open, options, &*watch);
                }));
                if let Err(panic) = ran {
                    let why = threads::panic_message(&*panic);
                    if !control.fail(why) {
                        return;
                    }
                    log::error!("{own_name}: the video decoder stopped: {why}");
                    watch.failed(why);
                }
            })?;
        Ok(Self {
            control,
            thread: Some(thread),
        })
    }

    /// Adds a job to the queue. Returns `false` if the thread has ended, and
    /// does not add the job in that case.
    pub fn give(&self, job: Job) -> bool {
        let mut state = self.control.state.lock();
        if state.stage == Stage::Gone {
            return false;
        }
        state.jobs.push_back(job);
        self.control.changed.notify_all();
        true
    }

    /// Takes the next result, or returns `None` if none is ready.
    pub fn take(&self) -> Option<Out> {
        let mut state = self.control.state.lock();
        let out = state.out.pop_front();
        if out.is_some() {
            self.control.changed.notify_all();
        }
        out
    }

    /// Waits for the next result and takes it.
    ///
    /// Returns `None` if the thread has ended, or if all jobs are done and all
    /// results are taken.
    pub fn next_out(&self) -> Option<Out> {
        let mut state = self.control.state.lock();
        loop {
            if let Some(out) = state.out.pop_front() {
                self.control.changed.notify_all();
                return Some(out);
            }
            if state.idle() {
                return None;
            }
            self.control.changed.wait(&mut state);
        }
    }

    /// Waits until the decoder is open. Returns `false` if the thread ended
    /// instead.
    pub fn wait_until_open(&self) -> bool {
        let mut state = self.control.state.lock();
        while state.stage == Stage::Opening {
            self.control.changed.wait(&mut state);
        }
        state.stage != Stage::Gone
    }

    /// Returns the number of packets that wait in the queue.
    pub fn waiting(&self) -> usize {
        let state = self.control.state.lock();
        (state.jobs.iter())
            .filter(|job| matches!(job, Job::Packet { .. }))
            .count()
    }

    /// Returns the number of frames in the queue at which the thread stops
    /// taking packets.
    pub fn max_ahead(&self) -> usize {
        self.control.max_ahead
    }

    /// Returns `true` if all jobs are done and all results are taken, or if
    /// the thread has ended.
    ///
    /// The decoder can still hold frames in this state, because some frames
    /// come out only after later packets.
    pub fn is_idle(&self) -> bool {
        self.control.state.lock().idle()
    }

    /// Removes all jobs and all results from the queues. Call this after a
    /// seek.
    ///
    /// The result of a job that runs at this moment is discarded too.
    pub fn clear(&self) {
        let mut state = self.control.state.lock();
        state.jobs.clear();
        state.out.clear();
        state.generation += 1;
        self.control.changed.notify_all();
    }

    /// Returns `true` if the thread has ended.
    pub fn is_finished(&self) -> bool {
        self.control.state.lock().stage == Stage::Gone
    }

    /// Returns the message of the panic that ended the thread, or `None` if
    /// there was no panic.
    pub fn failure(&self) -> Option<String> {
        self.control.state.lock().failure.clone()
    }

    /// Returns a view of the thread that other threads can use.
    pub fn seen(&self) -> Seen {
        Seen(self.control.clone())
    }
}

impl Drop for Decoding {
    fn drop(&mut self) {
        {
            let mut state = self.control.state.lock();
            if state.stage != Stage::Gone {
                state.stage = Stage::Stopping;
            }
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
    /// there's one and fewer than `max_ahead` frames out; `None` once it
    /// stops.
    fn next(&self) -> Option<(Job, u64)> {
        let mut state = self.state.lock();
        loop {
            if state.stage == Stage::Stopping {
                return None;
            }
            if state.frames_out() < self.max_ahead
                && let Some(job) = state.jobs.pop_front()
            {
                state.stage = Stage::Decoding;
                state.changes += 1;
                return Some((job, state.generation));
            }
            self.changed.wait(&mut state);
        }
    }

    /// The job taken last, of `generation`, is decoded into `out`, which
    /// goes where nothing given was let go of since.
    fn done(&self, generation: u64, out: Vec<Out>) {
        let mut state = self.state.lock();
        if state.stage == Stage::Decoding {
            state.stage = Stage::Ready;
        }
        if state.generation == generation {
            state.out.extend(out);
        }
        state.changes += 1;
        self.changed.notify_all();
    }

    /// The thread panicked, for `why`: says so, unless it was let go of.
    fn fail(&self, why: &str) -> bool {
        let mut state = self.state.lock();
        let heard = state.stage != Stage::Stopping;
        if heard {
            state.failure = Some(why.to_owned());
        }
        heard
    }

    fn opened(&self) -> u64 {
        let mut state = self.state.lock();
        if state.stage == Stage::Opening {
            state.stage = Stage::Ready;
        }
        self.changed.notify_all();
        state.generation
    }
}

/// Says the thread's gone however it ends, so that nothing waits on it.
struct Gone<'a>(&'a Control, &'a dyn Watch);

impl Drop for Gone<'_> {
    fn drop(&mut self) {
        {
            let mut state = self.0.state.lock();
            state.stage = Stage::Gone;
            state.jobs.clear();
            state.changes += 1;
        }
        self.0.changed.notify_all();
        self.1.ring();
    }
}

fn run(
    control: &Control,
    name: &str,
    open: impl FnOnce() -> Option<Decoder>,
    options: Options,
    watch: &dyn Watch,
) {
    let Some(mut decoder) = open() else {
        return;
    };
    if options.gpu_only && decoder.hardware().is_none() {
        log::warn!("{name}: its video decoder opened in software; it stops");
        return;
    }
    let mut generation = control.opened();
    let mut decoded = frame::Video::empty();
    while let Some((job, now)) = control.next() {
        // What it held of what was let go of goes too.
        if now != generation {
            decoder.reset();
            generation = now;
        }
        let end = matches!(job, Job::End);
        match job {
            Job::Packet { packet, left_out } => {
                watch.packet();
                decoder.set_skip_frame(if left_out {
                    Discard::NonReference
                } else {
                    Discard::Default
                });
                decoder.send(&packet);
            }
            Job::End => decoder.send_eof(),
        }
        let mut out = Vec::new();
        while if options.in_memory {
            decoder.receive_in_memory(&mut decoded)
        } else {
            decoder.receive(&mut decoded)
        } {
            watch.frame();
            if options.playing {
                decoder.report_playing(1.0);
            }
            out.push(Out::Frame(std::mem::replace(
                &mut decoded,
                frame::Video::empty(),
            )));
        }
        // All out, it's ready for what's given next.
        if end {
            decoder.reset();
            out.push(Out::Ended);
        }
        let declined = options.gpu_only && decoder.hardware().is_none();
        if declined {
            watch.declined();
        }
        control.done(generation, out);
        watch.ring();
        if declined {
            log::warn!("{name}: its video decoder keeps failing on the GPU; it stops");
            return;
        }
    }
}

#[cfg(test)]
#[path = "tests/decoding.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/decoding_properties.rs"]
mod properties;
