//! Linux hands frames in memory to gpui as their Y'CbCr planes, for the
//! GPU to convert; frames decoded on the GPU are copied back first.

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::Session;
use crate::media::picture::Frame;
use crate::media::raw::ForGpu;
use crate::media::yuv::{self, YuvConverter};

#[derive(Default)]
pub(super) struct Frames {
    planes: YuvConverter,
    /// Whether handing ProRes RAW's mosaics to the GPU failed, after which
    /// they're developed on the CPU.
    mosaics_failed: bool,
}

impl Frames {
    /// Whether the frames it makes from now on may be kept, as long as
    /// the frame cache keeps them: frames in memory are each their own
    /// already, let go of as they're dropped.
    pub fn set_kept(&mut self, _: bool) {}

    /// Whether ProRes RAW's mosaics are handed to the GPU to develop: as
    /// other frames' planes are, till that fails.
    pub fn develops_raw(&self) -> bool {
        !self.mosaics_failed
    }

    /// None: frames decoded on the GPU are copied back to draw.
    pub fn on_gpu(&mut self, _: &frame::Video, _: Option<u32>, _: &Session) -> Option<Frame> {
        None
    }

    /// A frame in memory as its planes, for the GPU to convert; none where
    /// that fails, for the CPU to convert it.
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
