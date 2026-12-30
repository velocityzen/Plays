//! Combines Dolby Vision profile 7 video with its enhancement layer.
//!
//! The enhancement layer has its own decoder. Each frame of the video waits
//! until its layer is decoded, and is then combined with it.

use std::collections::VecDeque;

use enhancement::{Composing, Found, Layers};
use ffmpeg::{Packet, frame};
use ffmpeg_next as ffmpeg;

use super::Session;
use crate::details::Enhancement;
use crate::picture;

/// Frames waiting for their enhancement layer at most, past which the
/// oldest shows without it: more than its decoder's threads hold back.
const MAX_WAITING: usize = 12;

/// A frame waiting for its enhancement layer, with what it shows by.
pub(super) struct Waiting {
    pub(super) frame: frame::Video,
    pub(super) pts: f64,
    pub(super) timestamp: Option<i64>,
    pub(super) on_gpu: bool,
    /// On a scrub's way (`VideoFrame::lead`).
    pub(super) lead: bool,
}

/// A video's enhancement layer, and the frames waiting for it.
pub(super) struct Enhanced {
    layers: Layers,
    /// Frames to show once their enhancement layer is decoded, in order.
    waiting: VecDeque<Waiting>,
    /// The last frame composed of the two layers.
    composed: frame::Video,
    /// How the frames before were composed, kept for the next.
    composing: Composing,
    /// Whether composing has failed, said once.
    failed: bool,
    /// The kind of the layers, as last reported.
    said: Option<Enhancement>,
}

impl Enhanced {
    pub(super) fn new(layers: Layers) -> Self {
        Self {
            layers,
            waiting: VecDeque::new(),
            composed: frame::Video::empty(),
            composing: Composing::default(),
            failed: false,
            said: None,
        }
    }

    /// Its stream, when it has one of its own, whose packets come with the
    /// video's.
    pub(super) fn stream(&self) -> Option<usize> {
        self.layers.stream
    }

    pub(super) fn decode(&mut self, packet: &Packet) {
        self.layers.decode(packet);
    }

    /// After a seek.
    pub(super) fn reset(&mut self) {
        self.layers.reset();
        self.waiting.clear();
    }

    /// The packets ended.
    pub(super) fn finish(&mut self) {
        self.layers.finish();
    }

    /// Have a frame wait for its layer, after those that do.
    pub(super) fn wait(&mut self, frame: Waiting) {
        self.waiting.push_back(frame);
    }

    /// The next frame whose layer has been decoded, with it, or whose
    /// won't be, without. A scrub doesn't wait.
    pub(super) fn take(&mut self, scrub: bool) -> Option<(Waiting, Option<frame::Video>)> {
        let found = match self.waiting.front()?.timestamp {
            Some(timestamp) => self.layers.take(timestamp),
            None => Found::Missing,
        };
        let layer = match found {
            Found::Later if !scrub && self.waiting.len() < MAX_WAITING => return None,
            Found::Frame(frame) => Some(frame),
            Found::Later | Found::Missing => None,
        };
        Some((self.waiting.pop_front()?, layer))
    }

    /// `base`, in memory, composed with its `layer`; `None` if they don't
    /// compose.
    pub(super) fn compose(
        &mut self,
        base: &frame::Video,
        layer: &frame::Video,
        session: &Session,
    ) -> Option<&frame::Video> {
        // The RPU comes with the base layer in one track, with the
        // enhancement layer in two.
        let composer = match self.composing.of(base) {
            Some(composer) => composer,
            None => self.composing.of(layer)?,
        };
        let kind = kind(self.said, composer.changes_picture());
        if self.said.replace(kind) != Some(kind) {
            session.shared.update_info(move |info| {
                if let Some(video) = &mut info.video_details {
                    video.enhancement = Some(kind);
                }
            });
        }
        // On the threads that convert pictures.
        let composed = &mut self.composed;
        if let Err(err) = picture::in_pool(|| composer.compose(base, layer, composed)) {
            if !std::mem::replace(&mut self.failed, true) {
                log::warn!("{}: {err:#}; showing the base layer", session.name);
            }
            return None;
        }
        Some(&self.composed)
    }
}

/// The kind of the layers after a picture that its layer `changes` or not,
/// where the ones before it `said` theirs. A full layer can leave the
/// pictures of a shot as they are.
fn kind(said: Option<Enhancement>, changes: bool) -> Enhancement {
    if changes {
        Enhancement::Full
    } else {
        said.unwrap_or(Enhancement::Minimal)
    }
}

#[cfg(test)]
#[path = "tests/enhanced.rs"]
mod tests;
