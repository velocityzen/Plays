//! The processing of each track, as the plan says.
//!
//! A track is copied, or it is decoded and encoded again. Subtitles are drawn
//! into re-encoded video.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::thread;

use decoders::decoding::{Decoding, Options};
use decoders::pool::{Policy, Pool};
use decoders::{Decoder, Setup, Threads};
use ffmpeg::format::context::Input;
use ffmpeg::{Rational, codec, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::Tags;
use filters::{Filter, Filters};
use subtitles::YCbCr;

use crate::Error;
use crate::adjust::Adjustments;
use crate::encode::{
    AudioEncoder, AudioSettings, Colors, VideoEncoder, VideoSettings, kept_colors,
};
use crate::job::{Keys, Mark, Media};
use crate::mux::{Format, OutStream};
use crate::overlay::{Coding, Overlay};
use crate::plan::{AudioPlan, VideoPlan};
use crate::segments::Domain;
use crate::subtitles::SubtitleSource;
use crate::text::{self, TextOverlay};

use super::composed::Composed;

pub(super) enum Work {
    CopyVideo {
        started: bool,
        from: Option<Mark>,
        domain: Domain,
    },
    CopyAudio {
        started: bool,
        from: f64,
    },
    Video(Box<VideoWork>),
    Audio {
        decoder: ffmpeg::decoder::Audio,
        encoder: Box<AudioEncoder>,
        from: f64,
    },
}

/// The video decoded, once for each version a job re-encodes it in.
pub(super) struct Decode {
    /// Its stream's index.
    pub(super) input: usize,
    pub(super) time_base: f64,
    /// Its decoder, decoding on a thread of its own while the frames it
    /// decoded are encoded.
    pub(super) decoding: Decoding,
    /// What's done to its frames first, where anything is: their times
    /// given in the stream's time base.
    pub(super) filter: Option<Box<Filter>>,
    /// Whether it's encoded a frame each field, its encoders' time base
    /// half the stream's for the fields between its frames.
    pub(super) by_field: bool,
    /// Dolby Vision's enhancement layer, decoded beside it and composed
    /// with it.
    pub(super) composed: Option<Box<Composed>>,
    /// The earliest any version is re-encoded from, in seconds.
    pub(super) from: f64,
    /// Frames decoded, with when they show, that wait for the source to be
    /// read past them, where the bitmap subtitles drawn in are its own.
    pub(super) held: VecDeque<(frame::Video, f64)>,
    /// Where it's cut where a copy of it is, at when MP4's keyframes are
    /// decoded: each packet sent to be decoded whose frame hasn't come
    /// out, by when it shows, and when it's decoded, in the stream's
    /// ticks. A frame goes in the segment its packet is decoded in, as
    /// in the copy, which has the frames decoded after a keyframe that
    /// show before it in that keyframe's segment.
    pub(super) sent: Option<BTreeMap<i64, i64>>,
    /// What's done to its frames, and whether its layers are composed,
    /// which a version decoded with it asks too.
    filters: Filters,
    composes: bool,
}

impl Decode {
    /// Whether it decodes the video of `media` as it asks: done to as it
    /// is, its layers composed as they are.
    fn serves(&self, media: &Media, stream: usize, composed: bool) -> bool {
        self.input == stream && self.filters == media.plan.filters && self.composes == composed
    }
}

/// Video encoded again, of one version, from frames decoded for each:
/// what's drawn into it.
pub(super) struct VideoWork {
    pub(super) encoder: Box<VideoEncoder>,
    pub(super) keys: Keys,
    pub(super) from: f64,
    pub(super) first: bool,
    pub(super) last: Option<i64>,
    /// Bitmap subtitles drawn in.
    pub(super) overlay: Option<Box<Overlay>>,
    /// Text subtitles drawn in.
    pub(super) text: Option<Box<TextOverlay>>,
    /// What's done to the picture.
    pub(super) adjustments: Option<Adjustments>,
    /// The label of its stream, which its frames go by where they say nothing.
    pub(super) label: ffmpeg_safe::Colors,
    /// Where the picture goes in each frame, black around it.
    pub(super) fitted: Option<[u32; 4]>,
    /// Which frames are encoded, where its frame rate is halved.
    pub(super) kept: Option<Box<Kept>>,
}

/// The frames kept of video whose frame rate is halved: of each time a
/// frame at the rate kept shows, counted from the media's start, the
/// first, so that a job starting anywhere keeps those another does.
pub(super) struct Kept {
    /// Frames a second kept.
    rate: f64,
    /// When the media starts, in seconds.
    origin: f64,
    /// Where the last frame kept is, counted in frames at `rate`.
    last: Option<i64>,
}

impl Kept {
    pub(super) fn new(rate: f64, origin: f64) -> Self {
        Self {
            rate,
            origin,
            last: None,
        }
    }

    /// Whether the frame at `time`, in seconds, is kept: one after the
    /// last kept, in another frame's time at the rate kept, a quarter of
    /// a frame early taken as on time, as times can be a little off.
    pub(super) fn keeps(&mut self, time: f64) -> bool {
        let at = ((time - self.origin) * self.rate + 0.25).floor() as i64;
        if self.last.is_some_and(|last| at <= last) {
            return false;
        }
        self.last = Some(at);
        true
    }
}

/// The video track's work and output stream, and its stream's index and
/// time base: copied from `from_key`, or re-encoded from `from_time`, its
/// frames from `decode`, opened for it if it isn't. A version whose video
/// is decoded otherwise than `decode` does can't be made with it.
pub(super) fn video_work(
    media: &Media,
    input: &Input,
    plan: &VideoPlan,
    (from_key, from_time): (Option<Mark>, f64),
    (keys, domain): (Keys, Domain),
    decode: &mut Option<Decode>,
) -> Result<(usize, Rational, Work, OutStream), Error> {
    let global_header = media.plan.format() == Format::Fmp4;
    let (stream_index, parameters, time_base, frame_rate) = stream_details(input, plan)?;
    let (work, out) = match plan {
        VideoPlan::Copy { dolby_vision, .. } => (
            Work::CopyVideo {
                started: false,
                from: from_key,
                domain,
            },
            OutStream {
                parameters: copied_parameters(media, parameters),
                time_base,
                dolby_vision: *dolby_vision,
            },
        ),
        VideoPlan::Encode {
            stream,
            to,
            encoder,
            width,
            height,
            ten_bit,
            hdr,
            bit_rate,
            fitted,
            composed,
            halved,
            ..
        } => {
            let decode = shared_decode(
                decode,
                media,
                input,
                (stream_index, &parameters, time_base, frame_rate),
                (*composed, from_time),
                domain,
            )?;
            let (time_base, frame_rate, kept) = encoded_rate(
                time_base,
                frame_rate,
                decode.by_field,
                *halved,
                media.info.start,
            );
            let info = media.info.video(*stream);
            let size = info.map_or((*width, *height), |video| (video.width, video.height));
            let read_as = (media.plan.adjustments).and_then(|adjustments| adjustments.colors);
            let reshapes = info.is_some_and(|video| video.read_as(read_as).ipt);
            let label = ffmpeg_safe::Colors::of_parameters(&parameters);
            let source = match read_as {
                Some(format) => Colors::read_as(format, label, size.1),
                None => Colors::of(&parameters),
            };
            let colors = kept_colors(source, *ten_bit, *hdr, reshapes);
            // Coded as what's sent is, at its height.
            let coding = Coding::of(colors.as_ref(), *height);
            let ycbcr = text::source_ycbcr(&Tags::of_parameters(&parameters), size.1);
            let (overlay, text) = drawn_in(media, input, (size, ycbcr), coding, from_time);
            let mut encoder = VideoEncoder::open(&VideoSettings {
                encoder,
                codec: *to,
                width: *width,
                height: *height,
                ten_bit: *ten_bit,
                bit_rate: *bit_rate,
                time_base,
                frame_rate,
                colors,
                reshapes,
                global_header,
            })?;
            if let Some(picture) = fitted {
                encoder.fit(*picture);
            }
            encoder.set_tone(media.plan.tone);
            let out = OutStream {
                parameters: encoder.parameters(),
                time_base: encoder.time_base(),
                dolby_vision: false,
            };
            (
                Work::Video(Box::new(VideoWork {
                    encoder: Box::new(encoder),
                    keys,
                    from: from_time,
                    first: true,
                    last: None,
                    overlay: overlay.map(Box::new),
                    text: text.map(Box::new),
                    adjustments: media.plan.adjustments,
                    label,
                    fitted: *fitted,
                    kept,
                })),
                out,
            )
        }
    };
    Ok((stream_index, time_base, work, out))
}

/// The decoding of `input`'s video stream, of its `parameters`, `time_base`
/// and `frame_rate`, done to as `media` says, its layers `composed` where
/// it says so, from `from` seconds, for re-encoded video cut in `domain`.
/// `decode`, where it decodes the video of `media` as it asks; opened, as
/// `open_decode` does from `from`, where there's none. A version added to
/// a job starts no earlier than its first, so the decode starts there.
fn shared_decode<'a>(
    decode: &'a mut Option<Decode>,
    media: &Media,
    input: &Input,
    stream: (usize, &codec::Parameters, Rational, Option<Rational>),
    (composed, from): (bool, f64),
    domain: Domain,
) -> Result<&'a mut Decode, Error> {
    let shared = match decode.take() {
        Some(open) if !open.serves(media, stream.0, composed) => {
            *decode = Some(open);
            return Err(Error::Source(
                "its video is decoded otherwise than the job's".into(),
            ));
        }
        Some(open) => open,
        None => open_decode(media, input, stream, (composed, from), domain)?,
    };
    Ok(decode.insert(shared))
}

