//! Demuxing and decoding of the fetched media, with the FFmpeg libraries of
//! the workspace.
//!
//! An HLS stream is decoded one segment at a time, and a file is decoded while
//! it is read. Video is decoded on the GPU if possible, as in Plays, and
//! converted to a picture. Sound is converted to stereo at the sample rate of
//! the speaker.
//!
//! Each picture and sound has the time at which it plays. The times of a
//! segment come from its playlist, so they stay correct after a change of
//! version. The times of a file count from its start.
//!
//! Consecutive segments of one version are decoded as one stream. A segment
//! can therefore refer to the segment before it, and the last pictures of a
//! segment come out with the next one. A segment that does not decode is
//! skipped and listed.

use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::Arc;

use decoders::pool::{Policy, Pool};
use ffmpeg_next::format::context::{Input, StreamIo};
use ffmpeg_next::format::{Sample, sample};
use ffmpeg_next::{ChannelLayout, Dictionary, Packet, Stream, codec, format, frame, media};
use ffmpeg_safe::{Layout, Resampler};

use crate::buffer::Segment;
use crate::picture::{Light, Pictures};

/// A decoded picture.
pub struct Picture {
    /// The time at which the picture plays, in seconds.
    pub time: f64,
    /// The index of the version that the picture comes from, or `None` for a
    /// file.
    pub version: Option<usize>,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The pixels, row by row without padding, with 4 bytes each in the order
    /// blue, green, red, alpha.
    pub bgra: Vec<u8>,
    /// The dynamic range of the video.
    pub light: Light,
}

/// A piece of decoded stereo sound.
#[derive(Clone, PartialEq, Debug)]
pub struct Sound {
    /// The time at which the sound starts to play, in seconds.
    pub time: f64,
    /// The sample rate in Hz.
    pub rate: u32,
    /// The samples, with the left and the right channel in turn.
    pub samples: Vec<f32>,
}

impl Sound {
    /// Returns the number of frames. A frame is one sample for each channel.
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    /// Returns the time at which the sound ends, in seconds.
    pub fn end(&self) -> f64 {
        self.time + self.frames() as f64 / f64::from(self.rate)
    }
}

/// A receiver of decoded pictures and sound.
pub trait Out {
    /// Takes a picture. Returns `false` to stop the decoding.
    fn picture(&mut self, picture: Picture) -> bool;
    /// Takes a piece of sound. Returns `false` to stop the decoding.
    fn sound(&mut self, sound: Sound) -> bool;
    /// Takes the description of the streams that are decoded from now on. The
    /// default does nothing.
    fn streams(&mut self, _streams: Streams) {}
}

/// The streams that are decoded, as the window lists them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Streams {
    /// The video stream, or `None` if there is no video.
    pub video: Option<VideoStream>,
    /// The sound stream, or `None` if there is no sound.
    pub sound: Option<SoundStream>,
}

/// The description of a decoded video stream.
#[derive(Clone, PartialEq, Debug)]
pub struct VideoStream {
    /// The FFmpeg name of the codec.
    pub codec: String,
    /// The coded width and height in pixels, or `None` if they are not known.
    pub size: Option<(u32, u32)>,
    /// The number of frames per second, or `None` if it is not known.
    pub frame_rate: Option<f64>,
}

/// The description of a decoded sound stream.
#[derive(Clone, PartialEq, Debug)]
pub struct SoundStream {
    /// The FFmpeg name of the codec.
    pub codec: String,
    /// The number of channels before the conversion to stereo.
    pub channels: u16,
    /// The sample rate in Hz, before the conversion.
    pub rate: u32,
}

/// A segment that did not decode.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Skipped {
    /// The name of the segment.
    pub name: String,
    /// The reason, as a text for the window.
    pub why: String,
}

/// The largest number of skipped segments that [`Decoding::skipped`] returns.
pub const LISTED: usize = 20;

/// How many threads a decoder in software decodes on.
const THREADS: usize = 4;

/// How much earlier than where it decodes from a picture is still given:
/// one placed there with rounding.
const EARLY: f64 = 1e-3;

/// How much later than the earliest packet held one of another stream
/// goes before the earliest is decoded anyway, its own stream holding
/// none as late: one that pauses, or ended. In seconds.
const SPREAD: f64 = 5.0;

struct Video {
    index: usize,
    said: VideoStream,
    decoder: decoders::Decoder,
    time_base: f64,
    frame: frame::Video,
}

