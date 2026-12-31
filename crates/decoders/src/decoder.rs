//! A video decoder that changes to software if the GPU fails.

use std::collections::VecDeque;
use std::ops::Deref;
use std::sync::Arc;

use ffmpeg::util::error::EAGAIN;
use ffmpeg::{Discard, Packet, Rational, codec, frame};
use ffmpeg_next as ffmpeg;

use crate::base_layer::BaseLayer;
use crate::keyframe::Keyframes;
use crate::open::{Opening, open_pooled};
use crate::pool::{self, Pool, Pooled};
use crate::{Hardware, KEEPS_REFERENCES, ONE_AT_A_TIME, download, is_hardware_frame};

/// The number of errors in a row after which a [`Decoder`] stops using the
/// GPU.
///
/// It stops after the first error if the decoder works only on the GPU, or if
/// each frame of the codec can be decoded alone.
pub const ERROR_LIMIT: u32 = 8;

/// The most packets it keeps for a decoder in software, while the GPU gives
/// no frame: more than a decoder holds back before its first one, with the
/// errors that give it up.
const KEPT_LIMIT: usize = 32;

/// The settings that a [`Decoder`] uses each time it opens.
#[derive(Clone, Copy, Debug)]
pub struct Setup {
    /// The unit of the packet times.
    pub time_base: Rational,
    /// The number of frames per second in the stream. The pool uses it to
    /// estimate the load of playback.
    pub frame_rate: f64,
    /// The number of threads.
    pub threads: Threads,
    /// Changes the context of the decoder before it opens.
    pub set_up: fn(&mut codec::context::Context),
}

/// The number of threads that a decoder uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Threads {
    /// The number of threads in software.
    pub in_software: usize,
    /// The number of threads on the GPU.
    pub on_gpu: usize,
}

