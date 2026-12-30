//! Filters the frames of a video in order.
//!
//! A deinterlaced frame needs the frames before and after it. The filter
//! therefore keeps each frame until the next one arrives.
//!
//! If a frame cannot be filtered, it is returned without changes, and the
//! reason is logged once.

use ffmpeg_next::frame;

#[cfg(target_os = "macos")]
#[path = "filter+macos.rs"]
mod os;

#[cfg(target_os = "linux")]
#[path = "filter+linux.rs"]
mod os;

use crate::layout;
use crate::{Deband, Deblock, Filters};
use os::{Gpu, Planes};
#[cfg(target_os = "macos")]
pub use os::{buffer_layout, pixel_buffer, pixel_buffer_pool};

/// A frame that is ready to show.
pub struct Filtered {
    /// The frame. It is not marked as interlaced if it was filtered.
    pub frame: frame::Video,
    /// The time when the frame is shown, in the unit of the times for
    /// [`Filter::push`].
    pub time: f64,
    /// Whether this is the second field of an interlaced frame. It is shown
    /// halfway between that frame and the next one.
    pub second: bool,
}

/// A frame given, held to be filtered or as the one before that.
struct Held {
    frame: frame::Video,
    time: f64,
    /// Whether it's interlaced, top field first.
    fields: Option<bool>,
    /// On the GPU, deblocked as asked, once it's had to be.
    planes: Option<Planes>,
}

/// Filters the frames of one video.
///
/// The GPU is used only when the first frame needs it. If there is no GPU, the
/// frames are returned without changes.
pub struct Filter {
    filters: Filters,
    /// How long a frame shows, in the times frames are given with, where
    /// the frame after it doesn't say.
    duration: f64,
    /// Made once there's something to do; `Err` once that failed.
    gpu: Option<Result<Gpu, ()>>,
    /// The frame before the one held.
    before: Option<Held>,
    /// The last frame given, waiting for the one after it.
    held: Option<Held>,
    /// Whether a frame couldn't be filtered, said once.
    warned: bool,
}

impl Filter {
    /// Creates a filter.
    ///
    /// `duration` is the duration of a frame, in the unit of the times for
    /// [`push`](Self::push). It is used if the time of the next frame is not
    /// known or not plausible.
    pub fn new(filters: Filters, duration: f64) -> Self {
        Self {
            filters,
            duration,
            gpu: None,
            before: None,
            held: None,
            warned: false,
        }
    }

    /// Changes the filters for the next frames. If they are different, this
    /// removes the frame that the filter keeps, as [`reset`](Self::reset)
    /// does.
    pub fn set(&mut self, filters: Filters) {
        if filters != self.filters {
            self.filters = filters;
            self.reset();
        }
    }

    /// Removes the frames that the filter keeps. Call this after a seek.
    pub fn reset(&mut self) {
        self.before = None;
        self.held = None;
    }

    /// Filters a frame that is shown at `time`, and returns the frames that
    /// are ready.
    ///
    /// Without deinterlacing, this is the frame itself. With deinterlacing,
    /// the result belongs to the previous frame, and is empty for the first
    /// one. An interlaced frame becomes two frames, and a progressive one
    /// stays one frame.
    ///
    /// If a frame cannot be read from GPU memory, the function logs this once
    /// and returns the frame without changes, after the frame that it keeps.
    pub fn push(&mut self, frame: &frame::Video, time: f64) -> Vec<Filtered> {
        let Some(frame) = self.reachable(frame) else {
            // As if the video stopped before it and began again after.
            let mut ready = self.finish();
            ready.extend(layout::reference(frame).map(|frame| as_is(frame, time)));
            return ready;
        };
        if !self.filters.any() {
            return vec![as_is(frame, time)];
        }
        if !self.filters.deinterlace {
            return vec![self.filtered(frame, time)];
        }
        let mut next = Held {
            fields: layout::fields(&frame),
            frame,
            time,
            planes: None,
        };
        if self.filters.deblock != Deblock::Off || self.filters.deband != Deband::Off {
            self.make_planes(&mut next);
        }
        let ready = match self.held.take() {
            Some(held) => self.release(held, Some(&mut next)),
            None => Vec::new(),
        };
        self.held = Some(next);
        ready
    }

    /// Returns the last frames. Call this after the last frame of the video.
    pub fn finish(&mut self) -> Vec<Filtered> {
        let ready = match self.held.take() {
            Some(held) => self.release(held, None),
            None => Vec::new(),
        };
        self.before = None;
        ready
    }

    /// `frame` where the GPU can read it: on a hardware surface the GPU
    /// takes, as it is; on another, copied into memory.
    fn reachable(&mut self, frame: &frame::Video) -> Option<frame::Video> {
        let reached = if layout::on_hardware(frame) && !os::takes(frame) && self.filters.any() {
            layout::in_memory(frame)
        } else {
            layout::reference(frame)
        };
        if reached.is_none() {
            self.warn("a frame couldn't be read");
        }
        reached
    }

    /// The GPU, made the first time; None if it can't be.
    fn gpu(gpu: &mut Option<Result<Gpu, ()>>) -> Option<&mut Gpu> {
        gpu.get_or_insert_with(|| {
            Gpu::new().map_err(|err| log::warn!("{err}; video isn't filtered"))
        })
        .as_mut()
        .ok()
    }

    /// Say once that frames go as they are, for `why`.
    fn warn(&mut self, why: &str) {
        if !std::mem::replace(&mut self.warned, true) {
            log::warn!("{why}; frames are shown as they are");
        }
    }