fn open_decode(
    media: &Media,
    input: &Input,
    (stream, parameters, time_base, frame_rate): (
        usize,
        &codec::Parameters,
        Rational,
        Option<Rational>,
    ),
    (composed, from): (bool, f64),
    domain: Domain,
) -> Result<Decode, Error> {
    let composes = composed;
    let composed = composed
        .then(|| Composed::of(input, stream, frame_rate))
        .flatten();
    // Frames to compose are copied from the GPU as they're decoded.
    let in_memory = composed.is_some();
    let decoding = open_video_decoder(media, parameters, time_base, frame_rate, in_memory)?;
    let filters = media.plan.filters;
    let filter = filters
        .any()
        .then(|| Box::new(Filter::new(filters, frame_ticks(frame_rate, time_base))));
    Ok(Decode {
        input: stream,
        time_base: f64::from(time_base),
        decoding,
        filter,
        by_field: filters.deinterlace,
        composed: composed.map(Box::new),
        from,
        held: VecDeque::new(),
        sent: (domain == Domain::Dts).then(BTreeMap::new),
        filters,
        composes,
    })
}

/// The parameters of video copied, with the parameter sets `media` found
/// in its samples where it has them.
fn copied_parameters(media: &Media, parameters: codec::Parameters) -> codec::Parameters {
    match &media.hvcc {
        Some(record) => ffmpeg_safe::with_extradata(&parameters, record).unwrap_or_else(|| {
            log::warn!("the parameter sets go in the samples alone");
            parameters
        }),
        None => parameters,
    }
}

