//! Decodes the enhancement layer and finds the frame for each picture of the
//! base layer.
//!
//! The enhancement layer can be in the track of the base layer, as in Matroska
//! files from Blu-ray discs. The FFmpeg filter `dovi_split` then separates it.
//! It can also have its own track, as in the transport streams of a Blu-ray
//! disc and in MP4 files.
//!
//! The enhancement layer is decoded in software. It is never larger than the
//! base layer, and often has a quarter of its pixels.

use std::collections::VecDeque;
use std::ptr;

use ffmpeg::format::context::Input;
use ffmpeg::packet::{Mut as _, Ref as _};
use ffmpeg::{Packet, Rational, codec, ffi, frame};
use ffmpeg_next as ffmpeg;

use decoders::Opening;
use ffmpeg_safe::DolbyVision;

use crate::{Error, Result};

/// Enhancement layer frames kept ahead of the base layer's, at most.
const MAX_AHEAD: usize = 32;

/// Decodes the enhancement layer of a video.
pub struct Layers {
    /// The index of the stream that contains only the enhancement layer. It is
    /// `None` if the enhancement layer is in the stream of the base layer.
    pub stream: Option<usize>,
    split: Option<Split>,
    decoder: ffmpeg::decoder::Video,
    decoded: frame::Video,
    /// Decoded, oldest first.
    frames: VecDeque<frame::Video>,
    /// Its packets kept to decode once their frames are asked for, oldest
    /// first.
    held: VecDeque<Packet>,
    /// Told that its packets end, with some still held.
    ending: bool,
    /// How far apart two frames can be and be of one picture, in the base
    /// layer's time base: half a frame.
    tolerance: i64,
    finished: bool,
}

/// A stream of a file, as [`Layers::of`] needs it.
#[derive(Clone, Copy)]
pub struct Stream<'a> {
    /// The index of the stream in the file.
    pub index: usize,
    /// The codec parameters of the stream.
    pub parameters: &'a codec::Parameters,
    /// The unit of the timestamps of the stream.
    pub time_base: Rational,
}

/// The result of the search for the enhancement layer of a picture.
pub enum Found {
    /// The frame of the enhancement layer.
    Frame(frame::Video),
    /// The frame is not decoded yet. Try again after more packets.
    Later,
    /// There is no frame for this picture, and there will be none.
    Missing,
}

impl Layers {
    /// Finds the enhancement layer of a video and opens a decoder for it.
    ///
    /// `base` is the stream of the video, and `streams` contains all streams
    /// of the file. `frame_duration` is the duration of a frame in seconds.
    /// The decoder uses `threads` threads.
    ///
    /// Returns `None` if the video has no enhancement layer. The result is
    /// also `None` if the enhancement layer cannot be decoded. In that case,
    /// the function logs the reason.
    pub fn of(
        base: Stream,
        frame_duration: f64,
        streams: &[Stream],
        threads: usize,
    ) -> Option<Self> {
        Self::open(base, frame_duration, streams, threads)
            .inspect_err(|err| {
                log::warn!("Dolby Vision's enhancement layer: {err:#}; showing its base layer");
            })
            .ok()
            .flatten()
    }

    /// Finds the enhancement layer of a video in an open file, as
    /// [`of`](Self::of) does.
    ///
    /// `stream` is the index of the video. The second value is the time base
    /// of the packets that contain the enhancement layer. If they have their
    /// own stream, convert their timestamps from this time base to the one of
    /// the video.
    pub fn of_input(
        input: &Input,
        stream: usize,
        frame_duration: f64,
        threads: usize,
    ) -> Option<(Self, Rational)> {
        let streams: Vec<_> = input
            .streams()
            .map(|s| (s.index(), s.parameters(), s.time_base()))
            .collect();
        let views: Vec<_> = streams
            .iter()
            .map(|(index, parameters, time_base)| Stream {
                index: *index,
                parameters,
                time_base: *time_base,
            })
            .collect();
        let find = |index| views.iter().find(|view| view.index == index).copied();
        let layers = Self::of(find(stream)?, frame_duration, &views, threads)?;
        let from = find(layers.stream.unwrap_or(stream))?.time_base;
        Some((layers, from))
    }

