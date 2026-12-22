//! A video decoder from a pool: on the GPU where it can, in software where
//! the GPU can't open the stream, or from the next keyframe on where it
//! keeps failing on it. Opened again after a seek where one on the GPU
//! would show pictures from before it. Started on the GPU at an H.264
//! keyframe of an open GOP, it passes over the pictures shown before that
//! keyframe, which refer to pictures it never had. Its frames come out as decoded,
//! on the GPU or in memory, or all in memory (`receive_in_memory`).

use std::collections::VecDeque;
use std::ops::Deref;

use ffmpeg::util::error::EAGAIN;
use ffmpeg::{Discard, Packet, Rational, codec, frame};
use ffmpeg_next as ffmpeg;

use crate::base_layer::BaseLayer;
use crate::keyframe::Keyframes;
use crate::open::{Opening, open_pooled};
use crate::pool::{self, Pool, Pooled};
use crate::{Hardware, KEEPS_REFERENCES, ONE_AT_A_TIME, download, is_hardware_frame};

/// How many errors in a row a decoder on the GPU makes before it's given
/// up for one in software: one that only decodes on the GPU, or of a codec
/// whose frames stand alone, at its first.
pub const ERROR_LIMIT: u32 = 8;

/// How a `Decoder` opens, each time it does.
#[derive(Clone, Copy, Debug)]
pub struct Setup {
    /// What its packets' times are counted in.
    pub time_base: Rational,
    /// Frames a second of its stream, for the pool to count playback by.
    pub frame_rate: f64,
    /// The threads it decodes on.
    pub threads: Threads,
    /// What's set on its context before it opens, besides.
    pub set_up: fn(&mut codec::context::Context),
}

/// The threads a decoder decodes on, in software and on the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Threads {
    pub in_software: usize,
    pub on_gpu: usize,
}

impl Threads {
    /// `in_software` in software; on the GPU one where it decodes a frame
    /// at a time, whose frames threads would hold back, or of a codec
    /// whose frames stand alone, a frame it can't decode failing as it's
    /// given, not threads later; else as many.
    pub fn of(parameters: &codec::Parameters, in_software: usize) -> Self {
        let intra_only = ffmpeg_safe::Described::of(parameters.id()).intra_only;
        Self {
            in_software,
            on_gpu: if ONE_AT_A_TIME || intra_only {
                1
            } else {
                in_software
            },
        }
    }
}

pub struct Decoder {
    pool: &'static Pool,
    parameters: codec::Parameters,
    setup: Setup,
    decoder: Pooled,
    hardware: Option<Hardware>,
    /// What keeps HEVC of more than one layer to its base layer on the GPU,
    /// which takes that alone.
    base: Option<BaseLayer>,
    /// Which keyframes start afresh, and which pictures others refer to.
    keyframes: Option<Keyframes>,
    /// Holding pictures from before a seek, or of a stream it decoded for
    /// the pool before: opened again at the next keyframe, unless that one
    /// starts afresh.
    stale: bool,
    /// Errors in a row its decoder on the GPU made.
    errors: u32,
    /// Given up for one in software: packets passed over till a keyframe.
    keyframe_wanted: bool,
    /// The next packet is the first it decodes since it opened or let go
    /// of what it held.
    starting: bool,
    /// On the GPU, started at an H.264 keyframe that doesn't start afresh,
    /// an open GOP's: that keyframe's time. The pictures after it shown
    /// before it, till the next keyframe, refer to pictures from before it,
    /// and are passed over, as software passes over them: on the GPU
    /// (VideoToolbox) each picture after one of them fails.
    leading_before: Option<i64>,
    /// The GPU declined the stream, a size or profile it lacks, which
    /// FFmpeg decodes in software, on the threads for the GPU: opened again
    /// in software, on its threads there, at the next keyframe that closes
    /// off the pictures before it, the frames it holds taken first. Where
    /// none does, as in an open GOP's stream, it goes on as it is: a new
    /// decoder would pass over the pictures after the keyframe that refer
    /// to those before it.
    reopen_due: bool,
    /// Frames its decoder held as one took its place, given out first.
    drained: VecDeque<frame::Video>,
    /// Which frames it passes over, kept for a decoder in its place.
    discard: Discard,
    /// A frame on the GPU, before it's copied back.
    on_gpu: frame::Video,
    /// Tells it from other decoders, to the pool.
    id: u64,
    /// The GPU declined it or failed on it since it opened, for tests: a
    /// VM's VideoToolbox refuses a session now and then, as either.
    #[cfg(any(test, feature = "testing"))]
    refused: bool,
}

