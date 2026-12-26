//! A `Decoder` on a thread of its own, between a queue of packets and a
//! queue of frames: whoever gives it packets goes on with other work while
//! it decodes them, and takes its frames as they come out. It decodes no
//! packet while so many frames are out, not taken: one packet's frames may
//! take it past them, as all its end's do at once. Let go of, as after a
//! seek, what it was given and hasn't decoded goes, and so do the frames
//! of it, whenever they come out.

use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use ffmpeg::{Discard, Packet, frame};
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use crate::{Decoder, thread_name};

/// What the decoder's given: a packet, of which only the frames others
/// refer to are decoded where it's `left_out`; or the end of the packets
/// given till now, after which it decodes afresh.
pub enum Job {
    Packet { packet: Packet, left_out: bool },
    End,
}

/// What comes out: a frame, in turn, or the end given, once every frame
/// before it is out.
pub enum Out {
    Frame(frame::Video),
    Ended,
}

/// Told what the thread does, on the thread.
pub trait Watch: Send + Sync {
    /// A job's done, its frames out, or the thread's gone.
    fn ring(&self) {}
    /// The thread stopped on a panic, which said `why`.
    fn failed(&self, why: &str) {
        let _ = why;
    }
    /// A packet's about to be decoded.
    fn packet(&self) {}
    /// A frame came out.
    fn frame(&self) {}
    /// Its decoder went on in software, where it's to decode on the GPU
    /// alone: it stops once what came out is to be taken.
    fn declined(&self) {}
}

/// How the thread decodes.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// How many frames out, not taken, keep it from decoding the next
    /// packet: one at least.
    pub most_ahead: usize,
    /// Its frames copied back to memory from the GPU.
    pub in_memory: bool,
    /// Its thread stops once its decoder goes on in software, or where it
    /// opened there.
    pub gpu_only: bool,
    /// It tells the pool it's played at real time, as it decodes on the
    /// GPU.
    pub playing: bool,
}

/// The thread, stopped once this is let go of.
pub struct Decoding {
    control: Arc<Control>,
    thread: Option<JoinHandle<()>>,
}

struct Control {
    state: Mutex<State>,
    changed: Condvar,
    most_ahead: usize,
}

#[derive(Default)]
struct State {
    /// Given, not yet decoded.
    jobs: VecDeque<Job>,
    /// Decoded, not yet taken.
    out: VecDeque<Out>,
    stage: Stage,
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

/// What another thread sees of it, while the thread that gives it packets
/// waits on it: for a test that steps a time as it decodes.
#[derive(Clone)]
pub struct Seen(Arc<Control>);

impl Seen {
    /// Whether the thread has work: a job it decodes, or one it can take,
    /// fewer frames out than it decodes ahead.
    pub fn at_work(&self) -> bool {
        let state = self.0.state.lock();
        match state.stage {
            Stage::Opening | Stage::Ready => {
                !state.jobs.is_empty() && state.frames_out() < self.0.most_ahead
            }
            Stage::Decoding => true,
            Stage::Stopping | Stage::Gone => false,
        }
    }

    /// How many jobs the thread took and did, and whether it's gone: what
    /// it holds and lets out changes with each.
    pub fn changes(&self) -> u64 {
        self.0.state.lock().changes
    }
}

impl Decoding {
    /// Decode with the decoder `open` gives, on a thread named for `name`,
    /// as `options` say, telling `watch`. The thread's gone at once where
    /// `open` gives none.
    pub fn spawn(
        name: &str,
        open: impl FnOnce() -> Option<Decoder> + Send + 'static,
        options: Options,
        watch: Arc<dyn Watch>,
    ) -> std::io::Result<Self> {
        let control = Arc::new(Control {
            state: Mutex::default(),
            changed: Condvar::new(),
            most_ahead: options.most_ahead.max(1),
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
                if let Err(panic) = ran
                    && control.state.lock().stage != Stage::Stopping
                {
                    let why = threads::panic_message(&*panic);
                    log::error!("{own_name}: the video decoder stopped: {why}");
                    watch.failed(why);
                }
            })?;
        Ok(Self {
            control,
            thread: Some(thread),
        })
    }

    /// Give it `job`: whether it's taken, not where it's gone.
    pub fn give(&self, job: Job) -> bool {
        let mut state = self.control.state.lock();
        if state.stage == Stage::Gone {
            return false;
        }
        state.jobs.push_back(job);
        self.control.changed.notify_all();
        true
    }

    /// What's come out first, if anything has.
    pub fn take(&self) -> Option<Out> {
        let mut state = self.control.state.lock();
        let out = state.out.pop_front();
        if out.is_some() {
            self.control.changed.notify_all();
        }
        out
    }

    /// What comes out first, once something has; `None` once the thread's
    /// gone, or all it was given is out and taken.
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

    /// Wait till its decoder's open: false where the thread's gone instead.
    pub fn opened(&self) -> bool {
        let mut state = self.control.state.lock();
        while state.stage == Stage::Opening {
            self.control.changed.wait(&mut state);
        }
        state.stage != Stage::Gone
    }

    /// How many packets it's given that it hasn't started decoding.
    pub fn waiting(&self) -> usize {
        let state = self.control.state.lock();
        (state.jobs.iter())
            .filter(|job| matches!(job, Job::Packet { .. }))
            .count()
    }

    /// How many frames out, not taken, keep it from decoding the next
    /// packet.
    pub fn most_ahead(&self) -> usize {
        self.control.most_ahead
    }

    /// Whether everything given is out and taken, or the thread's gone, as
    /// far as it goes: what
    /// it decodes is in its frames' order, and a packet's frame may come
    /// out after the next is given.
    pub fn idle(&self) -> bool {
        self.control.state.lock().idle()
    }

    /// Let go of what it's given and hasn't taken: after a seek.
    pub fn let_go(&self) {
        let mut state = self.control.state.lock();
        state.jobs.clear();
        state.out.clear();
        state.generation += 1;
        self.control.changed.notify_all();
    }

    /// Whether the thread's ended.
    pub fn gone(&self) -> bool {
        self.control.state.lock().stage == Stage::Gone
    }

    /// What another thread sees of it.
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
    /// there's one and fewer than `most_ahead` frames out; `None` once it
    /// stops.
    fn next(&self) -> Option<(Job, u64)> {
        let mut state = self.state.lock();
        loop {
            if state.stage == Stage::Stopping {
                return None;
            }
            if state.frames_out() < self.most_ahead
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
                decoder.skip_frame(if left_out {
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
                decoder.playing(1.0);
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
