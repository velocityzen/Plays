//! Turns frames that were decoded on the GPU into pictures, on a separate
//! thread.
//!
//! The decoder works on the next frame at the same time. The slower of the two
//! steps therefore sets the speed, not both together. The thread handles one
//! frame at a time and keeps their order. A frame of an earlier seek is
//! dropped.

use std::mem;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use super::Pictures;
use crate::decoder::hooks::{Count, Counting as _, Hooks as _, changed};
use crate::decoder::{Session, Shared, VideoFrame, guarded};
use crate::frame_cache::{Decoded, FrameCache, Keeper, Made};
use crate::picture::{self, Look, Picture};

/// A frame to make a picture of, with what it shows by.
pub(super) struct Job {
    pub(super) frame: frame::Video,
    pub(super) on_gpu: bool,
    pub(super) pts: f64,
    pub(super) timestamp: Option<i64>,
    pub(super) serial: u64,
    /// On a scrub's way (`VideoFrame::lead`).
    pub(super) lead: bool,
    /// How it's converted: as its decoder thread had it then.
    pub(super) look: Look,
    /// Where its picture's kept, if it is: then of its own, not a pool's.
    pub(super) keep: Option<Keep>,
}

/// Where a picture is kept, as what.
pub(super) struct Keep {
    pub(super) cache: Arc<FrameCache>,
    pub(super) made: Made,
    pub(super) keeper: Keeper,
    /// How long its frame shows (`Decoded::duration`).
    pub(super) duration: f64,
    /// When the frame decoded before it shows (`Decoded::after`).
    pub(super) after: Option<f64>,
}

impl Keep {
    /// Keep `picture`, of the frame at `pts`: whether the cache took it.
    pub(super) fn keep(self, pts: f64, timestamp: Option<i64>, picture: &Picture) -> bool {
        let decoded = Decoded {
            pts,
            timestamp,
            picture: picture.clone(),
            duration: self.duration,
            after: self.after,
        };
        self.cache.keep(self.made, decoded, self.keeper)
    }
}

/// The thread, stopped once this is let go of, the frame it has queued
/// first.
pub(super) struct Converting {
    control: Arc<Control>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Control {
    slot: Mutex<Slot>,
    changed: Condvar,
}

#[derive(Default)]
struct Slot {
    work: Work,
    stage: Stage,
    /// How many threads wait for the picture being made, for tests.
    waiting: Count,
}

/// What it has of the frame given last.
#[derive(Default)]
enum Work {
    /// Nothing: its picture is queued, or let go of.
    #[default]
    None,
    /// The frame, which the thread has yet to take.
    Given(Job),
    /// Its picture, being made.
    Making,
}

/// How far the thread is.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Stage {
    #[default]
    Runs,
    /// Let go of: it ends once it queued what it has.
    Stopping,
    /// It ended, by a panic where it wasn't let go of.
    Gone,
}

impl Slot {
    /// Whether a frame's given whose picture isn't queued, nor let go of.
    fn busy(&self) -> bool {
        !matches!(self.work, Work::None)
    }
}

impl Converting {
    /// Make pictures for `shared`'s queue, the player `name`'s, no more
    /// than `max_short_side` short, as the block whose decoder thread this
    /// is says; `None` where no thread can be had.
    pub(super) fn spawn(
        shared: Arc<Shared>,
        name: &str,
        max_short_side: Option<u32>,
    ) -> Option<Self> {
        let control = Arc::new(Control::default());
        let tone = picture::followed();
        let thread_control = control.clone();
        let own_name = name.to_owned();
        let spawned = thread::Builder::new()
            .name(::decoders::thread_name("convert", name))
            .spawn(move || {
                if let Some(tone) = tone {
                    tone.follow();
                }
                // Gone once why is said, if it panicked.
                let _gone = Gone(&thread_control);
                guarded(&shared, &own_name, || {
                    run(&thread_control, &shared, &own_name, max_short_side);
                    Ok(())
                });
            });
        match spawned {
            Ok(thread) => Some(Self {
                control,
                thread: Some(thread),
            }),
            Err(err) => {
                log::warn!("{name}: couldn't start converting frames apart: {err}");
                None
            }
        }
    }