/// The subtitles drawn into video re-encoded from `from_time`, of the
/// source's pixels, encoded as `ycbcr` says, coded as `coding` says: text
/// ones as the app draws them, else bitmaps.
fn drawn_in(
    media: &Media,
    input: &Input,
    (size, ycbcr): ((u32, u32), YCbCr),
    coding: Coding,
    from_time: f64,
) -> (Option<Overlay>, Option<TextOverlay>) {
    let unread = |err: String| log::warn!("the subtitles can't be drawn in: {err}");
    if let Some(text) = &media.text {
        let text = TextOverlay::new(text, media.info.start, (size, ycbcr), coding);
        return (None, text.inspect_err(|err| unread(err.clone())).ok());
    }
    let overlay = media.plan.subtitles.as_ref().and_then(|subtitles| {
        let opened = match subtitles {
            SubtitleSource::Track(index) => {
                Overlay::open(input, *index, size, coding, &media.source)
            }
            SubtitleSource::Forced(index) => {
                Overlay::open(input, *index, size, coding, &media.source)
                    .map(|overlay| overlay.forced_alone(true))
            }
            SubtitleSource::Bitmaps {
                path,
                stream,
                forced,
            } => {
                let file = (path.as_path(), *stream, &media.opener);
                Overlay::file(file, (media.info.start, from_time), size, coding)
                    .map(|overlay| overlay.forced_alone(*forced))
            }
            SubtitleSource::File { .. } | SubtitleSource::Captions(..) => return None,
        };
        let opened = opened.map(|overlay| overlay.going_as(&media.subtitle_style));
        opened.inspect_err(|err| unread(err.to_string())).ok()
    });
    (overlay, None)
}

