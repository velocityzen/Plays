//! Prepares frames for the screen on macOS.
//!
//! macOS draws a frame as a surface, which is a picture in GPU memory. Frames
//! that were decoded on the GPU already are surfaces. HDR frames and SDR
//! frames in 4:2:0 that are in memory are copied into reused surfaces. The
//! sensor data of ProRes RAW also becomes a surface, and gpui develops it when
//! it draws the frame.

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::{Session, output_size};
use crate::decoder::hooks::Hooks as _;
use crate::picture::Frame;
use crate::raw::ForGpu;
use crate::{dovi, hdr, videotoolbox};

/// Turns frames into surfaces, each converter made on first use.
#[derive(Default)]
pub(super) struct Frames {
    /// For hardware frames; `Err` once that failed, after which frames are
    /// copied to memory instead.
    surfaces: Option<Result<videotoolbox::Converter, ()>>,
    /// For frames in memory: HDR's to show as bright, and any to draw
    /// where it is; as `surfaces`, `Err` once that failed.
    uploads: Option<Result<videotoolbox::Converter, ()>>,
    /// For ProRes RAW's mosaics, to develop on the GPU; `Err` once that
    /// failed, after which they're developed on the CPU.
    mosaics: Option<Result<videotoolbox::Mosaics, ()>>,
    /// Whether the frames it makes may be kept.
    kept: bool,
}

impl Frames {
    /// Sets whether the frame cache can keep the next frames. Each frame then
    /// gets its own surface.
    pub fn set_kept(&mut self, kept: bool) {
        self.kept = kept;
    }

    /// Returns `true` if the GPU develops the sensor data of ProRes RAW. This
    /// is the case until an attempt fails.
    pub fn develops_raw(&self) -> bool {
        !matches!(self.mosaics, Some(Err(())))
    }

    /// Converts a frame that was decoded on the GPU, without a copy to memory.
    ///
    /// Returns `None` if this fails. It is then not tried again for this
    /// video.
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
        converter.set_kept(self.kept);
        let converted = session
            .shared
            .hooks()
            .converted(converter.convert(frame, width, height));
        match converted {
            Ok(surface) => Some(surface),
            Err(err) => {
                log::warn!("{}: {err:#}; copying frames from the GPU", session.name);
                self.surfaces = Some(Err(()));
                None
            }
        }
    }

    /// Copies a frame in memory to a surface.
    ///
    /// HDR keeps its brightness in this way. Returns `None` for an SDR frame
    /// that is not in 4:2:0, because it loses color detail in a surface. Also
    /// returns `None` if the copy fails. It is then not tried again for this
    /// video.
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
            let mosaics = mosaics.as_mut().ok()?;
            mosaics.set_kept(self.kept);
            let made = mosaics.upload(frame, &raw);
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
        let hdr = hdr::Transfer::of(frame).is_some() || dovi::reshaping(frame).is_some();
        if !hdr && !ffmpeg_safe::is_420(frame) {
            return None;
        }
        let converter = self
            .uploads
            .get_or_insert_with(|| {
                videotoolbox::Converter::new().map_err(|err| {
                    log::warn!("{}: {err:#}; converting frames on the CPU", session.name)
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
        converter.set_kept(self.kept);
        match converter.upload(frame, width, height) {
            Ok(surface) => Some(surface),
            Err(err) => {
                log::warn!("{}: {err:#}; converting frames on the CPU", session.name);
                self.uploads = Some(Err(()));
                None
            }
        }
    }
}