    /// `frame`, which shows at `time`, deblocked and debanded as asked.
    fn filtered(&mut self, frame: frame::Video, time: f64) -> Filtered {
        let Filters {
            deblock, deband, ..
        } = self.filters;
        let made = Self::gpu(&mut self.gpu).map(|gpu| {
            let planes = gpu.planes(&frame, deblock)?;
            finished(gpu, &planes, deband, &frame)
        });
        match made {
            Some(Ok(made)) => progressive(made, time, false),
            Some(Err(err)) => {
                self.warn(&err);
                as_is(frame, time)
            }
            None => as_is(frame, time),
        }
    }

    /// Put `held`'s planes on the GPU, deblocked as asked, where they
    /// aren't yet: whether they are.
    fn make_planes(&mut self, held: &mut Held) -> bool {
        if held.planes.is_some() {
            return true;
        }
        let deblock = self.filters.deblock;
        let made = Self::gpu(&mut self.gpu).map(|gpu| gpu.planes(&held.frame, deblock));
        match made {
            Some(Ok(planes)) => held.planes = Some(planes),
            Some(Err(err)) => self.warn(&err),
            None => {}
        }
        held.planes.is_some()
    }

    /// Filter `held` now `next`, the frame after it, has come, if any has:
    /// its fields, deinterlaced, or itself, filtered otherwise as asked. It's
    /// kept as the frame before the next.
    fn release(&mut self, mut held: Held, next: Option<&mut Held>) -> Vec<Filtered> {
        let ready = match held.fields {
            Some(top_first) => self.deinterlaced(&mut held, next, top_first),
            None => vec![self.progressive(&held)],
        };
        self.before = Some(held);
        ready
    }

    /// `held` as it is, a progressive frame: deblocked, if it was, and
    /// debanded as asked.
    fn progressive(&mut self, held: &Held) -> Filtered {
        let deband = self.filters.deband;
        let made = match (&held.planes, Self::gpu(&mut self.gpu)) {
            (Some(planes), Some(gpu)) => Some(finished(gpu, planes, deband, &held.frame)),
            _ => None,
        };
        match made {
            Some(Ok(made)) => progressive(made, held.time, false),
            Some(Err(err)) => {
                self.warn(&err);
                held_as_is(held)
            }
            None => held_as_is(held),
        }
    }

    /// `held`'s two fields, each made a frame, from it and the frames
    /// either side of it, `next` the one after.
    fn deinterlaced(
        &mut self,
        held: &mut Held,
        mut next: Option<&mut Held>,
        top_first: bool,
    ) -> Vec<Filtered> {
        if !self.make_planes(held) {
            return vec![held_as_is(held)];
        }
        let mut before = self.before.take();
        for neighbour in [before.as_mut(), next.as_deref_mut()].into_iter().flatten() {
            self.make_planes(neighbour);
        }
        self.before = before;
        let step = next
            .as_ref()
            .map(|next| next.time - held.time)
            .filter(|step| *step > 0.0 && *step <= 4.0 * self.duration)
            .unwrap_or(self.duration);
        let Some(planes) = &held.planes else {
            return vec![held_as_is(held)];
        };
        let around = [
            neighbour(self.before.as_ref(), planes),
            planes,
            neighbour(next.as_deref(), planes),
        ];
        let deband = self.filters.deband;
        let made = Self::gpu(&mut self.gpu).map(|gpu| {
            let [first, second] = gpu.fields(around, top_first)?;
            Ok::<_, String>([
                finished(gpu, &first, deband, &held.frame)?,
                finished(gpu, &second, deband, &held.frame)?,
            ])
        });
        match made {
            Some(Ok([first, second])) => vec![
                progressive(first, held.time, false),
                progressive(second, held.time + step / 2.0, true),
            ],
            Some(Err(err)) => {
                self.warn(&err);
                vec![held_as_is(held)]
            }
            None => vec![held_as_is(held)],
        }
    }
}

/// `planes`, otherwise filtered, debanded as `deband` says, last so that
/// nothing sharpens the bands again: a frame like `like`.
fn finished(
    gpu: &mut Gpu,
    planes: &Planes,
    deband: Deband,
    like: &frame::Video,
) -> Result<frame::Video, String> {
    if deband == Deband::Off {
        return gpu.frame(planes, like);
    }
    let made = gpu.debanded(planes, deband)?;
    gpu.frame(&made, like)
}

/// The planes of `other`, a frame beside one of `planes`, if it's one of
/// the same size and format, as where a stream changes it isn't: else
/// `planes` stand in for them.
fn neighbour<'a>(other: Option<&'a Held>, planes: &'a Planes) -> &'a Planes {
    other
        .and_then(|other| other.planes.as_ref())
        .filter(|other| other.layout() == planes.layout())
        .unwrap_or(planes)
}

/// `frame`, a field or a frame made progressive, showing at `time`.
fn progressive(mut frame: frame::Video, time: f64, second: bool) -> Filtered {
    layout::progressive(&mut frame);
    Filtered {
        frame,
        time,
        second,
    }
}

fn as_is(frame: frame::Video, time: f64) -> Filtered {
    Filtered {
        frame,
        time,
        second: false,
    }
}

/// The frame held, given back as it is.
fn held_as_is(held: &Held) -> Filtered {
    let frame = layout::reference(&held.frame).unwrap_or_else(frame::Video::empty);
    as_is(frame, held.time)
}

#[cfg(test)]
#[path = "tests/filter.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/filter_samples.rs"]
mod samples;