/// The sound track's work and output stream, and its stream's index and
/// time base, from `from_time`.
pub(super) fn audio_work(
    media: &Media,
    input: &Input,
    plan: &AudioPlan,
    from_time: f64,
) -> Result<(usize, Rational, Work, OutStream), Error> {
    let global_header = media.plan.format() == Format::Fmp4;
    let stream_index = match plan {
        AudioPlan::Copy { stream, .. } | AudioPlan::Encode { stream, .. } => *stream,
    };
    let stream = input
        .stream(stream_index)
        .ok_or_else(|| Error::Source(format!("there is no stream {stream_index}")))?;
    let (parameters, time_base) = (stream.parameters(), stream.time_base());
    let (work, out) = match plan {
        AudioPlan::Copy { .. } => (
            Work::CopyAudio {
                started: false,
                from: from_time,
            },
            OutStream {
                parameters,
                time_base,
                dolby_vision: false,
            },
        ),
        AudioPlan::Encode {
            to,
            channels,
            sample_rate,
            bit_rate,
            ..
        } => {
            let decoder = open_audio_decoder(&parameters, time_base)?;
            let encoder = AudioEncoder::open(&AudioSettings {
                codec: *to,
                channels: *channels,
                sample_rate: *sample_rate,
                bit_rate: *bit_rate,
                global_header,
                effects: media.plan.effects,
            })?;
            let out = OutStream {
                parameters: encoder.parameters(),
                time_base: encoder.time_base(),
                dolby_vision: false,
            };
            (
                Work::Audio {
                    decoder,
                    encoder: Box::new(encoder),
                    from: from_time,
                },
                out,
            )
        }
    };
    Ok((stream_index, time_base, work, out))
}

/// The time base and frame rate of video encoded from frames at
/// `frame_rate` in `time_base`, and the frames kept of it. By field, there
/// are twice as many frames, half as far apart. Halved `halved` times, a
/// frame of each two is kept each time, counted from `origin`, when the
/// media starts.
fn encoded_rate(
    time_base: Rational,
    frame_rate: Option<Rational>,
    by_field: bool,
    halved: u32,
    origin: f64,
) -> (Rational, Option<Rational>, Option<Box<Kept>>) {
    let (time_base, frame_rate) = if by_field {
        (
            Rational::new(time_base.numerator(), time_base.denominator() * 2),
            frame_rate.map(|rate| Rational::new(rate.numerator() * 2, rate.denominator())),
        )
    } else {
        (time_base, frame_rate)
    };
    let frame_rate = halved_rate(frame_rate, halved);
    let kept = (halved > 0)
        .then(|| frame_rate.map(|rate| Box::new(Kept::new(f64::from(rate), origin))))
        .flatten();
    (time_base, frame_rate, kept)
}

/// `rate` halved `times` times, where it's known and can be.
fn halved_rate(rate: Option<Rational>, times: u32) -> Option<Rational> {
    let rate = rate?;
    let denominator = (0..times).try_fold(rate.denominator(), |denominator, _| {
        denominator.checked_mul(2)
    })?;
    Some(Rational::new(rate.numerator(), denominator))
}