impl Decoder {
    /// For the stream of `parameters`, from `pool`, as `setup` says: on the
    /// GPU where `hardware` asks and it can, else in software.
    pub fn open(
        pool: &'static Pool,
        parameters: &codec::Parameters,
        hardware: bool,
        setup: Setup,
    ) -> crate::Result<Self> {
        let parameters = parameters.clone();
        let (decoder, hardware, base) = opened(pool, &parameters, setup, hardware, true)?;
        Ok(Self {
            stale: decoder.reused() && hardware.is_some() && KEEPS_REFERENCES,
            keyframes: Keyframes::of(&parameters),
            pool,
            parameters,
            setup,
            decoder,
            hardware,
            base,
            errors: 0,
            keyframe_wanted: false,
            starting: true,
            leading_before: None,
            reopen_due: false,
            drained: VecDeque::new(),
            discard: Discard::Default,
            on_gpu: frame::Video::empty(),
            id: pool::new_id(),
            #[cfg(any(test, feature = "testing"))]
            refused: false,
        })
    }

    /// The hardware it decodes on now.
    pub fn hardware(&self) -> Option<Hardware> {
        self.hardware
    }

    /// Decode with `decoder`, said to be on `hardware`: one on a GPU that
    /// isn't there, as its decoder fails.
    #[cfg(test)]
    pub(crate) fn pretend_on(&mut self, decoder: Pooled, hardware: Hardware) {
        self.decoder = decoder;
        self.hardware = Some(hardware);
    }

    /// Whether the GPU declined it or failed on it since it opened.
    #[cfg(any(test, feature = "testing"))]
    pub fn refused(&self) -> bool {
        self.refused
    }

    /// Whether it takes each packet's base layer alone: HEVC of more than
    /// one layer, on the GPU.
    pub fn base_layer_only(&self) -> bool {
        self.base.is_some()
    }

    /// Which of its stream's keyframes start afresh, and which pictures
    /// others refer to, where it can tell.
    pub fn keyframes(&self) -> Option<&Keyframes> {
        self.keyframes.as_ref()
    }

    /// Let go of what it holds, for a seek. One on the GPU that keeps the
    /// frames it refers to itself (VideoToolbox) still has them: it's
    /// opened again at the next keyframe unless that one starts afresh,
    /// as it would make frames after one that doesn't, an open GOP's, of
    /// pictures from before the seek.
    pub fn reset(&mut self) {
        self.decoder.flush();
        self.drained.clear();
        self.stale = self.hardware.is_some() && KEEPS_REFERENCES;
        self.starting = true;
    }

    /// Pass over the frames `discard` says, from the next packet on.
    pub fn skip_frame(&mut self, discard: Discard) {
        self.discard = discard;
        self.decoder.skip_frame(discard);
    }

    /// Give it `packet`, once the frames it decoded are taken: one given
    /// while it holds frames not taken, or after its end, is passed over. A
    /// packet the GPU can't decode counts against it.
    pub fn send(&mut self, packet: &Packet) {
        if self.keyframe_wanted {
            if !packet.is_key() {
                return;
            }
            self.keyframe_wanted = false;
        }
        if self.leading(packet) {
            return;
        }
        if self.reopen_due && packet.is_key() && self.closes(packet) {
            self.reopen_due = false;
            self.drain();
            self.reopened();
        }
        if self.stale && packet.is_key() {
            self.stale = false;
            self.refresh(packet);
        }
        if let Err(err) = self.sent(packet) {
            let full = matches!(err, ffmpeg::Error::Other { errno } if errno == EAGAIN);
            if full || err == ffmpeg::Error::Eof {
                // Not the GPU failing, but its frames not taken first.
                log::warn!("a video packet passed over: {err}");
                return;
            }
            log::debug!("video decode error: {err}");
            // The decoder in its place starts with the packet this one
            // failed on, where it's a keyframe: the first, where the GPU
            // can't decode the stream at all.
            if self.failed() && packet.is_key() {
                self.keyframe_wanted = false;
                if let Err(err) = self.sent(packet) {
                    log::debug!("video decode error: {err}");
                }
            }
        }
    }

    /// Tell it the stream has ended: what it holds comes out.
    pub fn send_eof(&mut self) {
        let _ = self.decoder.send_eof();
    }

    /// The next frame it decoded, as decoded, on the GPU or in memory, if
    /// one is ready.
    pub fn receive(&mut self, frame: &mut frame::Video) -> bool {
        if let Some(drained) = self.drained.pop_front() {
            *frame = drained;
            return true;
        }
        match self.decoder.receive_frame(frame) {
            Ok(()) => {
                self.errors = 0;
                if self.hardware.is_some() && !is_hardware_frame(frame) {
                    self.declined();
                }
                true
            }
            Err(ffmpeg::Error::Eof) => false,
            Err(ffmpeg::Error::Other { errno }) if errno == EAGAIN => false,
            Err(err) => {
                log::debug!("video decode error: {err}");
                self.failed();
                false
            }
        }
    }