    fn open(
        base: Stream,
        frame_duration: f64,
        streams: &[Stream],
        threads: usize,
    ) -> Result<Option<Self>> {
        if base.parameters.id() != codec::Id::HEVC {
            return Ok(None);
        }
        let (stream, split, parameters) = match DolbyVision::of(base.parameters) {
            Some(both) if both.base && both.enhancement => {
                let split = Split::new(base.parameters, base.time_base)?;
                let parameters = split.parameters()?;
                (None, Some(split), parameters)
            }
            _ => {
                let Some(layer) = streams.iter().find(|s| {
                    s.index != base.index
                        && s.parameters.id() == codec::Id::HEVC
                        && DolbyVision::of(s.parameters).is_some_and(DolbyVision::is_layer_only)
                }) else {
                    return Ok(None);
                };
                (Some(layer.index), None, layer.parameters.clone())
            }
        };
        let (decoder, _) = decoders::open(
            &parameters,
            Opening {
                hardware: false,
                threads: &|_| threads,
                set_up: &|_| {},
            },
        )?;
        let tolerance = (frame_duration / 2.0 / f64::from(base.time_base)).max(1.0) as i64;
        log::info!(
            "decoding Dolby Vision's enhancement layer, {}",
            if stream.is_some() {
                "a track of its own"
            } else {
                "split out of the video's track"
            }
        );
        Ok(Some(Self {
            stream,
            split,
            decoder,
            decoded: frame::Video::empty(),
            frames: VecDeque::new(),
            held: VecDeque::new(),
            ending: false,
            tolerance,
            finished: false,
        }))
    }

    /// Decodes the enhancement layer in a packet immediately.
    ///
    /// If [`stream`](Self::stream) is `None`, give all packets of the video to
    /// this function. Otherwise give it the packets of that stream, with
    /// timestamps in the time base of the video.
    ///
    /// At most 32 decoded frames are kept. After that, each new frame removes
    /// the oldest one. Use [`hold`](Self::hold) if the pictures of the base
    /// layer come later than this.
    pub fn decode(&mut self, packet: &Packet) {
        match &mut self.split {
            Some(split) => {
                for packet in split.run(packet) {
                    self.send(&packet);
                }
            }
            None => self.send(packet),
        }
    }

    /// Keeps the enhancement layer in a packet, and decodes it only when
    /// [`take`](Self::take) needs it.
    ///
    /// Use this if the pictures of the base layer come long after their
    /// packets, for example from a decoder on another thread. The packets are
    /// the same as for [`decode`](Self::decode). There is no limit for the
    /// number of kept packets.
    pub fn hold(&mut self, packet: &Packet) {
        match &mut self.split {
            Some(split) => self.held.extend(split.run(packet)),
            None => self.held.push_back(packet.clone()),
        }
    }

    fn send(&mut self, packet: &Packet) {
        if let Err(err) = self.decoder.send_packet(packet) {
            log::debug!("enhancement layer decode error: {err}");
        }
        self.drain();
    }

    fn drain(&mut self) {
        while self.decoder.receive_frame(&mut self.decoded).is_ok() {
            let frame = std::mem::replace(&mut self.decoded, frame::Video::empty());
            self.keep(frame);
        }
    }

    fn keep(&mut self, frame: frame::Video) {
        self.frames.push_back(frame);
        if self.frames.len() > MAX_AHEAD {
            self.frames.pop_front();
        }
    }

    /// Takes the enhancement layer of the picture at `timestamp`, in the time
    /// base of the video.
    ///
    /// The function decodes kept packets until it finds the frame. A frame
    /// belongs to the picture if the times differ by at most half the duration
    /// of a frame. All earlier frames are removed, so call this for the
    /// pictures in the order in which they are shown.
    pub fn take(&mut self, timestamp: i64) -> Found {
        loop {
            while let Some(front) = self.frames.front() {
                match front.timestamp() {
                    Some(time) if time > timestamp + self.tolerance => return Found::Missing,
                    Some(time) if time >= timestamp - self.tolerance => {
                        return self.frames.pop_front().map_or(Found::Missing, Found::Frame);
                    }
                    _ => {
                        self.frames.pop_front();
                    }
                }
            }
            if let Some(packet) = self.held.pop_front() {
                self.send(&packet);
            } else if self.ending && !self.finished {
                self.end();
            } else if self.finished {
                return Found::Missing;
            } else {
                return Found::Later;
            }
        }
    }

