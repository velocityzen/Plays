//! Develops the frames of ProRes RAW, which contain sensor data, into
//! pictures.
//!
//! This happens on the GPU while a frame is drawn, or on the CPU if the GPU
//! cannot do it.

use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::Session;
use crate::raw::{Developed, Developer, ForGpu};

pub(super) struct Developing {
    developer: Developer,
    /// Whether they may be developed on the GPU, as hardware decoding is
    /// on.
    on_gpu: bool,
    /// Whether developing has failed, said once.
    failed: bool,
    /// What they develop into, as last reported.
    said: Option<Developed>,
}

impl Developing {
    pub(super) fn new(on_gpu: bool) -> Self {
        Self {
            developer: Developer::default(),
            on_gpu,
            failed: false,
            said: None,
        }
    }

    /// Develop `frame`, if it's ProRes RAW's: on the GPU as it's drawn,
    /// its mosaic handed over as it is, where `draws` says that develops
    /// it; else here, its picture in memory then. Whether it was, and the
    /// size it's drawn at; `None` where that fails.
    pub(super) fn develop(
        &mut self,
        frame: &mut frame::Video,
        draws: bool,
        session: &Session,
    ) -> Option<(bool, (u32, u32))> {
        let for_gpu = (self.on_gpu && draws).then(|| ForGpu::of(frame)).flatten();
        let developed = match &for_gpu {
            Some(raw) => Ok(Some(raw.developed)),
            None => self.developer.develop(frame),
        };
        match developed {
            Ok(developed) => {
                self.report(developed, session);
                let size = for_gpu.map_or((frame.width(), frame.height()), |raw| raw.size);
                Some((developed.is_some(), size))
            }
            Err(err) => {
                if !std::mem::replace(&mut self.failed, true) {
                    log::warn!("{}: {err:#}", session.name);
                }
                None
            }
        }
    }

    /// Say what they develop into, as it changes.
    fn report(&mut self, developed: Option<Developed>, session: &Session) {
        let Some(developed) = developed else {
            return;
        };
        if self.said.replace(developed) != Some(developed) {
            session.shared.update_info(move |info| {
                if let Some(video) = &mut info.video_details {
                    video.develop_into(developed);
                }
            });
        }
    }
}
