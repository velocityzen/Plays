//! CEA-608 and CEA-708 captions in the video's own packets
//! (`subtitles::captions`): a track of each once a packet carries them,
//! decoded, while it's picked, from the video's packets as the video is.

use ffmpeg::Packet;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::CaptionPacket;
use subtitles::Cue;
use subtitles::captions::{Captions, Cea708, Kind, Ordered, Video};

use super::StreamInfo;
use crate::media::subtitles::SubtitleDecoder;

/// The captions a video stream's packets may carry.
pub(super) struct VideoCaptions {
    /// The video stream.
    pub video: usize,
    reader: Captions,
    ordered: Ordered,
    /// A packet's pairs, read, and those of the track playing.
    pairs: Vec<u8>,
    kept: Vec<u8>,
    packet: CaptionPacket,
    /// The index of each kind's track, 608's then 708's, once a packet
    /// has carried it.
    tracks: [Option<usize>; 2],
    /// Whether each kind's been found, whose track's yet to be numbered.
    found: [bool; 2],
    /// Till 708's are found, their packets read for one service 1 writes.
    looking: Option<Cea708>,
}

/// The kinds of captions, in the order their tracks are kept.
const KINDS: [Kind; 2] = [Kind::Cea608, Kind::Cea708];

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
            kept: Vec::new(),
            packet: CaptionPacket::default(),
            tracks: [None; 2],
            found: [false; 2],
            looking: Some(Cea708::new(true)),
        })
    }

    /// Which captions track `index` is, if it's one of these.
    pub fn kind(&self, index: usize) -> Option<Kind> {
        KINDS
            .into_iter()
            .zip(self.tracks)
            .find_map(|(kind, track)| (track == Some(index)).then_some(kind))
    }

    /// A kind of captions found whose track's yet to be numbered, with
    /// its index: after those numbered before it, from `first`.
    pub fn number(&mut self, first: usize) -> Option<(usize, Kind)> {
        let at = self.found.iter().position(|found| *found)?;
        self.found[at] = false;
        let index = first + self.tracks.iter().flatten().count();
        self.tracks[at] = Some(index);
        Some((index, KINDS[at]))
    }

    /// Read a packet of the video for its pairs, decoded by `decoder`,
    /// where they're picked, into cues on the media's timeline (which
    /// starts at `offset`) in the order its pictures show. Each kind
    /// first carried is `number`ed after.
    pub fn read(
        &mut self,
        packet: &Packet,
        decoder: Option<&mut SubtitleDecoder>,
        offset: f64,
        mut cue: impl FnMut(Cue),
    ) {
        let playing = decoder
            .as_ref()
            .and_then(|decoder| self.kind(decoder.index));
        if playing.is_none() {
            // Unpicked, what's held won't follow on from the next picked.
            self.ordered.clear();
            if self.tracks.iter().all(Option::is_some) {
                return;
            }
        }
        self.pairs.clear();
        self.reader
            .read(packet.data().unwrap_or_default(), &mut self.pairs);
        self.look();
        let (Some(decoder), Some(kind)) = (decoder, playing) else {
            return;
        };
        let (made, kept) = (&mut self.packet, &mut self.kept);
        self.ordered
            .push((packet.pts(), packet.dts()), &self.pairs, |pts, pairs| {
                give(decoder, (made, kept), kind, (pts, pairs), offset, &mut cue);
            });
    }

    /// Whether the pairs read carry a kind not yet found: 608's any of
    /// its pairs, 708's a packet service 1 writes in.
    fn look(&mut self) {
        let [cea608, cea708] = &mut self.found;
        if self.tracks[0].is_none() && !*cea608 {
            *cea608 = self
                .pairs
                .iter()
                .step_by(3)
                .any(|&flags| Kind::Cea608.has(flags));
        }
        if let Some(looking) = &mut self.looking
            && looking.read(&self.pairs)
        {
            *cea708 = true;
            self.looking = None;
        }
    }

    /// At the video's end, decode what's held.
    pub fn finish(
        &mut self,
        decoder: Option<&mut SubtitleDecoder>,
        offset: f64,
        mut cue: impl FnMut(Cue),
    ) {
        let Some((decoder, kind)) = decoder.and_then(|decoder| {
            let kind = self.kind(decoder.index)?;
            Some((decoder, kind))
        }) else {
            return;
        };
        let (made, kept) = (&mut self.packet, &mut self.kept);
        self.ordered.finish(|pts, pairs| {
            give(decoder, (made, kept), kind, (pts, pairs), offset, &mut cue);
        });
    }

    /// After a seek: what's held goes.
    pub fn reset(&mut self) {
        self.ordered.clear();
    }
}

/// A picture's `pairs`, those of `kind` alone, decoded by `decoder` into
/// the cue they give, if any.
fn give(
    decoder: &mut SubtitleDecoder,
    (made, kept): (&mut CaptionPacket, &mut Vec<u8>),
    kind: Kind,
    (pts, pairs): (i64, &[u8]),
    offset: f64,
    cue: &mut impl FnMut(Cue),
) {
    kept.clear();
    kind.keep(pairs, kept);
    decoder.decode(made.of(kept, pts), offset, cue);
}

#[cfg(test)]
#[path = "tests/captions.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "tests/captions_samples.rs"]
mod samples;