struct Audio {
    index: usize,
    said: SoundStream,
    decoder: ffmpeg_next::decoder::Audio,
    time_base: f64,
    decoded: frame::Audio,
    resampler: Option<Resampler>,
}

/// How a decode went on.
enum Went {
    /// To its end: whether anything was given.
    On(bool),
    /// Out said to stop.
    Stopped,
}

/// The decoders of the current media.
///
/// The decoders stay in use until the version changes or a segment fails.
pub struct Decoding {
    /// The rate sound is resampled to.
    rate: u32,
    /// The version its decoders are for.
    version: Option<usize>,
    /// What's added to its version's times to place them, as the segment
    /// they started from was placed: none since a move between versions,
    /// or a segment whose times don't follow on.
    offset: Option<f64>,
    /// Where the video's decoders come from.
    pool: Arc<Pool>,
    video: Option<Video>,
    audio: Option<Audio>,
    pictures: Pictures,
    skipped: VecDeque<Skipped>,
}

impl Decoding {
    /// Creates the state without decoders. `rate` is the sample rate of the
    /// output, in Hz.
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            version: None,
            offset: None,
            pool: Pool::new(Policy::NONE),
            video: None,
            audio: None,
            pictures: Pictures::default(),
            skipped: VecDeque::new(),
        }
    }

    /// Returns the skipped segments, with the latest first.
    pub fn skipped(&self) -> &VecDeque<Skipped> {
        &self.skipped
    }

    /// Discards the data that the decoders hold. Call this method after a
    /// seek.
    pub fn reset(&mut self) {
        if let Some(video) = &mut self.video {
            video.decoder.reset();
        }
        if let Some(audio) = &mut self.audio {
            audio.decoder.flush();
            audio.resampler = None;
        }
    }

    /// Decodes `segment` and sends its pictures and sound to `out`.
    ///
    /// After a seek, `from` is the position in seconds where the output
    /// starts. With `None`, the whole segment is output, as the continuation
    /// of the previous one. A segment that does not decode is skipped.
    ///
    /// Returns `false` if `out` stopped the decoding.
    pub fn segment(&mut self, segment: &Segment, from: Option<f64>, out: &mut dyn Out) -> bool {
        let from = from.unwrap_or(f64::NEG_INFINITY);
        if self.version != Some(segment.version) {
            // What the version before holds back comes out first.
            if !self.drain(from, out, &mut false) {
                return false;
            }
            self.video = None;
            self.audio = None;
            self.version = Some(segment.version);
        }
        let why = match self.decode_segment(segment, from, out) {
            Ok(Went::Stopped) => return false,
            Ok(Went::On(true)) => return true,
            Ok(Went::On(false)) => "nothing in it decodes".to_owned(),
            Err(why) => why,
        };
        self.skip(&segment.name, why);
        // What it held of it is let go.
        self.video = None;
        self.audio = None;
        true
    }

    /// What the video holds back, out into `out` where the segments it's
    /// of play; then it's emptied, to start afresh. Whether to go on.
    fn drain(&mut self, from: f64, out: &mut dyn Out, gave: &mut bool) -> bool {
        let Some(offset) = self.offset.take() else {
            return true;
        };
        if let Some(video) = &mut self.video {
            video.decoder.send_eof();
        }
        let went_on = self.pictures_out(offset, from, out, gave);
        if let Some(video) = &mut self.video {
            video.decoder.reset();
        }
        went_on
    }

    fn skip(&mut self, name: &str, why: String) {
        log::warn!("skips {name}: {why}");
        self.skipped.push_front(Skipped {
            name: name.to_owned(),
            why,
        });
        self.skipped.truncate(LISTED);
    }

    fn decode_segment(
        &mut self,
        segment: &Segment,
        from: f64,
        out: &mut dyn Out,
    ) -> Result<Went, String> {
        let io = StreamIo::from_read_seek(Cursor::new(segment.whole()))
            .map_err(|err| format!("it isn't read: {err}"))?;
        let mut input = format::input_from_stream(io, None, None)
            .map_err(|err| format!("it doesn't open: {err}"))?;
        self.open(&input, out)?;
        let packets: Vec<Packet> = input.packets().map(|(_, packet)| packet).collect();
        let anchor = self.anchor(&packets).unwrap_or(0.0);
        // Its times follow on from the segment before, within half its
        // length of where its playlist places it: decoded on from that one,
        // and placed as it was. Else it starts afresh, where it's placed.
        let offset = match self.offset {
            Some(offset) if (anchor + offset - segment.start).abs() <= segment.duration / 2.0 => {
                offset
            }
            _ => {
                if !self.drain(from, out, &mut false) {
                    return Ok(Went::Stopped);
                }
                segment.start - anchor
            }
        };
        self.offset = Some(offset);
        let mut in_time = InTime::new(self);
        for packet in packets {
            in_time.put(packet);
        }
        let mut gave = false;
        if !self.decode_in_time(&mut in_time, true, offset, from, out, &mut gave) {
            return Ok(Went::Stopped);
        }
        // None follows the last: what the video holds back comes out.
        if segment.last && !self.drain(from, out, &mut gave) {
            return Ok(Went::Stopped);
        }
        Ok(Went::On(gave))
    }

    /// Decoders for `input`'s best video and sound, unless open already:
    /// `out` is told of what they decode, as they open.
    fn open(&mut self, input: &Input, out: &mut dyn Out) -> Result<(), String> {
        let video = input.streams().best(media::Type::Video);
        let audio = input.streams().best(media::Type::Audio);
        if video.is_none() && audio.is_none() {
            return Err("it has no video or sound".to_owned());
        }
        let mut opened = false;
        if self.video.is_none()
            && let Some(stream) = video
        {
            self.video = Some(open_video(&stream, &self.pool)?);
            opened = true;
        }
        if self.audio.is_none()
            && let Some(stream) = audio
        {
            self.audio = Some(open_audio(&stream)?);
            opened = true;
        }
        if opened {
            out.streams(self.streams());
        }
        Ok(())
    }

    /// Returns the description of the streams that are decoded now.
    pub fn streams(&self) -> Streams {
        Streams {
            video: self.video.as_ref().map(|video| video.said.clone()),
            sound: self.audio.as_ref().map(|audio| audio.said.clone()),
        }
    }

    /// Where `packets` start in their stream, in seconds: where the video's
    /// first plays, as it's decoded first, the keyframe the segment starts
    /// at, though pictures after it may play before it, as an open GOP's
    /// do. Else where the sound's first plays.
    fn anchor(&self, packets: &[Packet]) -> Option<f64> {
        let first = |index: usize, time_base: f64| {
            packets
                .iter()
                .filter(|packet| packet.stream() == index)
                .find_map(|packet| packet.pts().or(packet.dts()))
                .map(|pts| pts as f64 * time_base)
        };
        let video = self
            .video
            .as_ref()
            .and_then(|video| first(video.index, video.time_base));
        video.or_else(|| {
            self.audio
                .as_ref()
                .and_then(|audio| first(audio.index, audio.time_base))
        })
    }

    /// Decode what `in_time` gives, in the order it plays: all it holds,
    /// once `all` is read. Whether to go on.
    fn decode_in_time(
        &mut self,
        in_time: &mut InTime,
        all: bool,
        offset: f64,
        from: f64,
        out: &mut dyn Out,
        gave: &mut bool,
    ) -> bool {
        while let Some(packet) = in_time.next(all) {
            if !self.decode(&packet, offset, from, out, gave) {
                return false;
            }
        }
        true
    }

    /// Decode `packet`, placed `offset` on, into `out`, from `from` on.
    fn decode(
        &mut self,
        packet: &Packet,
        offset: f64,
        from: f64,
        out: &mut dyn Out,
        gave: &mut bool,
    ) -> bool {
        if let Some(video) = &mut self.video
            && packet.stream() == video.index
        {
            video.decoder.send(packet);
            return self.pictures_out(offset, from, out, gave);
        }
        if let Some(audio) = &mut self.audio
            && packet.stream() == audio.index
        {
            if let Err(err) = audio.decoder.send_packet(packet) {
                log::debug!("sound that doesn't decode: {err}");
                return true;
            }
            return self.sounds_out(offset, from, out, gave);
        }
        true
    }

    /// The pictures decoded, into `out`.
    fn pictures_out(&mut self, offset: f64, from: f64, out: &mut dyn Out, gave: &mut bool) -> bool {
        let version = self.version;
        let Some(video) = &mut self.video else {
            return true;
        };
        while video.decoder.receive_in_memory(&mut video.frame) {
            let Some(pts) = video.frame.timestamp().or(video.frame.pts()) else {
                continue;
            };
            let time = pts as f64 * video.time_base + offset;
            if time < from - EARLY {
                continue;
            }
            let made = match self.pictures.make(&video.frame) {
                Ok(made) => made,
                Err(err) => {
                    log::warn!("{err}");
                    continue;
                }
            };
            *gave = true;
            let picture = Picture {
                time,
                version,
                width: made.width,
                height: made.height,
                bgra: made.bgra,
                light: made.light,
            };
            if !out.picture(picture) {
                return false;
            }
        }
        true
    }

    /// The sound decoded, resampled, into `out`.
    fn sounds_out(&mut self, offset: f64, from: f64, out: &mut dyn Out, gave: &mut bool) -> bool {
        let rate = self.rate;
        let Some(audio) = &mut self.audio else {
            return true;
        };
        while audio.decoder.receive_frame(&mut audio.decoded).is_ok() {
            let Some(pts) = audio.decoded.timestamp().or(audio.decoded.pts()) else {
                continue;
            };
            let time = pts as f64 * audio.time_base + offset;
            let samples = match resampled(audio, rate) {
                Ok(samples) => samples,
                Err(err) => {
                    log::warn!("sound not resampled: {err}");
                    continue;
                }
            };
            let sound = Sound {
                time,
                rate,
                samples,
            };
            if sound.end() <= from || sound.samples.is_empty() {
                continue;
            }
            *gave = true;
            if !out.sound(sound) {
                return false;
            }
        }
        true
    }

    /// Decodes the file `input` from the time `from`, in seconds, and sends
    /// its pictures and sound to `out`.
    ///
    /// Returns `true` at the end of the file, or `false` if `out` stopped the
    /// decoding. Returns an error if the file has no video and no sound, or if
    /// a decoder does not open.
    pub fn file(
        &mut self,
        input: &mut Input,
        from: f64,
        out: &mut dyn Out,
    ) -> Result<bool, String> {
        self.open(input, out)?;
        let offset = -self.start(input);
        let mut in_time = InTime::new(self);
        let mut gave = false;
        for (_, packet) in input.packets() {
            in_time.put(packet);
            if !self.decode_in_time(&mut in_time, false, offset, from, out, &mut gave) {
                return Ok(false);
            }
        }
        if !self.decode_in_time(&mut in_time, true, offset, from, out, &mut gave) {
            return Ok(false);
        }
        if let Some(video) = &mut self.video {
            video.decoder.send_eof();
        }
        Ok(self.pictures_out(offset, from, out, &mut gave))
    }

    /// Where `input` starts, in seconds: its video's start, else its
    /// sound's.
    fn start(&self, input: &Input) -> f64 {
        let start = |index: usize, time_base: f64| {
            input
                .stream(index)
                .map(|stream| stream.start_time())
                .filter(|&start| start != ffmpeg_next::ffi::AV_NOPTS_VALUE)
                .map(|start| start as f64 * time_base)
        };
        self.video
            .as_ref()
            .and_then(|video| start(video.index, video.time_base))
            .or_else(|| {
                self.audio
                    .as_ref()
                    .and_then(|audio| start(audio.index, audio.time_base))
            })
            .unwrap_or(0.0)
    }

    /// Returns the time to seek to in the file `input` for the playback
    /// position `to`.
    ///
    /// Both times are in seconds. The timestamps of a file do not always start
    /// at 0, so this method adds its start time.
    pub fn file_time(&self, input: &Input, to: f64) -> f64 {
        to + self.start(input)
    }
}