    /// Removes all packets and frames. Call this after a seek.
    pub fn reset(&mut self) {
        self.decoder.flush();
        if let Some(split) = &mut self.split {
            split.flush();
        }
        self.frames.clear();
        self.held.clear();
        self.ending = false;
        self.finished = false;
    }

    /// Tells the decoder that there are no more packets.
    ///
    /// After this, [`take`](Self::take) returns [`Found::Missing`] instead of
    /// [`Found::Later`].
    pub fn finish(&mut self) {
        self.ending = true;
        if self.held.is_empty() {
            self.end();
        }
    }

    fn end(&mut self) {
        let _ = self.decoder.send_eof();
        self.drain();
        self.finished = true;
    }
}

/// FFmpeg's `dovi_split`, keeping the enhancement layer of a track that
/// has both.
struct Split(*mut ffi::AVBSFContext);

// SAFETY: a filter's context belongs to no thread, and is only used
// through `&mut`.
unsafe impl Send for Split {}

impl Split {
    fn new(parameters: &codec::Parameters, time_base: Rational) -> Result<Self> {
        // SAFETY: the filter is FFmpeg's own, and the context it allocates
        // is owned by `split` from then on, which frees it however this
        // returns; its input parameters are allocated with it.
        unsafe {
            let filter = ffi::av_bsf_get_by_name(c"dovi_split".as_ptr());
            if filter.is_null() {
                return Err(Error::NoSplit("this FFmpeg has no dovi_split"));
            }
            let mut context = ptr::null_mut();
            if ffi::av_bsf_alloc(filter, &mut context) < 0 || context.is_null() {
                return Err(Error::NoMemory("dovi_split"));
            }
            let split = Self(context);
            if ffi::avcodec_parameters_copy((*context).par_in, parameters.as_ptr()) < 0 {
                return Err(Error::NoMemory("dovi_split's parameters"));
            }
            (*context).time_base_in = time_base.into();
            if ffi::av_opt_set((*context).priv_data, c"mode".as_ptr(), c"el".as_ptr(), 0) < 0 {
                return Err(Error::NoSplit("dovi_split has no enhancement layer mode"));
            }
            let started = ffi::av_bsf_init(context);
            if started < 0 {
                return Err(Error::SplitStart(ffmpeg::Error::from(started)));
            }
            Ok(split)
        }
    }

    /// The enhancement layer's parameters.
    fn parameters(&self) -> Result<codec::Parameters> {
        let mut parameters = codec::Parameters::new();
        // SAFETY: the context is initialized, so its output parameters are
        // set; the copy is owned by `parameters`.
        let copied =
            unsafe { ffi::avcodec_parameters_copy(parameters.as_mut_ptr(), (*self.0).par_out) };
        if copied < 0 {
            return Err(Error::NoMemory("the enhancement layer's parameters"));
        }
        Ok(parameters)
    }

    /// The enhancement layer's packets in `packet`: none where it has no
    /// enhancement layer, as `dovi_split` never makes an empty one.
    fn run(&mut self, packet: &Packet) -> Vec<Packet> {
        // SAFETY: the context is valid. The filter takes a new reference
        // to the packet's data, not the caller's, leaving `reference` blank;
        // the packets it gives back are owned by the `Packet`s they're
        // received into.
        unsafe {
            let mut reference = Packet::empty();
            if ffi::av_packet_ref(reference.as_mut_ptr(), packet.as_ptr()) < 0 {
                return Vec::new();
            }
            let sent = ffi::av_bsf_send_packet(self.0, reference.as_mut_ptr());
            if sent < 0 {
                log::debug!("dovi_split error: {}", ffmpeg::Error::from(sent));
                return Vec::new();
            }
            let mut packets = Vec::new();
            loop {
                let mut out = Packet::empty();
                if ffi::av_bsf_receive_packet(self.0, out.as_mut_ptr()) < 0 {
                    break;
                }
                packets.push(out);
            }
            packets
        }
    }

    fn flush(&mut self) {
        // SAFETY: the context is valid.
        unsafe { ffi::av_bsf_flush(self.0) }
    }
}

impl Drop for Split {
    fn drop(&mut self) {
        // SAFETY: the context is this one's, and is never used again.
        unsafe { ffi::av_bsf_free(&mut self.0) }
    }
}

#[cfg(test)]
#[path = "tests/layers.rs"]
mod tests;