    /// As `receive`, a frame on the GPU copied back to memory. Where that
    /// fails, it goes on in software.
    pub fn receive_in_memory(&mut self, frame: &mut frame::Video) -> bool {
        if !self.receive(frame) {
            return false;
        }
        if !is_hardware_frame(frame) {
            return true;
        }
        std::mem::swap(frame, &mut self.on_gpu);
        match download(&self.on_gpu, frame) {
            Ok(()) => true,
            Err(err) => {
                log::warn!("{err:#}");
                self.give_up_gpu();
                false
            }
        }
    }

    /// Tell the pool it's played at `rate` times real time, where it
    /// decodes on the GPU: playback the background makes room for.
    pub fn playing(&self, rate: f64) {
        if self.hardware.is_none() {
            return;
        }
        let pixels = f64::from(self.decoder.width()) * f64::from(self.decoder.height());
        self.pool
            .playing(self.id, pixels * self.setup.frame_rate * rate);
    }
    /// Open its decoder again, where it decodes now, holding nothing
    /// decoded before: it goes on from the next keyframe, the packets till
    /// then referring to pictures it doesn't hold. Kept as it was where it
    /// can't be.
    pub fn reopen(&mut self) {
        if self.reopened() {
            self.keyframe_wanted = true;
            self.starting = true;
            self.errors = 0;
        }
    }

    /// Open its decoder again, where it decodes now, at a keyframe: whether
    /// it did.
    fn reopened(&mut self) -> bool {
        let hardware = self.hardware.is_some();
        match opened(self.pool, &self.parameters, self.setup, hardware, false) {
            Ok((decoder, hardware, base)) => {
                self.decoder = decoder;
                self.decoder.skip_frame(self.discard);
                self.hardware = hardware;
                self.base = base;
                true
            }
            Err(err) => {
                log::warn!("opening the video decoder again: {err:#}");
                false
            }
        }
    }

    /// A frame of it came out in software, on the GPU: FFmpeg decodes in
    /// software what the GPU declined. Said so, not kept for the GPU, and
    /// opened again at the next keyframe where it decodes on other threads
    /// in software.
    fn declined(&mut self) {
        if let Some(Hardware { api, .. }) = self.hardware {
            log::info!("{api} declined this video; decoding in software");
        }
        #[cfg(any(test, feature = "testing"))]
        {
            self.refused = true;
        }
        self.decoder.spoil();
        self.hardware = None;
        self.stale = false;
        self.reopen_due = self.setup.threads.in_software != self.setup.threads.on_gpu;
    }

    /// Decode on `threads` from now on, its decoder opened again on them.
    pub fn set_threads(&mut self, threads: Threads) {
        self.setup.threads = threads;
        self.reopen();
    }

    /// Go on in software from the next keyframe: where its decoder on the
    /// GPU keeps failing, or a frame of it can't be copied back. Says
    /// whether it does; not where it's in software already, or no decoder
    /// there opens.
    pub fn give_up_gpu(&mut self) -> bool {
        if self.hardware.is_none() {
            return false;
        }
        #[cfg(any(test, feature = "testing"))]
        {
            self.refused = true;
        }
        // The one that failed isn't kept for reuse.
        self.decoder.spoil();
        match opened(self.pool, &self.parameters, self.setup, false, false) {
            Ok((decoder, _, _)) => {
                self.decoder = decoder;
                self.decoder.skip_frame(self.discard);
                self.hardware = None;
                self.base = None;
                self.stale = false;
                self.errors = 0;
                self.keyframe_wanted = true;
                true
            }
            Err(err) => {
                log::warn!("{err:#}");
                false
            }
        }
    }

    /// Give its decoder `packet`, or its base layer alone where it takes
    /// only that.
    fn sent(&mut self, packet: &Packet) -> Result<(), ffmpeg::Error> {
        match self.base.as_ref().and_then(|base| base.packet(packet)) {
            // None of it is the base layer's: an empty packet would be an
            // error, or the end.
            Some(base) if base.size() == 0 => Ok(()),
            Some(base) => self.decoder.send_packet(&base),
            None => self.decoder.send_packet(packet),
        }
    }