/// The packets of the streams decoded, given in the order they play, by
/// when each decodes, as a device buffers each stream apart and decodes it
/// as it plays: what's read can hold one stream ahead of another, as Plays'
/// segments hold their video a second ahead of its sound. Decoded in the
/// order read, the pictures held would wait for the sound to be shown, and
/// the sound for the pictures to be decoded.
struct InTime {
    streams: Vec<Held>,
}

/// A stream's packets held.
struct Held {
    index: usize,
    time_base: f64,
    /// When the last put in decodes: a packet that says none decodes then.
    last: f64,
    packets: VecDeque<(f64, Packet)>,
}

impl InTime {
    /// For the streams `decoding` decodes.
    fn new(decoding: &Decoding) -> Self {
        let video = (decoding.video.as_ref()).map(|video| (video.index, video.time_base));
        let audio = (decoding.audio.as_ref()).map(|audio| (audio.index, audio.time_base));
        let streams = video
            .into_iter()
            .chain(audio)
            .map(|(index, time_base)| Held {
                index,
                time_base,
                last: f64::NEG_INFINITY,
                packets: VecDeque::new(),
            })
            .collect();
        Self { streams }
    }

    /// Hold `packet`, if it's of a stream decoded.
    fn put(&mut self, packet: Packet) {
        let Some(held) = (self.streams.iter_mut()).find(|held| held.index == packet.stream())
        else {
            return;
        };
        if let Some(time) = packet.dts().or(packet.pts()) {
            held.last = time as f64 * held.time_base;
        }
        held.packets.push_back((held.last, packet));
    }

