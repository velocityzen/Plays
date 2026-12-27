//! The frames of a clip, decoded with FFmpeg, to compare the captured pictures
//! with.
//!
//! Each frame has its time, whether it is a keyframe, and a [`Thumb`], which
//! is shrunk in the same way as a captured picture.
//!
//! It takes minutes to decode a long 4K clip, so the frames are saved in a
//! file. The name of the file contains the name, the size and the change time
//! of the clip. A changed clip is therefore decoded again.

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::UNIX_EPOCH;

use ffmpeg_next::format::Pixel;
use ffmpeg_next::software::scaling;
use ffmpeg_next::{codec, frame, media};

use crate::matching::looks_like;
use crate::thumb::{CELLS, COLUMNS, ROWS, SAMPLES, Thumb};

/// What a file of frames starts with, its layout's version in it.
const MAGIC: &[u8] = b"screen-bench frames 1\n";

/// A frame of a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// The time of the frame in the clip, in seconds.
    pub time: f64,
    /// Whether this is a keyframe, which a player can decode without other
    /// frames.
    pub keyframe: bool,
    /// The frame, shrunk for the comparison.
    pub thumb: Thumb,
}

/// A decoded clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// The width of the video divided by its height, as a player shows it.
    pub aspect: f64,
    /// The frames, in the order in which they are shown.
    pub frames: Vec<Frame>,
}

impl Clip {
    /// Returns for each frame whether it is a keyframe.
    pub fn keyframes(&self) -> Vec<bool> {
        self.frames.iter().map(|frame| frame.keyframe).collect()
    }

    /// Returns the time of each frame, in seconds.
    pub fn times(&self) -> Vec<f64> {
        self.frames.iter().map(|frame| frame.time).collect()
    }

    /// Returns the time from the first to the last frame, in seconds.
    pub fn duration(&self) -> f64 {
        match (self.frames.first(), self.frames.last()) {
            (Some(first), Some(last)) => last.time - first.time,
            _ => 0.0,
        }
    }

    /// Returns the average number of frames per second, or `None` if the clip
    /// has fewer than two frames.
    pub fn frame_rate(&self) -> Option<f64> {
        let duration = self.duration();
        (self.frames.len() > 1 && duration > 0.0).then(|| (self.frames.len() - 1) as f64 / duration)
    }

    /// Returns the position after `skips` seeks of `step` seconds each,
    /// starting at `from`.
    ///
    /// Each seek goes to the first keyframe at or after its target, as in a
    /// player that seeks fast. All times are in seconds. Returns `None` if a
    /// seek goes past the last keyframe.
    pub fn skipped_to(&self, from: f64, step: f64, skips: usize) -> Option<f64> {
        let keys: Vec<f64> = self
            .frames
            .iter()
            .filter(|frame| frame.keyframe)
            .map(|frame| frame.time)
            .collect();
        (0..skips).try_fold(from, |at, _| {
            let aim = at + step;
            keys.get(keys.partition_point(|&key| key < aim)).copied()
        })
    }

    /// Returns the start of the part in which the most frames differ from the
    /// frame before.
    ///
    /// The part lasts `span` seconds, and is between the positions `from` and
    /// `to`. A picture can be followed frame by frame there. Positions are
    /// shares of the duration, from 0 to 1. If several parts are equally good,
    /// the first one is returned. If no part fits, the result is `from`.
    pub fn busiest(&self, span: f64, from: f64, to: f64) -> f64 {
        let duration = self.duration();
        let Some(first) = self.frames.first().map(|frame| frame.time) else {
            return from;
        };
        if duration <= 0.0 || span <= 0.0 {
            return from;
        }
        // How many frames tell from the one before, up to each.
        let mut told = vec![0usize; self.frames.len() + 1];
        for (index, frame) in self.frames.iter().enumerate() {
            let new = index > 0 && !looks_like(&self.frames[index - 1].thumb, &frame.thumb);
            told[index + 1] = told[index] + usize::from(new);
        }
        let index_at = |time: f64| self.frames.partition_point(|frame| frame.time < time);
        let mut best = (0, from);
        let mut start = index_at(first + duration * from);
        while let Some(frame) = self.frames.get(start) {
            let part = (frame.time - first) / duration;
            if part + span / duration > to {
                break;
            }
            let end = index_at(frame.time + span);
            let busy = told[end] - told[start];
            if busy > best.0 {
                best = (busy, part);
            }
            start += 1;
        }
        best.1
    }

