//! Joins the packets of several versions of an HLS stream into one.
//!
//! The packets of each version get the streams and time bases of the first
//! input. Packets that were already passed on are left out. If a stream has
//! new setup data for its decoder, the data comes with the next packet of the
//! stream.
//!
//! For video, the setup data also comes with each keyframe while it differs
//! from that of the first input. This is necessary because a decoder that
//! opens again, for example after a seek, starts with the setup data of the
//! first input.

use ffmpeg::{Packet, Rational, codec, media};
use ffmpeg_next as ffmpeg;

/// What a stream of the first input is: what its packets are handed on as.
pub(super) struct Stream {
    pub medium: media::Type,
    pub id: codec::Id,
    pub time_base: Rational,
    /// It is subtitles, whose cues may overlap.
    pub subtitles: bool,
}

/// What of a stream was handed on: where its latest packet starts, and half
/// its length, in its time base.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reach {
    start: i64,
    half: i64,
}

impl Reach {
    /// Whether `packet`, of a stream of subtitles if `subtitles`, comes
    /// after what was handed on: it starts later, by half the last one's
    /// length but for subtitles. One with no time does.
    fn passed_by(self, packet: &Packet, subtitles: bool) -> bool {
        let Some(start) = packet.pts().or(packet.dts()) else {
            return true;
        };
        if subtitles {
            start > self.start
        } else {
            start >= self.start.saturating_add(self.half)
        }
    }
}

/// The first input's streams, and what of each was handed on.
pub(super) struct Splice {
    streams: Vec<Stream>,
    /// The time base of each stream of the input read now.
    bases: Vec<Rational>,
    /// What of each stream was handed on.
    reached: Vec<Option<Reach>>,
    /// What of each stream was handed on before the input read now opened:
    /// its packets that start before are left out.
    spliced: Option<Vec<Option<Reach>>>,
    /// The setup each stream of the first input has: what its decoders
    /// are opened with.
    first: Vec<Vec<u8>>,
    /// The setup each stream has now.
    extradata: Vec<Vec<u8>>,
    /// The new setup to hand on with a stream's next packet.
    pending: Vec<Option<Vec<u8>>>,
}

impl Splice {
    /// Creates the splice for the streams of the first input. `extradata` is
    /// the setup data of each stream.
    pub fn new(streams: Vec<Stream>, extradata: Vec<Vec<u8>>) -> Self {
        Self {
            bases: streams.iter().map(|stream| stream.time_base).collect(),
            reached: vec![None; streams.len()],
            pending: vec![None; streams.len()],
            spliced: None,
            streams,
            first: extradata.clone(),
            extradata,
        }
    }

    /// Returns the streams of the first input.
    pub fn streams(&self) -> &[Stream] {
        &self.streams
    }

    /// Returns `packet` with the stream and time base of the first input.
    ///
    /// Returns `None` if the previous input already gave this part of the
    /// stream.
    pub fn handed(&mut self, mut packet: Packet) -> Option<Packet> {
        let index = packet.stream();
        let stream = self.streams.get(index)?;
        let base = *self.bases.get(index)?;
        if base != stream.time_base {
            packet.rescale_ts(base, stream.time_base);
        }
        let before = self.spliced.as_ref().and_then(|reached| reached[index]);
        if before.is_some_and(|reach| !reach.passed_by(&packet, stream.subtitles)) {
            return None;
        }
        let pending = self.pending[index].take();
        let again = stream.medium == media::Type::Video
            && packet.is_key()
            && self.extradata[index] != self.first[index];
        if pending.is_some() || again {
            let kind = ffmpeg::ffi::AVPacketSideDataType::AV_PKT_DATA_NEW_EXTRADATA as u32;
            ffmpeg_safe::add_packet_side_data(&mut packet, kind, &self.extradata[index]);
        }
        if let Some(start) = packet.pts().or(packet.dts())
            && self.reached[index].is_none_or(|reach| start > reach.start)
        {
            let half = packet.duration() / 2;
            self.reached[index] = Some(Reach { start, half });
        }
        Some(packet)
    }

    /// Tells the splice that the packets of the next input follow.
    ///
    /// From now on, packets that start before the end of the previous input
    /// are left out.
    pub fn switched(&mut self) {
        self.spliced = Some(self.reached.clone());
    }

    /// Sets the time base and the setup data of the stream `index` in the
    /// current input.
    ///
    /// Setup data that is new for the decoder comes with the next packet of
    /// the stream.
    pub fn follow(&mut self, index: usize, base: Rational, extradata: &[u8]) {
        self.bases[index] = base;
        if extradata != self.extradata[index].as_slice() {
            self.extradata[index] = extradata.to_vec();
            self.pending[index] = Some(extradata.to_vec());
        }
    }

    /// Tells the splice that a seek happened. All packets that follow are
    /// passed on.
    pub fn seeked(&mut self) {
        self.spliced = None;
        self.reached.fill(None);
    }
}

#[cfg(test)]
#[path = "tests/splice.rs"]
mod tests;
