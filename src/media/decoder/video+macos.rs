//! macOS draws frames as surfaces: those decoded on the GPU, and those in
//! memory, HDR and SDR 4:2:0, copied into pooled buffers rather than made
//! pictures of anew; ProRes RAW's mosaics among them, which gpui develops
//! as it draws them.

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
    /// Whether the frames it makes from now on may be kept, as long as
    /// the frame cache keeps them: each then a surface of its own.
    pub fn set_kept(&mut self, kept: bool) {
        self.kept = kept;
    }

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
        converter.set_kept(self.kept);
        let converted = converter.convert(frame, width, height);
        #[cfg(test)]
        let converted = converted.and_then(|surface| match session.shared.fails_converting() {
            true => Err(anyhow::anyhow!("failing for a test")),
            false => Ok(surface),
        });
        match converted {
            Ok(surface) => Some(surface),
            Err(err) => {
                log::warn!("{}: {err:#}; copying frames from the GPU", session.name);
                self.surfaces = Some(Err(()));
                None
            }
        }
    }

    /// A frame in memory as a surface, as one decoded on the GPU is: HDR
    /// as bright, and SDR 4:2:0 drawn where it is, with no picture made of
    /// it in memory. `None` for SDR of more chroma, whose picture keeps it
    /// where a surface's 4:2:0 wouldn't, or if that isn't possible, in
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
