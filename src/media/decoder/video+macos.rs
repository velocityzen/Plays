//! macOS draws frames decoded on the GPU, and HDR ones in memory, as
//! surfaces, ProRes RAW's mosaics among them, which gpui develops as it
//! draws them.

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::{Session, output_size};
use crate::media::picture::Frame;
use crate::media::raw::ForGpu;
use crate::media::{dovi, hdr, videotoolbox};

/// Turns frames into surfaces, each converter made on first use.
#[derive(Default)]
pub(super) struct Frames {
    /// For hardware frames; `Err` once that failed, after which frames are
    /// copied to memory instead.
    surfaces: Option<Result<videotoolbox::Converter, ()>>,
    /// For HDR frames in memory, to show as bright; as `surfaces`, `Err`
    /// once that failed.
    uploads: Option<Result<videotoolbox::Converter, ()>>,
    /// For ProRes RAW's mosaics, to develop on the GPU; `Err` once that
    /// failed, after which they're developed on the CPU.
    mosaics: Option<Result<videotoolbox::Mosaics, ()>>,
}

impl Frames {
    /// Whether ProRes RAW's mosaics are handed to the GPU to develop: till
    /// that fails.
    pub fn develops_raw(&self) -> bool {
        !matches!(self.mosaics, Some(Err(())))
    }

    /// A hardware frame converted without it leaving the GPU. `None` if
    /// that isn't possible, in which case it never is again for this video.
    pub fn on_gpu(
        &mut self,
        frame: &frame::Video,
        max_short_side: Option<u32>,
        session: &Session,
    ) -> Option<Frame> {
        let (width, height) = output_size(
            frame.width(),
            frame.height(),
            frame.aspect_ratio(),
            max_short_side,
        );
        let converter = self
            .surfaces
            .get_or_insert_with(|| {
                videotoolbox::Converter::new().map_err(|err| {
                    log::warn!("{}: {err:#}; copying frames from the GPU", session.name)
                })
            })
            .as_mut()
            .ok()?;
        match converter.convert(frame, width, height) {
            Ok(surface) => Some(surface),
            Err(err) => {
                log::warn!("{}: {err:#}; copying frames from the GPU", session.name);
                self.surfaces = Some(Err(()));
                None
            }
        }
    }

    /// An HDR frame in memory as a surface, to show as bright as one
    /// decoded on the GPU; `None` for SDR, or if that isn't possible, in
    /// which case it never is again for this video.
    pub fn in_memory(
        &mut self,
        frame: &frame::Video,
        max_short_side: Option<u32>,
        session: &Session,
    ) -> Option<Frame> {
        if let Some(raw) = ForGpu::of(frame) {
            let mosaics = self
                .mosaics
                .get_or_insert(Ok(videotoolbox::Mosaics::default()));
            let made = mosaics.as_mut().ok()?.upload(frame, &raw);
            return made
                .inspect_err(|err| {
                    log::warn!(
                        "{}: {err:#}; developing ProRes RAW on the CPU",
                        session.name
                    );
                    self.mosaics = Some(Err(()));
                })
                .ok();
        }
        if hdr::Transfer::of(frame).is_none() && dovi::reshaping(frame).is_none() {
            return None;
        }
        let converter = self
            .uploads
            .get_or_insert_with(|| {
                videotoolbox::Converter::new().map_err(|err| {
                    log::warn!("{}: {err:#}; tone mapping HDR on the CPU", session.name)
                })
            })
            .as_mut()
            .ok()?;
        let (width, height) = output_size(
            frame.width(),
            frame.height(),
            frame.aspect_ratio(),
            max_short_side,
        );
        match converter.upload(frame, width, height) {
            Ok(surface) => Some(surface),
            Err(err) => {
                log::warn!("{}: {err:#}; tone mapping HDR on the CPU", session.name);
                self.uploads = Some(Err(()));
                None
            }
        }
    }
}