    /// Returns the index of the frame at the position `part`, from 0 to 1, as
    /// on a seek bar.
    ///
    /// The result is 0 for a clip without frames.
    pub fn frame_at(&self, part: f64) -> usize {
        let (Some(first), Some(last)) = (self.frames.first(), self.frames.last()) else {
            return 0;
        };
        let time = first.time + (last.time - first.time) * part.clamp(0.0, 1.0);
        self.frames
            .partition_point(|frame| frame.time <= time)
            .saturating_sub(1)
    }
}

/// Returns the frames of the clip at `path`.
///
/// The frames come from the file that an earlier call saved in the folder
/// `kept`. If there is no such file, the clip is decoded and the file is
/// saved.
///
/// # Errors
///
/// Returns an error if the clip cannot be read or decoded, or if the file
/// cannot be saved.
pub fn load(path: &Path, kept: &Path) -> Result<Clip, String> {
    let file = kept_file(path, kept)?;
    if let Ok(clip) = read(&file) {
        return Ok(clip);
    }
    let clip = decode(path)?;
    fs::create_dir_all(kept).map_err(|err| format!("{}: {err}", kept.display()))?;
    write(&clip, &file).map_err(|err| format!("{}: {err}", file.display()))?;
    Ok(clip)
}

/// Where the frames of the clip at `path` are kept in `kept`: named for its
/// name, size and when it last changed, so a changed clip is decoded again.
fn kept_file(path: &Path, kept: &Path) -> Result<PathBuf, String> {
    let metadata = fs::metadata(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let changed = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs());
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    Ok(kept.join(format!("{name}-{}-{changed}.frames", metadata.len())))
}

/// Decodes the clip at `path`, without a saved file.
///
/// # Errors
///
/// Returns an error if the file cannot be opened or decoded, or if it has no
/// video frames.
pub fn decode(path: &Path) -> Result<Clip, String> {
    let fail = |err: ffmpeg_next::Error| format!("{}: {err}", path.display());
    ffmpeg_safe::init().map_err(fail)?;
    let mut input = ffmpeg_safe::input_file(path).map_err(fail)?;
    let stream = input
        .streams()
        .best(media::Type::Video)
        .ok_or_else(|| format!("{} has no video", path.display()))?;
    let index = stream.index();
    let time_base = f64::from(stream.time_base());
    let mut context =
        codec::context::Context::from_parameters(stream.parameters()).map_err(fail)?;
    // `safe` only exists with older FFmpeg versions, hence the struct update.
    #[allow(clippy::needless_update)]
    context.set_threading(codec::threading::Config {
        kind: codec::threading::Type::Frame,
        count: thread::available_parallelism().map_or(4, NonZero::get),
        ..Default::default()
    });
    let mut decoder = context.decoder().video().map_err(fail)?;
    let ratio = decoder.aspect_ratio();
    let pixel_aspect = if ratio.numerator() > 0 && ratio.denominator() > 0 {
        f64::from(ratio)
    } else {
        1.0
    };
    let aspect = f64::from(decoder.width()) * pixel_aspect / f64::from(decoder.height());
    let mut shrinker = Shrinker::default();
    let mut frames = Vec::new();
    for (stream, packet) in input.packets() {
        if stream.index() == index {
            decoder.send_packet(&packet).map_err(fail)?;
            shrinker.take(&mut decoder, time_base, &mut frames)?;
        }
    }
    decoder.send_eof().map_err(fail)?;
    shrinker.take(&mut decoder, time_base, &mut frames)?;
    if frames.is_empty() {
        return Err(format!("{} decoded to no frames", path.display()));
    }
    frames.sort_by(|a: &Frame, b| a.time.total_cmp(&b.time));
    Ok(Clip { aspect, frames })
}