    /// Make a picture of `job`'s frame once the one before's is queued:
    /// whether it's given, not where the thread's gone, for it to be made
    /// where it came from.
    pub(super) fn convert(&self, job: Job) -> bool {
        let mut slot = self.control.slot.lock();
        self.control.made(&mut slot);
        if slot.stage == Stage::Gone {
            return false;
        }
        slot.work = Work::Given(job);
        self.control.changed.notify_all();
        true
    }

    /// Wait till the picture of the frame given last, if any, is queued,
    /// or let go of.
    pub(super) fn wait(&self) {
        let mut slot = self.control.slot.lock();
        self.control.made(&mut slot);
    }

    /// How many frames are given whose pictures aren't queued yet: none or
    /// one.
    pub(super) fn in_flight(&self) -> usize {
        usize::from(self.control.slot.lock().busy())
    }
}

impl Drop for Converting {
    fn drop(&mut self) {
        {
            let mut slot = self.control.slot.lock();
            if slot.stage == Stage::Runs {
                slot.stage = Stage::Stopping;
            }
        }
        self.control.changed.notify_all();
        changed();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Control {
    /// Once the picture of the frame given last, if any, is queued or let
    /// go of, or the thread's gone.
    fn made(&self, slot: &mut parking_lot::MutexGuard<Slot>) {
        let waits = slot.busy();
        if waits {
            slot.waiting.up();
            changed();
        }
        while slot.busy() {
            self.changed.wait(slot);
        }
        if waits {
            slot.waiting.down();
        }
    }

    /// The next frame given, once there's one; `None` once it stops.
    fn next(&self) -> Option<Job> {
        let mut slot = self.slot.lock();
        loop {
            if let Work::Given(job) = mem::replace(&mut slot.work, Work::None) {
                slot.work = Work::Making;
                return Some(job);
            }
            if slot.stage == Stage::Stopping {
                return None;
            }
            self.changed.wait(&mut slot);
        }
    }

    /// The frame taken last is queued, or let go of.
    fn done(&self) {
        self.slot.lock().work = Work::None;
        self.changed.notify_all();
        changed();
    }
}

/// Says the thread's gone however it ends, so its decoder thread never
/// waits on it.
struct Gone<'a>(&'a Control);

impl Drop for Gone<'_> {
    fn drop(&mut self) {
        let mut slot = self.0.slot.lock();
        slot.stage = Stage::Gone;
        slot.work = Work::None;
        self.0.changed.notify_all();
        changed();
    }
}

fn run(control: &Control, shared: &Arc<Shared>, name: &str, max_short_side: Option<u32>) {
    let mut pictures = Pictures::new(max_short_side);
    while let Some(job) = control.next() {
        make(&mut pictures, job, shared, name);
        control.done();
    }
}

/// Make `job`'s picture, keep it if it's kept, and queue it: unless a seek
/// since has let it go.
fn make(pictures: &mut Pictures, job: Job, shared: &Arc<Shared>, name: &str) {
    if !shared.queues_for(job.serial) {
        return;
    }
    shared.hooks().making_apart();
    let session = Session::apart(shared, name, job.serial);
    pictures.show.frames.set_kept(job.keep.is_some());
    let made = picture::with_look(job.look, || {
        pictures.picture(&job.frame, job.on_gpu, &session)
    });
    let Some(picture) = made else {
        return;
    };
    if let Some(keep) = job.keep {
        // Whether it's refused matters to prefetching alone, which makes
        // its pictures where they decode.
        keep.keep(job.pts, job.timestamp, &picture);
    }
    shared.hooks().made_apart();
    shared.push_frame(VideoFrame {
        pts: job.pts,
        timestamp: job.timestamp,
        serial: job.serial,
        picture,
        second_field: false,
        lead: job.lead,
    });
}

#[cfg(test)]
#[path = "tests/converting_hooks.rs"]
pub(super) mod hooks;

#[cfg(test)]
#[path = "tests/converting.rs"]
mod tests;
