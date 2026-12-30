//! The jobs that make HLS segments and continuous streams.
//!
//! A job reads the source from a time, copies or re-encodes each track, and
//! writes the result into a container.
//!
//! - For a file, a job works a little ahead of the device. If the device seeks
//!   far away, a new job starts there. All jobs cut the segments at the same
//!   times, so segments of different jobs fit together.
//! - For a live stream, one job starts at the current time, and keeps the last
//!   few segments.
//! - For a continuous MPEG-TS stream, a sound stream or a WAV file, a job
//!   starts for each request.

mod encoded;
mod live;
mod pipeline;
mod stream;
mod vod;
mod wav;

use std::sync::{Arc, Condvar, MutexGuard};
use std::time::{Duration, Instant};

use decoders::pool::Pool;
use network::clock::Clock;

use ffmpeg::Packet;
use ffmpeg_next as ffmpeg;
use subtitles::SubtitleStyle;

pub(crate) use encoded::Encoded;
pub(crate) use live::{Live, LiveWindow};
#[cfg(test)]
pub(crate) use pipeline::BREAKS;
pub(crate) use stream::{Chunks, Stream, stream};
pub(crate) use vod::Vod;
pub(crate) use wav::wav;

use crate::Error;
use crate::media::{MediaInfo, Opener, Source};
use crate::mux::Muxer;
use crate::plan::Plan;
use crate::profile::Segments;
use crate::sync;
use crate::text::DrawnText;

/// How close a timestamp may fall short of a segment's start and still be
/// taken as at it, in seconds.
const EPSILON: f64 = 1e-3;
/// Segments made ahead of the last one asked for.
const AHEAD: usize = 3;
/// How far past the segment a job makes next a request may be and still
/// wait for it, rather than start a job of its own.
const REACH: usize = 2;
/// How long a request waits for what it asks for.
const WAIT: Duration = Duration::from_secs(60);
/// Segments past where the device moves from one version of the video to
/// another that the one it moved from is still made for, should it come
/// back: of 6 s segments, 30 s, about what a player keeps ahead.
pub(crate) const OVERLAP: usize = 5;

/// What a cast's jobs make.
pub(crate) struct Media {
    pub source: Source,
    /// What opens it, each time a job reads it.
    pub opener: Opener,
    pub info: MediaInfo,
    pub plan: Plan,
    pub kind: Segments,
    /// How long segments are, about, in seconds.
    pub segment: f64,
    /// Seconds subtitles drawn in show after their times, once
    /// `subtitle_speed` has moved them.
    pub subtitle_delay: f64,
    /// What subtitles' times are multiplied by to show.
    pub subtitle_speed: f64,
    /// The copied video's HEVC record with the parameter sets its first
    /// keyframe carries, where its own lacks them: fragmented MP4's `hvc1`
    /// and `dvh1` say it has them.
    pub hvcc: Option<Vec<u8>>,
    /// The text subtitles drawn in, where the plan's are text.
    pub text: Option<DrawnText>,
    /// How subtitles drawn in go, as the app has them: bitmaps at the
    /// bottom rise to where its text at the bottom goes.
    pub subtitle_style: SubtitleStyle,
    /// The pool the video's decoders come from, where it's re-encoded: each
    /// from one of its own, where there's none.
    pub decoders: Option<Arc<Pool>>,
}

/// Wait for `changed` to be rung, until `deadline` at the most as `clock`
/// has it; past it, a request fails as `late` says. A clock stepped on
/// rings `changed` to be seen.
fn wait_until<'a, T>(
    changed: &Condvar,
    state: MutexGuard<'a, T>,
    (deadline, clock): (Instant, &Clock),
    late: &str,
) -> Result<MutexGuard<'a, T>, Error> {
    let left = deadline.saturating_duration_since(clock.now());
    if left.is_zero() {
        return Err(Error::Mux(late.into()));
    }
    Ok(sync::wait_timeout(changed, state, left))
}

/// A packet on its way out.
struct Out {
    packet: Packet,
    /// The output stream: video first, then sound.
    output: usize,
    /// When it shows, in seconds of the source's timeline.
    time: f64,
    key: bool,
    /// For copied video's keyframes, its timestamp in the stream's time base
    /// and the timeline's domain, to match against segment starts exactly.
    mark: Option<i64>,
    /// The version of the video it's of, as the pipeline numbers them.
    version: usize,
}

/// Where a job starts reading.
enum Start {
    Beginning,
    /// At a keyframe of copied video (in its stream's time base and
    /// `domain`); sound from `time`.
    Key {
        key: i64,
        time: f64,
    },
    /// At a keyframe of copied video that starts a segment of the source's
    /// own, `at` seconds from its first as its playlist lists it; as `Key`
    /// otherwise.
    Segment {
        key: i64,
        time: f64,
        at: f64,
    },
    /// At a frame of copied video that isn't a keyframe, where a segment
    /// starts as keyframes are too far apart; as `Key` otherwise.
    Cut {
        key: i64,
        time: f64,
    },
    /// From `time`, in seconds; copied video from the keyframe before it.
    Time(f64),
}

/// Where copied video starts, in its stream's time base and the
/// timeline's domain: at a keyframe there or past it, or at whatever
/// frame is there.
#[derive(Clone, Copy)]
enum Mark {
    Key(i64),
    Cut(i64),
}

/// Where re-encoded video gets keyframes, besides its first frame.
enum Keys {
    /// At these times: the segments' starts.
    At(Vec<f64>, usize),
    /// Every `period` seconds.
    Every { period: f64, next: Option<f64> },
}

impl Keys {
    /// Whether a frame at `time` is to be a keyframe.
    fn due(&mut self, time: f64) -> bool {
        match self {
            Self::At(times, next) => {
                let mut due = false;
                while *next < times.len() && time >= times[*next] - EPSILON {
                    *next += 1;
                    due = true;
                }
                due
            }
            Self::Every { period, next } => match next {
                Some(at) if time < *at - EPSILON => false,
                _ => {
                    *next = Some(time + *period);
                    true
                }
            },
        }
    }
}

/// What reading a source failing partway comes to.
#[derive(Clone, Copy)]
enum Broken {
    /// The source ends there. For a live stream or a progressive one,
    /// which can't be made again from where it broke.
    Ends,
    /// The job fails, so the segments past it aren't made (empty, as at
    /// the source's end) but asked for again, by a job of their own.
    Fails,
}

/// Hand over what was cut, after MP4's init segment if cutting it wrote
/// that.
fn hand_over<P>(
    muxer: &mut Muxer,
    cut: P,
    init: fn(Vec<u8>) -> P,
    deliver: &mut dyn FnMut(P) -> bool,
) -> bool {
    if let Some(bytes) = muxer.take_init()
        && !deliver(init(bytes))
    {
        return false;
    }
    deliver(cut)
}

#[cfg(test)]
#[path = "tests/job.rs"]
mod tests;