/// Decoded frames shrunk to grey pictures of `SAMPLES` pixels a cell, by
/// FFmpeg's area averaging, so each pixel is its part's mean.
#[derive(Default)]
struct Shrinker {
    scaler: Option<scaling::Context>,
}

impl Shrinker {
    /// Each frame the decoder has ready, shrunk, put in `frames`.
    fn take(
        &mut self,
        decoder: &mut ffmpeg_next::decoder::Video,
        time_base: f64,
        frames: &mut Vec<Frame>,
    ) -> Result<(), String> {
        let mut decoded = frame::Video::empty();
        while decoder.receive_frame(&mut decoded).is_ok() {
            let Some(time) = decoded.timestamp().or(decoded.pts()) else {
                continue;
            };
            let thumb = self.shrink(&decoded)?;
            frames.push(Frame {
                time: time as f64 * time_base,
                keyframe: decoded.is_key(),
                thumb,
            });
        }
        Ok(())
    }

    fn shrink(&mut self, decoded: &frame::Video) -> Result<Thumb, String> {
        let (width, height) = ((COLUMNS * SAMPLES) as u32, (ROWS * SAMPLES) as u32);
        if self.scaler.is_none() {
            let scaler = scaling::Context::get(
                decoded.format(),
                decoded.width(),
                decoded.height(),
                Pixel::GRAY8,
                width,
                height,
                scaling::Flags::AREA,
            )
            .map_err(|err| format!("shrinking frames: {err}"))?;
            self.scaler = Some(scaler);
        }
        let mut grey = frame::Video::empty();
        let scaler = self.scaler.as_mut().ok_or("no scaler")?;
        scaler
            .run(decoded, &mut grey)
            .map_err(|err| format!("shrinking a frame: {err}"))?;
        let (pixels, stride) =
            ffmpeg_safe::plane(&grey, 0).ok_or("a shrunk frame has no picture")?;
        Thumb::of_grey(pixels, stride, width as usize, height as usize)
            .ok_or_else(|| "a shrunk frame is too small".to_owned())
    }
}

/// `clip` put in `file`.
fn write(clip: &Clip, file: &Path) -> io::Result<()> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend(clip.aspect.to_le_bytes());
    bytes.extend((clip.frames.len() as u64).to_le_bytes());
    for frame in &clip.frames {
        bytes.extend(frame.time.to_le_bytes());
        bytes.push(u8::from(frame.keyframe));
        bytes.extend(frame.thumb.0);
    }
    fs::File::create(file)?.write_all(&bytes)
}

/// The clip put in `file`.
fn read(file: &Path) -> io::Result<Clip> {
    let mut bytes = Vec::new();
    fs::File::open(file)?.read_to_end(&mut bytes)?;
    let broken = || io::Error::new(io::ErrorKind::InvalidData, "not a file of frames");
    let rest = bytes.strip_prefix(MAGIC).ok_or_else(broken)?;
    let (aspect, rest) = rest.split_first_chunk::<8>().ok_or_else(broken)?;
    let (count, mut rest) = rest.split_first_chunk::<8>().ok_or_else(broken)?;
    let count = usize::try_from(u64::from_le_bytes(*count)).map_err(|_| broken())?;
    if rest.len() != count * (8 + 1 + CELLS) {
        return Err(broken());
    }
    let mut frames = Vec::with_capacity(count);
    while let Some((time, after)) = rest.split_first_chunk::<8>() {
        let (&keyframe, after) = after.split_first().ok_or_else(broken)?;
        let (thumb, after) = after.split_first_chunk::<CELLS>().ok_or_else(broken)?;
        frames.push(Frame {
            time: f64::from_le_bytes(*time),
            keyframe: keyframe != 0,
            thumb: Thumb(*thumb),
        });
        rest = after;
    }
    Ok(Clip {
        aspect: f64::from_le_bytes(*aspect),
        frames,
    })
}

#[cfg(test)]
#[path = "tests/reference.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/reference_samples.rs"]
mod samples;
