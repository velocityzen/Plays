//! The re-encoded video of a part of a file, packet after packet.
//!
//! A clip that starts and ends exactly at its points uses this. The clip
//! writes the packets into its own container, with the other tracks.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use ffmpeg::Packet;
use ffmpeg_next as ffmpeg;

use super::pipeline::Pipeline;
use super::{Broken, EPSILON, Keys, Media, Out, Start};
use crate::Error;
use crate::mux::OutStream;
use crate::segments::Domain;

/// How far apart the keyframes of a clip are, in seconds, for players to seek
/// by.
const KEYFRAMES: f64 = 2.0;

/// The frames of a file's video from one time to another, encoded again.
pub(crate) struct Encoded {
    pipeline: Pipeline,
    /// The packets made, not yet asked for.
    made: VecDeque<Out>,
    /// The first time with no frame of it, in seconds.
    to: f64,
    /// Whether the source was read as far as it needs.
    read: bool,
}

impl Encoded {
    /// Opens the video that the plan of `media` re-encodes, to give its frames
    /// that show at `from` or later, and before `to`.
    pub(crate) fn open(
        media: &Media,
        (from, to): (f64, f64),
        stop: Arc<AtomicBool>,
    ) -> Result<Self, Error> {
        let keys = Keys::Every {
            period: KEYFRAMES,
            next: None,
        };
        Ok(Self {
            pipeline: Pipeline::open(media, Start::Time(from), keys, Domain::Pts, stop)?,
            made: VecDeque::new(),
            to,
            read: false,
        })
    }

    /// The parameters of the encoded stream, and the time base of its packets.
    pub(crate) fn stream(&self) -> Option<&OutStream> {
        self.pipeline.output(0)
    }

    /// The next packet, with the time at which its frame shows in seconds.
    /// `None` after the last one.
    pub(crate) fn next(&mut self) -> Result<Option<(f64, Packet)>, Error> {
        loop {
            // The encoder gives frames in the order in which they show.
            if let Some(out) = self.made.pop_front() {
                if out.time < self.to - EPSILON {
                    return Ok(Some((out.time, out.packet)));
                }
                self.read = true;
                self.made.clear();
            }
            if self.read {
                return Ok(None);
            }
            let mut outs = Vec::new();
            self.read = !self.pipeline.step(&mut outs, Broken::Fails)?;
            self.made.extend(outs);
        }
    }
}