/// How long a frame of `frame_rate` shows, in ticks of `time_base`: a
/// 25th of a second where the rate isn't known.
fn frame_ticks(frame_rate: Option<Rational>, time_base: Rational) -> f64 {
    let seconds = frame_rate.map_or(1.0 / 25.0, |rate| 1.0 / f64::from(rate));
    seconds / f64::from(time_base)
}

/// The video stream's index, parameters, time base and frame rate.
fn stream_details(
    input: &Input,
    plan: &VideoPlan,
) -> Result<(usize, codec::Parameters, Rational, Option<Rational>), Error> {
    let index = match plan {
        VideoPlan::Copy { stream, .. } | VideoPlan::Encode { stream, .. } => *stream,
    };
    let stream = input
        .stream(index)
        .ok_or_else(|| Error::Source(format!("there is no stream {index}")))?;
    let rate = ffmpeg_safe::frame_rate(&stream);
    Ok((index, stream.parameters(), stream.time_base(), rate))
}

/// How many frames a job's video decoder decodes ahead of those encoded,
/// at most: enough for it to decode the next while one is encoded.
const FRAMES_AHEAD: usize = 8;

/// How many packets a job's video decoder is given ahead of those it
/// decoded, at most, before the job waits for it.
pub(super) const PACKETS_AHEAD: usize = 32;

/// The error of a job whose video decoder's thread, `decoding`, is gone.
pub(super) fn stopped(decoding: &Decoding) -> Error {
    let why = decoding.failure();
    let why = why.as_deref().unwrap_or("its thread ended");
    Error::Source(format!("decoding the video stopped: {why}"))
}

/// A decoder of the video stream of `parameters`, its packets' times in
/// `time_base`, `frame_rate` frames a second, 25 where that isn't known:
/// on the GPU wherever it can, else in software on as many threads as
/// keep up, from the pool `media` says. It decodes on a thread of its own,
/// its frames in memory.
fn open_video_decoder(
    media: &Media,
    parameters: &codec::Parameters,
    time_base: Rational,
    frame_rate: Option<Rational>,
    in_memory: bool,
) -> Result<Decoding, Error> {
    let threads = thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8));
    let setup = Setup {
        time_base,
        frame_rate: frame_rate.map_or(25.0, f64::from),
        threads: Threads::of(parameters, threads),
        set_up: |_| {},
    };
    let pool = media.decoders.clone();
    let pool = pool.unwrap_or_else(|| Pool::new(Policy::NONE));
    let decoder = Decoder::open(&pool, parameters, true, setup)
        .map_err(|err| Error::Source(format!("can't decode the video: {err:#}")))?;
    let options = Options {
        max_ahead: FRAMES_AHEAD,
        // On macOS frames stay on the GPU, where they're converted for
        // the encoder (`convert`); elsewhere the CPU converts them.
        in_memory: in_memory || !cfg!(target_os = "macos"),
        gpu_only: false,
        // As playback, which the background makes room for.
        playing: true,
    };
    #[cfg(test)]
    let options = Options {
        in_memory: options.in_memory || crate::encode::ON_CPU.get(),
        ..options
    };
    Decoding::spawn("stream", move || Some(decoder), options, Arc::new(()))
        .map_err(|err| Error::Source(format!("can't start decoding the video: {err}")))
}

fn open_audio_decoder(
    parameters: &codec::Parameters,
    time_base: Rational,
) -> Result<ffmpeg::decoder::Audio, Error> {
    let fail = |err: ffmpeg::Error| Error::Source(format!("can't decode the sound: {err}"));
    let context = codec::context::Context::from_parameters(parameters.clone()).map_err(fail)?;
    let mut decoder = context.decoder();
    decoder.set_packet_time_base(time_base);
    decoder.audio().map_err(fail)
}

#[cfg(test)]
#[path = "tests/work.rs"]
mod tests;