    /// Whether `packet` is shown before the keyframe of an open GOP it
    /// started at on the GPU, and follows it: one to pass over.
    fn leading(&mut self, packet: &Packet) -> bool {
        if std::mem::take(&mut self.starting) {
            let open_gop = self.hardware.is_some()
                && self.parameters.id() == codec::Id::H264
                && packet.is_key()
                && (self.keyframes.as_ref())
                    .zip(packet.data())
                    .is_some_and(|(keyframes, data)| !keyframes.starts_afresh(data));
            self.leading_before = packet.pts().filter(|_| open_gop);
            return false;
        }
        if packet.is_key() {
            self.leading_before = None;
            return false;
        }
        (self.leading_before)
            .zip(packet.pts())
            .is_some_and(|(keyframe, pts)| pts < keyframe)
    }

    /// Whether the keyframe `packet` closes off the pictures before it: none
    /// from it on refers to one before it. Where that can't be told, a
    /// codec's whose every keyframe starts afresh.
    fn closes(&self, packet: &Packet) -> bool {
        match self.keyframes.as_ref() {
            Some(keyframes) => packet.data().is_some_and(|data| keyframes.closes(data)),
            None => every_keyframe_afresh(self.parameters.id()),
        }
    }

    /// Take every frame its decoder holds, to give out before those of one
    /// in its place.
    fn drain(&mut self) {
        if self.decoder.send_eof().is_err() {
            return;
        }
        let mut frame = frame::Video::empty();
        while self.decoder.receive_frame(&mut frame).is_ok() {
            let frame = std::mem::replace(&mut frame, frame::Video::empty());
            self.drained.push_back(frame);
        }
    }

    /// At the first keyframe after a seek, `packet`: the decoder is kept
    /// if it starts afresh, else opened again.
    fn refresh(&mut self, packet: &Packet) {
        let afresh = match self.keyframes.as_ref() {
            Some(keyframes) => packet
                .data()
                .is_some_and(|data| keyframes.starts_afresh(data)),
            None => every_keyframe_afresh(self.parameters.id()),
        };
        if !afresh {
            self.reopened();
        }
    }

    /// Count an error its decoder on the GPU made: one that keeps failing
    /// (a driver that takes a stream it can't decode) is given up for one
    /// in software; one that only decodes on the GPU, or of a codec whose
    /// frames stand alone, none missing what it's made from, at once.
    /// Says whether it was.
    fn failed(&mut self) -> bool {
        let Some(Hardware { api, only }) = self.hardware else {
            return false;
        };
        #[cfg(any(test, feature = "testing"))]
        {
            self.refused = true;
        }
        self.errors += 1;
        self.decoder.spoil();
        let at_once = only || ffmpeg_safe::Described::of(self.parameters.id()).intra_only;
        if !at_once && self.errors < ERROR_LIMIT {
            return false;
        }
        let codec = format!("{:?}", self.parameters.id()).to_lowercase();
        if at_once {
            log::info!("{api} can't decode this {codec} video; decoding in software");
        } else {
            log::warn!("{api} keeps failing on this {codec} video; decoding in software");
        }
        self.give_up_gpu()
    }
}

/// Its decoder, to read.
impl Deref for Decoder {
    type Target = ffmpeg::decoder::Video;

    fn deref(&self) -> &Self::Target {
        &self.decoder
    }
}

/// Whether each keyframe of a stream of `id` starts afresh: where its
/// frames stand alone, and VP9's and AV1's, whose keyframes replace every
/// picture they refer to.
fn every_keyframe_afresh(id: codec::Id) -> bool {
    ffmpeg_safe::Described::of(id).intra_only || matches!(id, codec::Id::VP9 | codec::Id::AV1)
}

/// A decoder of the stream of `parameters` from `pool`, as `setup` says:
/// on the GPU where `hardware` asks and it can; one the pool keeps where
/// `reuse`.
fn opened(
    pool: &'static Pool,
    parameters: &codec::Parameters,
    setup: Setup,
    hardware: bool,
    reuse: bool,
) -> crate::Result<(Pooled, Option<Hardware>, Option<BaseLayer>)> {
    let threads = |on_gpu: bool| {
        if on_gpu {
            setup.threads.on_gpu
        } else {
            setup.threads.in_software
        }
    };
    let set_up = |context: &mut codec::context::Context| {
        // SAFETY: the context is valid and not yet opened; its packets'
        // time base is a pair of numbers.
        unsafe { (*context.as_mut_ptr()).pkt_timebase = setup.time_base.into() };
        (setup.set_up)(context);
    };
    let opening = Opening {
        hardware,
        threads: &threads,
        set_up: &set_up,
    };
    open_pooled(pool, parameters, opening, reuse)
}

#[cfg(test)]
#[path = "tests/decoder.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/decoder_samples.rs"]
mod samples;

#[cfg(test)]
#[path = "tests/decoder_properties.rs"]
mod properties;
