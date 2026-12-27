//! Prepares frames for the screen on Linux.
//!
//! A frame in memory is passed to gpui as its Y'CbCr planes, and the GPU
//! converts them. Frames that were decoded on the GPU are first copied back to
//! memory.

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::Session;
use crate::picture::Frame;
use crate::raw::ForGpu;
use crate::yuv::{self, YuvConverter};

#[derive(Default)]
pub(super) struct Frames {
    planes: YuvConverter,
    /// Whether handing ProRes RAW's mosaics to the GPU failed, after which
    /// they're developed on the CPU.
    mosaics_failed: bool,
}

impl Frames {
    /// Does nothing. On macOS, this says whether the frame cache can keep the
    /// next frames. On Linux, each frame has its own memory anyway.
    pub fn set_kept(&mut self, _: bool) {}

    /// Returns `true` if the GPU develops the sensor data of ProRes RAW. This
    /// is the case until an attempt fails.
    pub fn develops_raw(&self) -> bool {
        !self.mosaics_failed
    }

    /// Returns `None`, because Linux copies frames from the GPU back to memory
    /// first.
    pub fn on_gpu(&mut self, _: &frame::Video, _: Option<u32>, _: &Session) -> Option<Frame> {
        None
    }

    /// Returns a frame in memory as planes for the GPU, or `None` if the CPU
    /// must convert it.
    pub fn in_memory(
        &mut self,
        frame: &frame::Video,
        max_short_side: Option<u32>,
        session: &Session,
    ) -> Option<Frame> {
        if let Some(raw) = ForGpu::of(frame) {
            return yuv::mosaic(frame, &raw)
                .inspect_err(|err| {
                    log::warn!(
                        "{}: {err:#}; developing ProRes RAW on the CPU",
                        session.name
                    );
                    self.mosaics_failed = true;
                })
                .ok();
        }
        match self.planes.convert(frame, max_short_side)? {
            Ok(planes) => Some(planes),
            Err(err) => {
                log::warn!("handing the frame to the GPU failed: {err:#}");
                None
            }
        }
    }
}
