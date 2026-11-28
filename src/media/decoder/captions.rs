//! CEA-608 captions in the video's own packets (`subtitles::captions`): a
//! track of their own once a packet carries any, decoded, while they're
//! picked, from the video's packets as the video is.

use ffmpeg::Packet;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::CaptionPacket;
use subtitles::Cue;
use subtitles::captions::{Captions, Ordered, Video};

use super::StreamInfo;
use crate::media::subtitles::SubtitleDecoder;

/// The captions a video stream's packets may carry.
pub(super) struct VideoCaptions {
    /// The video stream.
    pub video: usize,
    reader: Captions,
    ordered: Ordered,
    /// A packet's pairs, read.
    pairs: Vec<u8>,
    packet: CaptionPacket,
    /// Their track's index, once a packet has carried any.
    pub track: Option<usize>,
}

impl VideoCaptions {
    /// The captions `stream` may carry, if its codec can.
    pub fn of(stream: &StreamInfo) -> Option<Self> {
        let parameters = &stream.parameters;
        let video = Video::named(parameters.id().name())?;
        Some(Self {
            video: stream.index,
            reader: Captions::new(video, ffmpeg_safe::extradata(parameters)),
            ordered: Ordered::default(),
            pairs: Vec::new(),
            packet: CaptionPacket::default(),
            track: None,
        })
    }

    /// Read a packet of the video for its pairs, decoded by `decoder`,
    /// where they're picked, into cues on the media's timeline (which
    /// starts at `offset`) in the order its pictures show. Says whether
    /// it's the first to carry any.
    pub fn read(
        &mut self,
        packet: &Packet,
        decoder: Option<&mut SubtitleDecoder>,
        offset: f64,
        mut cue: impl FnMut(Cue),
    ) -> bool {
        if decoder.is_none() {
            // Unpicked, what's held won't follow on from the next picked.
            self.ordered.clear();
            if self.track.is_some() {
                return false;
            }
        }
        self.pairs.clear();
        self.reader
            .read(packet.data().unwrap_or_default(), &mut self.pairs);
        let found = self.track.is_none() && !self.pairs.is_empty();
        if let Some(decoder) = decoder {
            let made = &mut self.packet;
            self.ordered
                .push((packet.pts(), packet.dts()), &self.pairs, |pts, pairs| {
                    if let Some(decoded) = decoder.decode(made.of(pairs, pts), offset) {
                        cue(decoded);
                    }
                });
        }
        found
    }

    /// At the video's end, decode what's held.
    pub fn finish(
        &mut self,
        decoder: Option<&mut SubtitleDecoder>,
        offset: f64,
        mut cue: impl FnMut(Cue),
    ) {
        let Some(decoder) = decoder else {
            return;
        };
        let made = &mut self.packet;
        self.ordered.finish(|pts, pairs| {
            if let Some(decoded) = decoder.decode(made.of(pairs, pts), offset) {
                cue(decoded);
            }
        });
    }

    /// After a seek: what's held goes.
    pub fn reset(&mut self) {
        self.ordered.clear();
    }
}

#[cfg(test)]
#[path = "tests/captions.rs"]
pub(crate) mod tests;
