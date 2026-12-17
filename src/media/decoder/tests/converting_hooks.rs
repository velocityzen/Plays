//! What a test sees of the thread a player's pictures are made on apart,
//! and the frames it gives the thread.

use std::sync::Arc;

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::{Control, Converting, Job};
use crate::media::picture::Look;

impl Job {
    /// A grey frame in memory, at `pts`, for the seek `serial`.
    pub(in crate::media::decoder) fn grey(pts: f64, serial: u64) -> Self {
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

impl Converting {
    /// What a test sees of it from another thread.
    pub(in crate::media::decoder) fn watch(&self) -> Watch {
        Watch(self.control.clone())
    }
}

/// What a test sees of the thread from another, while the thread that
/// gives it frames may wait on it.
#[derive(Clone)]
pub(in crate::media::decoder) struct Watch(Arc<Control>);

impl Watch {
    /// Whether a frame's given whose picture isn't queued, and whether a
    /// thread waits for it to be.
    pub(in crate::media::decoder) fn making(&self) -> (bool, bool) {
        let slot = self.0.slot.lock();
        let busy = slot.busy && !slot.gone;
        (busy, busy && slot.waiting.get() > 0)
    }

    /// Whether it's been let go of, to stop once it's queued what it has.
    pub(in crate::media::decoder) fn stopped(&self) -> bool {
        self.0.slot.lock().stop
    }
}