    /// The earliest packet held, once none read later can be earlier: each
    /// stream holds one as late, or one more than `SPREAD` later. Any, once
    /// `all` is read.
    fn next(&mut self, all: bool) -> Option<Packet> {
        let first = |held: &Held| held.packets.front().map(|(time, _)| *time);
        let last = |held: &Held| held.packets.back().map(|(time, _)| *time);
        let (earliest, at) = (self.streams.iter().enumerate())
            .filter_map(|(at, held)| first(held).map(|time| (time, at)))
            .min_by(|one, other| one.0.total_cmp(&other.0))?;
        let latest = (self.streams.iter())
            .filter_map(last)
            .fold(earliest, f64::max);
        let each = self.streams.iter().all(|held| !held.packets.is_empty());
        if all || each || latest - earliest > SPREAD {
            self.streams[at]
                .packets
                .pop_front()
                .map(|(_, packet)| packet)
        } else {
            None
        }
    }
}

fn open_video(stream: &Stream<'_>, pool: &Arc<Pool>) -> Result<Video, String> {
    let parameters = stream.parameters();
    let time_base = stream.time_base();
    let rate = stream.avg_frame_rate();
    let frame_rate = if rate.denominator() > 0 && rate.numerator() > 0 {
        f64::from(rate)
    } else {
        30.0
    };
    let setup = decoders::Setup {
        time_base,
        frame_rate,
        threads: decoders::Threads::of(&parameters, THREADS),
        set_up: |_| {},
    };
    let decoder = decoders::Decoder::open(pool, &parameters, true, setup)
        .map_err(|err| format!("its video doesn't open: {err}"))?;
    let said = VideoStream {
        codec: parameters.id().name().to_owned(),
        size: ffmpeg_safe::coded_size(&parameters),
        frame_rate: ffmpeg_safe::frame_rate(stream).map(f64::from),
    };
    Ok(Video {
        index: stream.index(),
        said,
        decoder,
        time_base: f64::from(time_base),
        frame: frame::Video::empty(),
    })
}

