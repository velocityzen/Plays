//! A player's frames decoded on the GPU made into pictures on a thread of
//! their own, the next frame decoding meanwhile: one comes out as often as
//! the slower of the two takes, not as both do. A frame at a time, queued
//! in the order given; one of a seek since let go of, unmade.

use std::sync::Arc;
use std::thread::{self, JoinHandle};

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use super::Pictures;
use crate::media::decoder::{Session, Shared, VideoFrame, guarded};
use crate::media::frame_cache::{Decoded, FrameCache, Keeper, Made};
use crate::media::picture::{self, Look, Picture};

/// A frame to make a picture of, with what it shows by.
pub(super) struct Job {
    pub(super) frame: frame::Video,
    pub(super) on_gpu: bool,
    pub(super) pts: f64,
    pub(super) timestamp: Option<i64>,
    pub(super) serial: u64,
    /// A scrub's keyframe, shown first (`VideoFrame::lead`).
    pub(super) lead: bool,
    /// How it's converted: as its decoder thread had it then.
    pub(super) look: Look,
    /// Where its picture's kept, if it is: then of its own, not a pool's.
    pub(super) keep: Option<Keep>,
}

impl Job {
    /// A grey frame in memory, at `pts`, for the seek `serial`, for tests.
    #[cfg(test)]
    pub(super) fn grey(pts: f64, serial: u64) -> Self {
        let mut frame = frame::Video::new(ffmpeg::format::Pixel::YUV420P, 64, 36);
        for index in 0..3 {
            if let Some((plane, _)) = ffmpeg_safe::plane_mut(&mut frame, index) {
                plane.fill(128);
            }
        }
        Self {
            frame,
            on_gpu: false,
            pts,
            timestamp: Some((pts * 25.0).round() as i64),
            serial,
            lead: false,
            look: Look::now(),
            keep: None,
        }
    }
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
    job: Option<Job>,
    /// A frame's given whose picture isn't queued, nor let go of.
    busy: bool,
    stop: bool,
    /// The thread's ended, by a panic.
    gone: bool,
    /// How many threads wait for the picture being made, for tests.
    #[cfg(test)]
    waiting: usize,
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
            .name(format!("convert {name}"))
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
        if slot.gone {
            return false;
        }
        slot.busy = true;
        slot.job = Some(job);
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
        let slot = self.control.slot.lock();
        usize::from(slot.busy && !slot.gone)
    }

    /// What a test sees of it from another thread.
    #[cfg(test)]
    pub(super) fn watch(&self) -> Watch {
        Watch(self.control.clone())
    }
}

/// What a test sees of the thread from another, while the thread that
/// gives it frames may wait on it.
#[cfg(test)]
#[derive(Clone)]
pub(in crate::media::decoder) struct Watch(Arc<Control>);

#[cfg(test)]
impl Watch {
    /// Whether a frame's given whose picture isn't queued, and whether a
    /// thread waits for it to be.
    pub(in crate::media::decoder) fn making(&self) -> (bool, bool) {
        let slot = self.0.slot.lock();
        let busy = slot.busy && !slot.gone;
        (busy, busy && slot.waiting > 0)
    }

    /// Whether it's been let go of, to stop once it's queued what it has.
    pub(in crate::media::decoder) fn stopped(&self) -> bool {
        self.0.slot.lock().stop
    }
}

impl Drop for Converting {
    fn drop(&mut self) {
        self.control.slot.lock().stop = true;
        self.control.changed.notify_all();
        #[cfg(test)]
        crate::testing::changed();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Control {
    /// Once the picture of the frame given last, if any, is queued or let
    /// go of, or the thread's gone.
    fn made(&self, slot: &mut parking_lot::MutexGuard<Slot>) {
        #[cfg(test)]
        let waits = slot.busy && !slot.gone;
        #[cfg(test)]
        if waits {
            slot.waiting += 1;
            crate::testing::changed();
        }
        while slot.busy && !slot.gone {
            self.changed.wait(slot);
        }
        #[cfg(test)]
        if waits {
            slot.waiting -= 1;
        }
    }

    /// The next frame given, once there's one; `None` once it stops.
    fn next(&self) -> Option<Job> {
        let mut slot = self.slot.lock();
        loop {
            if let Some(job) = slot.job.take() {
                return Some(job);
            }
            if slot.stop {
                return None;
            }
            self.changed.wait(&mut slot);
        }
    }

    /// The frame taken last is queued, or let go of.
    fn done(&self) {
        self.slot.lock().busy = false;
        self.changed.notify_all();
        #[cfg(test)]
        crate::testing::changed();
    }
}

/// Says the thread's gone however it ends, so its decoder thread never
/// waits on it.
struct Gone<'a>(&'a Control);

impl Drop for Gone<'_> {
    fn drop(&mut self) {
        let mut slot = self.0.slot.lock();
        slot.gone = true;
        slot.busy = false;
        slot.job = None;
        self.0.changed.notify_all();
        #[cfg(test)]
        crate::testing::changed();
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
    #[cfg(test)]
    assert!(!shared.panics_converting(), "panicking for a test");
    let session = Session::apart(shared, name, job.serial);
    pictures.show.frames.set_kept(job.keep.is_some());
    let made = picture::looking(job.look, || {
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
    #[cfg(test)]
    shared.made_apart_one();
    shared.push_frame(VideoFrame {
        pts: job.pts,
        timestamp: job.timestamp,
        serial: job.serial,
        picture,
        lead: job.lead,
    });
}

#[cfg(test)]
#[path = "tests/converting.rs"]
mod tests;