impl Threads {
    /// Returns good thread counts for a stream, with `in_software` threads in
    /// software.
    ///
    /// On the GPU, the count is 1 in two cases, and `in_software` in all
    /// others. The first case is hardware that decodes one frame at a time,
    /// where more threads only delay the frames. The second is a codec whose
    /// frames can each be decoded alone, so that an error appears at the
    /// packet that caused it.
    pub fn of(parameters: &codec::Parameters, in_software: usize) -> Self {
        let intra_only = ffmpeg_safe::CodecDescription::of(parameters.id()).intra_only;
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

/// Decodes the video of one stream.
///
/// The decoder uses the GPU if possible. It changes to software if the GPU
/// cannot open the stream or keeps failing. If the GPU gave no frame since the
/// keyframe that decoding started at, software starts at that keyframe, and no
/// frame is lost. Otherwise decoding continues at the next keyframe.
///
/// After a seek, call [`reset`](Self::reset). A decoder on the GPU can still
/// have pictures from before the seek. If the next keyframe depends on them,
/// the decoder opens again by itself.
///
/// Decoding on the GPU can start at a keyframe of an open GOP in H.264. The
/// decoder then leaves out the pictures that are shown before that keyframe,
/// because they refer to pictures that it does not have.
///
/// The settings of the current FFmpeg decoder are available through [`Deref`].
pub struct Decoder {
    pool: Arc<Pool>,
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
    /// The packets it got on the GPU from a keyframe on, while no frame has
    /// come out since: what one in software starts with if the GPU fails on
    /// all of them. The next keyframe can be far away, or never come.
    unshown: Option<Vec<Packet>>,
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
    /// Opens a decoder for the stream with `parameters`.
    ///
    /// The decoder comes from `pool` and returns to it later. `hardware` is
    /// whether to use the GPU if possible.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg has no decoder for the codec, or cannot open
    /// it in software either.
    pub fn open(
        pool: &Arc<Pool>,
        parameters: &codec::Parameters,
        hardware: bool,
        setup: Setup,
    ) -> crate::Result<Self> {
        let parameters = parameters.clone();
        let (decoder, hardware, base) = opened(pool, &parameters, setup, hardware, true)?;
        Ok(Self {
            stale: decoder.reused() && hardware.is_some() && KEEPS_REFERENCES,
            keyframes: Keyframes::of(&parameters),
            pool: Arc::clone(pool),
            parameters,
            setup,
            decoder,
            hardware,
            base,
            errors: 0,
            unshown: None,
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

    /// Returns the pool that the decoder returns to.
    pub fn pool(&self) -> &Arc<Pool> {
        &self.pool
    }

    /// Returns the hardware that the decoder uses now, or `None` if it works
    /// in software.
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

    /// Returns `true` if the GPU has refused the stream or failed since the
    /// decoder opened. This is only for tests.
    #[cfg(any(test, feature = "testing"))]
    pub fn refused(&self) -> bool {
        self.refused
    }

    /// Returns `true` if the decoder uses only the base layer of each packet.
    /// This is the case for HEVC streams with several layers on the GPU.
    pub fn base_layer_only(&self) -> bool {
        self.base.is_some()
    }

    /// Returns the value that examines the keyframes of the stream, or `None`
    /// if the stream is not H.264 or HEVC.
    pub fn keyframes(&self) -> Option<&Keyframes> {
        self.keyframes.as_ref()
    }

    /// Removes all packets and frames that the decoder holds. Call this after
    /// a seek, or to continue after [`send_eof`](Self::send_eof).
    ///
    /// VideoToolbox keeps its reference frames in spite of this. In that case,
    /// the decoder opens again at the next keyframe, unless decoding can start
    /// there without earlier frames.
    pub fn reset(&mut self) {
        self.decoder.flush();
        self.drained.clear();
        self.unshown = None;
        self.stale = self.hardware.is_some() && KEEPS_REFERENCES;
        self.starting = true;
    }

    /// Sets which frames the decoder leaves out, starting with the next
    /// packet.
    pub fn set_skip_frame(&mut self, discard: Discard) {
        self.discard = discard;
        self.decoder.skip_frame(discard);
    }

    /// Sends a packet to the decoder.
    ///
    /// Take all available frames first. The packet is ignored if the decoder
    /// still holds frames that nobody took, or if [`send_eof`](Self::send_eof)
    /// was called before. If the decoder changed to software after the GPU gave
    /// frames, all packets before the next keyframe are also ignored.
    ///
    /// If the packet cannot be decoded, the function logs the error. Too many
    /// errors on the GPU make the decoder change to software.
    pub fn send(&mut self, packet: &Packet) {
        if self.keyframe_wanted {
            if !packet.is_key() {
                return;
            }
            self.keyframe_wanted = false;
        }
        let starting = self.starting;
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
        self.keep(packet, starting);
        if let Err(err) = self.sent(packet) {
            let full = matches!(err, ffmpeg::Error::Other { errno } if errno == EAGAIN);
            if full || err == ffmpeg::Error::Eof {
                // Not the GPU failing, but its frames not taken first.
                log::warn!("a video packet passed over: {err}");
                return;
            }
            log::debug!("video decode error: {err}");
            // The decoder in its place starts with the packet this one
            // failed on, where it's a keyframe.
            if self.failed() && !self.start_over() && packet.is_key() {
                self.keyframe_wanted = false;
                if let Err(err) = self.sent(packet) {
                    log::debug!("video decode error: {err}");
                }
            }
        }
    }

    /// Tells the decoder that the stream has ended, so that it returns the
    /// frames that it still holds.
    pub fn send_eof(&mut self) {
        let _ = self.decoder.send_eof();
    }

    /// Writes the next decoded frame to `frame`, and returns `true` if there
    /// is one.
    ///
    /// The pixels can be in GPU memory or in main memory. Use
    /// [`is_hardware_frame`] to find out.
    pub fn receive(&mut self, frame: &mut frame::Video) -> bool {
        if let Some(drained) = self.drained.pop_front() {
            *frame = drained;
            return true;
        }
        match self.decoder.receive_frame(frame) {
            Ok(()) => {
                self.errors = 0;
                self.unshown = None;
                if self.hardware.is_some() && !is_hardware_frame(frame) {
                    self.declined();
                }
                true
            }
            Err(ffmpeg::Error::Eof) => {
                // All there is, too little to reach the limit of errors.
                let nothing = self.errors > 0 && self.unshown.is_some();
                if !(nothing && self.give_up_gpu() && self.start_over()) {
                    return false;
                }
                self.send_eof();
                self.receive(frame)
            }
            Err(ffmpeg::Error::Other { errno }) if errno == EAGAIN => false,
            Err(err) => {
                log::debug!("video decode error: {err}");
                self.failed() && self.start_over() && self.receive(frame)
            }
        }
    }

    /// Writes the next decoded frame to `frame` in main memory, and returns
    /// `true` if there is one.
    ///
    /// A frame in GPU memory is copied. If this fails, the decoder changes to
    /// software, and the frame is lost.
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

    /// Tells the pool that this decoder is used for playback, at `rate` times
    /// the normal speed.
    ///
    /// Decoding in the background then leaves enough capacity for it. Call
    /// this regularly while the video plays, because the pool forgets it after
    /// 250 ms. The call has no effect if the decoder works in software.
    pub fn report_playing(&self, rate: f64) {
        if self.hardware.is_none() {
            return;
        }
        let pixels = f64::from(self.decoder.width()) * f64::from(self.decoder.height());
        self.pool
            .report_playing(self.id, pixels * self.setup.frame_rate * rate);
    }
    /// Opens the decoder again, in the same place (GPU or software) and
    /// without any earlier pictures.
    ///
    /// Decoding continues at the next keyframe, and all packets before it are
    /// ignored. If the decoder cannot be opened, the old one stays.
    pub fn reopen(&mut self) {
        if self.reopened() {
            self.keyframe_wanted = true;
            self.starting = true;
            self.unshown = None;
            self.errors = 0;
        }
    }

    /// Open its decoder again, where it decodes now, at a keyframe: whether
    /// it did.
    fn reopened(&mut self) -> bool {
        let hardware = self.hardware.is_some();
        match opened(&self.pool, &self.parameters, self.setup, hardware, false) {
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

    /// Changes the number of threads. This opens the decoder again, as
    /// [`reopen`](Self::reopen) does.
    pub fn set_threads(&mut self, threads: Threads) {
        self.setup.threads = threads;
        self.reopen();
    }

    /// Changes to a decoder in software, and returns `true` if this succeeded.
    ///
    /// Decoding continues at the next keyframe. Returns `false` if the decoder
    /// already works in software, or if no software decoder can be opened.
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
        match opened(&self.pool, &self.parameters, self.setup, false, false) {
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

    /// Keep `packet` for a decoder in software, while the GPU gives no frame:
    /// from the keyframe it starts at, `starting`, or one after an error.
    fn keep(&mut self, packet: &Packet, starting: bool) {
        if self.hardware.is_none() {
            return;
        }
        match &mut self.unshown {
            Some(kept) if kept.len() < KEPT_LIMIT => kept.push(packet.clone()),
            Some(_) => self.unshown = None,
            None if packet.is_key() && (starting || self.errors > 0) => {
                self.unshown = Some(vec![packet.clone()]);
            }
            None => {}
        }
    }

    /// Given up for a decoder in software: give that one the packets that
    /// the GPU made no frame of, its frames to be given out first. Says
    /// whether there were any; else it goes on at the next keyframe.
    fn start_over(&mut self) -> bool {
        let Some(kept) = self.unshown.take() else {
            return false;
        };
        self.keyframe_wanted = false;
        for packet in &kept {
            if let Err(err) = self.sent(packet) {
                log::debug!("video decode error: {err}");
            }
            self.take_out();
        }
        true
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
        if self.decoder.send_eof().is_ok() {
            self.take_out();
        }
    }

    /// Take the frames its decoder has ready, to give out first.
    fn take_out(&mut self) {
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
        let at_once = only || ffmpeg_safe::CodecDescription::of(self.parameters.id()).intra_only;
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
    ffmpeg_safe::CodecDescription::of(id).intra_only
        || matches!(id, codec::Id::VP9 | codec::Id::AV1)
}

/// A decoder of the stream of `parameters` from `pool`, as `setup` says:
/// on the GPU where `hardware` asks and it can; one the pool keeps where
/// `reuse`.
fn opened(
    pool: &Arc<Pool>,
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
        devices: hardware.then(|| pool.devices()),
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