fn open_audio(stream: &Stream<'_>) -> Result<Audio, String> {
    let context = codec::Context::from_parameters(stream.parameters())
        .map_err(|err| format!("its sound doesn't open: {err}"))?;
    let mut decoder = context.decoder();
    decoder.set_packet_time_base(stream.time_base());
    let decoder = decoder
        .audio()
        .map_err(|err| format!("its sound doesn't open: {err}"))?;
    let said = SoundStream {
        codec: stream.parameters().id().name().to_owned(),
        channels: decoder.channels(),
        rate: decoder.rate(),
    };
    Ok(Audio {
        index: stream.index(),
        said,
        decoder,
        time_base: f64::from(stream.time_base()),
        decoded: frame::Audio::empty(),
        resampler: None,
    })
}

/// The sound just decoded, resampled to interleaved stereo at `rate`.
fn resampled(audio: &mut Audio, rate: u32) -> Result<Vec<f32>, ffmpeg_next::Error> {
    let decoded = &mut audio.decoded;
    if decoded.samples() == 0 || decoded.rate() == 0 {
        return Ok(Vec::new());
    }
    let input = (decoded.format(), Layout::of(decoded), decoded.rate());
    if audio
        .resampler
        .as_ref()
        .is_none_or(|resampler| *resampler.input() != input)
    {
        let output = (
            Sample::F32(sample::Type::Packed),
            ChannelLayout::STEREO,
            rate,
        );
        audio.resampler = Some(Resampler::new(input, output, Dictionary::new())?);
    }
    let resampler = audio.resampler.as_mut().expect("a resampler, just made");
    let pending = resampler
        .delay()
        .map_or(0, |delay| delay.output.max(0) as usize);
    let capacity = decoded.samples() * rate as usize / decoded.rate() as usize + pending + 64;
    let mut output = frame::Audio::new(
        Sample::F32(sample::Type::Packed),
        capacity,
        ChannelLayout::STEREO,
    );
    resampler.run(decoded, &mut output)?;
    let bytes = &output.data(0)[..output.samples() * 2 * 4];
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|sample| f32::from_ne_bytes(*sample))
        .collect())
}

#[cfg(test)]
#[path = "tests/decode.rs"]
mod tests;
