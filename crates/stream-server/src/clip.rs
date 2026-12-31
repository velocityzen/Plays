//! A part of a file, saved as a file of its own.
//!
//! There are two [ways](ClipWay) to save it. As it is, the clip has the same
//! packets as the file, so it is saved fast and loses nothing. Its video can
//! start only at a keyframe, a frame that a player can show without the frames
//! before it. So the clip starts at the last keyframe before the part. The
//! exact way re-encodes the video on a hardware encoder, to start and end at
//! the frames that were asked for.
//!
//! Both ways copy all sound and all text and bitmap subtitles, with their
//! delays. A part of a stream is first kept in a file, because a stream cannot
//! be read as often as a file. The modules do this work:
//!
//! - `kept` reads a part of a stream, and keeps it.
//! - `cut` decides which packets go in the clip.
//! - `reading` reads the file.
//! - `format` writes the new file.

mod cut;
mod format;
mod kept;
mod reading;

use std::io::{Seek, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use decoders::pool::Pool;
use ffmpeg::format::context::Input;
use ffmpeg::format::stream::{Disposition, Stream};
use ffmpeg::{Packet, media};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::StreamSetup;
use filters::Filters;
use subtitles::SubtitleStyle;

use crate::Error;
use crate::adjust::Adjustments;
use crate::encode::Encoders;
use crate::hvcc;
use crate::job::{Encoded, Media};
use crate::media::{MediaInfo, Opener, Source, StreamKind, Track, open};
use crate::plan::{self, Pick, Plan};
use crate::profile::Segments;
use crate::seeking::{EPSILON, keyframe_by};
use crate::segments::set_discard;
use cut::{Cues, Moved, VideoCut};
pub use format::ClipFormat;
use format::{About, Chapter, NewTrack, Writer};
pub use kept::{ClipStream, StreamPackets};
use reading::{Copied, Kind, Reading, Video};

/// The length of a frame of video that does not say its frame rate, in
/// seconds.
const FRAME: f64 = 1.0 / 25.0;
/// Tags that are not true for a part of a file, or that say what another
/// program wrote.
const NOT_KEPT: [&str; 10] = [
    "bps",
    "compatible_brands",
    "duration",
    "encoder",
    "major_brand",
    "minor_version",
    "number_of_bytes",
    "number_of_frames",
    "timecode",
    "variant_bitrate",
];

/// What a clip is a part of.
#[derive(Clone)]
pub enum ClipSource {
    /// The file at this path.
    File(PathBuf),
    /// A stream, whose part is read once and kept until the clip is saved.
    Stream(ClipStream),
}

impl From<PathBuf> for ClipSource {
    fn from(path: PathBuf) -> Self {
        Self::File(path)
    }
}

impl From<ClipStream> for ClipSource {
    fn from(stream: ClipStream) -> Self {
        Self::Stream(stream)
    }
}

/// The part of a file or a stream to save, and what to change in it.
///
/// Positions are in seconds, from the start of the file.
#[derive(Clone)]
pub struct ClipRequest {
    /// The file or the stream.
    pub source: ClipSource,
    /// The position at which the clip starts.
    pub from: f64,
    /// The position at which the clip ends.
    pub to: f64,
    /// The time in the file at which position 0 is, in seconds.
    ///
    /// `None` for [`MediaInfo::start`]. A player that counts from another time
    /// gives that time, so that its positions are the same here. For a stream,
    /// `None` is time 0. The position of a live stream can be negative.
    pub start: Option<f64>,
    /// The choice of the video stream. A clip has at most one.
    ///
    /// For a stream, [`StreamPackets::video`] says which one it is.
    pub video: Pick,
    /// The delay of the sound after the picture, in seconds.
    ///
    /// A negative value plays the sound before the picture.
    pub audio_delay: f64,
    /// The delay of the subtitles after their times, in seconds.
    pub subtitle_delay: f64,
    /// The factor for the times of the subtitles, where 1 changes nothing.
    pub subtitle_speed: f64,
    /// The changes to the picture, or `None` for only those that the file asks
    /// for. A clip that is saved as it is does not have them.
    pub adjustments: Option<Adjustments>,
    /// The filters for the frames. A clip that is saved as it is does not have
    /// them.
    pub filters: Filters,
    /// The pool that the video decoders come from. With `None`, the clip makes
    /// a pool that keeps no decoders.
    pub decoders: Option<Arc<Pool>>,
    /// The hardware encoders for the exact way.
    ///
    /// Give the same value to all casts and clips of an app. See [`Encoders`].
    pub encoders: Arc<Encoders>,
}

impl ClipRequest {
    /// Creates a request for the part of `source` from one position to another,
    /// without changes.
    pub fn new(source: impl Into<ClipSource>, from: f64, to: f64) -> Self {
        Self {
            source: source.into(),
            from,
            to,
            start: None,
            video: Pick::Best,
            audio_delay: 0.0,
            subtitle_delay: 0.0,
            subtitle_speed: 1.0,
            adjustments: None,
            filters: Filters::default(),
            decoders: None,
            encoders: Arc::default(),
        }
    }
}

/// How a clip is saved.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ClipWay {
    /// The clip has the packets of the file. Its video starts at the last
    /// keyframe before the part.
    AsItIs,
    /// The clip starts with the frame that shows at the start of the part, and
    /// ends at the end of the part. A hardware encoder encodes the video again,
    /// and the rest is copied.
    Exact,
}

/// What a clip has, once it is saved.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Saved {
    /// The position at which it starts.
    pub from: f64,
    /// The position at which it ends.
    pub to: f64,
    /// The number of tracks of sound and subtitles that its format cannot
    /// hold. It does not have those.
    pub left_out: usize,
}

/// A part of a file that can be saved as a file of its own.
pub struct Clip {
    request: ClipRequest,
    /// The file that it is read from, and what opens it.
    source: Source,
    opener: Opener,
    media: MediaInfo,
    /// The time in the file at which position 0 is, in seconds.
    start: f64,
    /// The part asked for, in seconds of the file's timeline.
    part: (f64, f64),
    video: Option<Picture>,
    /// The sound and the subtitles.
    tracks: Vec<Heard>,
    /// Which of `tracks` each format holds, and whether it holds the video.
    held: Vec<Held>,
    /// The number of tracks of a stream that no file could keep.
    lost: usize,
    fonts: Vec<NewTrack>,
    /// The tags and the chapters of the whole file, on its own timeline.
    about: About,
    /// How the exact way re-encodes the video, if this computer can.
    plan: Option<Plan>,
    stop: Arc<AtomicBool>,
}

/// The video of a clip.
struct Picture {
    /// The index of its stream in the file.
    stream: usize,
    track: NewTrack,
    /// When the keyframe shows that a copy starts at, in the time base of the
    /// stream.
    keyframe: i64,
    /// When the frame shows that is on the screen as the part starts, in
    /// seconds. `None` if there is none yet.
    on_screen: Option<f64>,
}

impl Picture {
    /// The usual length of a frame, in seconds.
    fn frame(&self) -> f64 {
        (self.track.frame_rate).map_or(FRAME, |rate| rate.invert().into())
    }
}

/// A track of sound or subtitles.
struct Heard {
    /// The index of its stream in the file.
    stream: usize,
    track: NewTrack,
    sound: bool,
}

/// What a format holds of a clip.
struct Held {
    format: ClipFormat,
    video: bool,
    tracks: Vec<bool>,
}

impl Clip {
    /// Opens the file of a clip, and finds out how the clip can be saved.
    ///
    /// This function reads the file, so it blocks. It stops early if `stop`
    /// becomes `true`, and so does [`save`](Self::save).
    ///
    /// The part of a stream is read here, as a whole. This can take as long as
    /// the part plays, so the function calls `progress` often, with how much of
    /// it came, from 0 to 1. It does not call it for a file.
    ///
    /// # Errors
    ///
    /// Returns an error in these cases:
    ///
    /// - The file cannot be read.
    /// - The stream does not come a second time, or stops before the end of the
    ///   part, or a piece of it is missing.
    /// - The part is empty, or after the end of the file.
    /// - The file has no video and no sound.
    pub fn open(
        mut request: ClipRequest,
        stop: Arc<AtomicBool>,
        mut progress: impl FnMut(f64),
    ) -> Result<Self, Error> {
        crate::init();
        if is_empty(request.from, request.to) {
            return Err(nothing());
        }
        let (source, opener, lost) = match &request.source {
            ClipSource::File(path) => (Source::File(path.clone()), Opener::default(), 0),
            ClipSource::Stream(stream) => {
                let kept = kept::keep(stream, &request, &stop, &mut progress)?;
                let (source, opener) = kept.source();
                // Its times go on from there.
                request.start = Some(request.start.unwrap_or_default() - kept.zero);
                request.video = kept.video;
                (source, opener, kept.lost)
            }
        };
        let (opened, media) = open(&opener, &source, &stop)?;
        let mut input = opened.input;
        let start = request.start.unwrap_or(media.start);
        let end = media.duration.map(|duration| media.start + duration);
        // Only a stream goes back to before its position 0.
        let from = (start + request.from).max(start.min(media.start));
        let to = (start + request.to).min(end.unwrap_or(f64::INFINITY));
        if is_empty(from, to) {
            return Err(nothing());
        }
        let stream = match request.video {
            Pick::Off => None,
            Pick::Best => media.first(Track::Video),
            Pick::Stream(stream) => (media.video(stream)).map(|_| stream),
        };
        let tracks: Vec<Heard> = (input.streams())
            .filter_map(|stream| {
                let sound = match media.stream(stream.index())?.kind {
                    StreamKind::Audio(_) => true,
                    StreamKind::Subtitle { .. } => false,
                    _ => return None,
                };
                Some(Heard {
                    stream: stream.index(),
                    track: track(&stream),
                    sound,
                })
            })
            .collect();
        if stream.is_none() && !tracks.iter().any(|track| track.sound) {
            return Err(Error::Source("the file has no video and no sound".into()));
        }
        let fonts = (input.streams())
            .filter(|stream| stream.parameters().medium() == media::Type::Attachment)
            .filter(|stream| {
                // Matroska does not take a file without these.
                let tags = stream.metadata();
                [c"filename", c"mimetype"].map(|key| ffmpeg_safe::tag(&tags, key).is_some())
                    == [true, true]
            })
            .map(|stream| track(&stream))
            .collect();
        let about = about(&input);
        let video = (stream.and_then(|stream| input.stream(stream)))
            .map(|stream| (stream.index(), track(&stream)));
        let video = match video {
            Some((stream, track)) => Some(picture(&mut input, stream, track, (from, to))?),
            None => None,
        };
        let held = (ClipFormat::ALL.into_iter())
            .map(|format| Held {
                format,
                video: (video.as_ref()).is_none_or(|video| format.holds(&video.track)),
                tracks: (tracks.iter())
                    .map(|heard| format.holds(&heard.track))
                    .collect(),
            })
            .collect();
        let plan = (video.as_ref()).and_then(|video| {
            let (adjustments, filters) = (request.adjustments, request.filters);
            plan::for_a_clip(
                &media,
                video.stream,
                adjustments,
                filters,
                &request.encoders,
            )
        });
        Ok(Self {
            request,
            source,
            opener,
            media,
            start,
            part: (from, to),
            video,
            tracks,
            held,
            lost,
            fonts,
            about,
            plan,
            stop,
        })
    }

    /// Returns `true` if the clip has video, and not only sound.
    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    /// Returns the position at which a clip saved in this way starts.
    ///
    /// [`ClipWay::AsItIs`] can start much earlier than was asked for, and
    /// [`ClipWay::Exact`] by less than one frame.
    pub fn starts(&self, way: ClipWay) -> f64 {
        let from = match (way, &self.video) {
            (ClipWay::AsItIs, Some(video)) => {
                video.keyframe as f64 * f64::from(video.track.time_base)
            }
            _ => self.part.0,
        };
        from - self.start
    }

    /// Returns `true` if [`ClipWay::Exact`] is possible.
    ///
    /// It needs video, and a hardware encoder that keeps the size, the bit
    /// depth and the HDR format of the video. A clip with only sound is always
    /// exact.
    pub fn can_be_exact(&self) -> bool {
        self.plan.is_some()
    }

    /// Returns the format that holds the most tracks of a clip saved in this
    /// way, or `None` if none holds its video.
    ///
    /// If several formats hold as many tracks, this is the first of them in
    /// [`ClipFormat::ALL`].
    pub fn format(&self, way: ClipWay) -> Option<ClipFormat> {
        (ClipFormat::ALL.into_iter())
            .filter_map(|format| Some((format, self.left_out(way, format)?)))
            .min_by_key(|(_, left_out)| *left_out)
            .map(|(format, _)| format)
    }

    /// Returns how many tracks of sound and subtitles this format cannot hold,
    /// or `None` if a clip saved in this way cannot be in this format.
    pub fn left_out(&self, way: ClipWay, format: ClipFormat) -> Option<usize> {
        let held = self.held.iter().find(|held| held.format == format)?;
        // Each format holds what the encoders make: H.264 and HEVC.
        let main = match (&self.video, way) {
            (Some(_), ClipWay::Exact) => true,
            (Some(_), ClipWay::AsItIs) => held.video,
            (None, _) => {
                (self.tracks.iter().zip(&held.tracks)).any(|(track, held)| track.sound && *held)
            }
        };
        main.then(|| self.lost + held.tracks.iter().filter(|held| !**held).count())
    }

    /// Saves the clip.
    ///
    /// This function blocks until the clip is saved. It calls `progress` often,
    /// with the part that is done, from 0 to 1. If it fails, what it wrote to
    /// `file` is not a whole file, so delete it.
    ///
    /// # Errors
    ///
    /// Returns an error in these cases:
    ///
    /// - The file cannot be read, or the clip cannot be written, for example
    ///   because the disk is full.
    /// - The format cannot hold the video, see [`left_out`](Self::left_out).
    /// - The way is [`ClipWay::Exact`], and it is not possible, see
    ///   [`can_be_exact`](Self::can_be_exact).
    /// - `stop`, which [`open`](Self::open) was given, is `true`.
    pub fn save(
        &self,
        way: ClipWay,
        format: ClipFormat,
        file: impl Write + Seek + Send + 'static,
        mut progress: impl FnMut(f64),
    ) -> Result<Saved, Error> {
        let Some(left_out) = self.left_out(way, format) else {
            return Err(Error::Mux(format!("{} can't hold this", format.name())));
        };
        let (from, to) = match (&self.video, way) {
            (Some(video), ClipWay::Exact) => {
                self.save_exactly(video, format, file, &mut progress)?
            }
            _ => self.save_as_it_is(format, file, &mut progress)?,
        };
        Ok(Saved {
            from: from - self.start,
            to: to - self.start,
            left_out,
        })
    }

    /// Save it with the packets of the file. Returns its part, in seconds of
    /// the file's timeline.
    fn save_as_it_is(
        &self,
        format: ClipFormat,
        file: impl Write + Seek + Send + 'static,
        progress: &mut dyn FnMut(f64),
    ) -> Result<(f64, f64), Error> {
        let mut part = self.part;
        let mut video = None;
        if let Some(picture) = &self.video {
            let time_base = f64::from(picture.track.time_base);
            let frame = ((picture.frame() / time_base).round() as i64).max(1);
            let cut = VideoCut::new(picture.keyframe, part.1 / time_base, frame);
            part.0 = picture.keyframe as f64 * time_base;
            video = Some((picture.stream, time_base, Video::Copied(cut)));
        }
        let (tracks, heard) = self.copied(format);
        let new = (self.video.iter().map(|video| &video.track)).chain(tracks);
        let mut writer = self.writer(format, file, new, part)?;
        let mut reading = Reading::open(self.input()?, video, heard, part)?;
        while reading.step(&mut writer)? {
            self.stopped()?;
            progress(done(reading.reached(), part));
        }
        if self.video.is_some() && !reading.has_video() {
            return Err(Error::Source("there is no keyframe in this part".into()));
        }
        writer.finish()?;
        Ok(reading.part())
    }

    /// Save it with its video encoded again. Returns its part, in seconds of
    /// the file's timeline.
    fn save_exactly(
        &self,
        video: &Picture,
        format: ClipFormat,
        file: impl Write + Seek + Send + 'static,
        progress: &mut dyn FnMut(f64),
    ) -> Result<(f64, f64), Error> {
        let plan = self.plan.clone().ok_or_else(|| {
            Error::Encode("this computer has no hardware encoder for this video".into())
        })?;
        let (asked, to) = self.part;
        let from = video.on_screen.unwrap_or(asked);
        let mut encoded = Encoded::open(&self.media(plan), (from, to), Arc::clone(&self.stop))?;
        let mut next = encoded.next()?;
        let (Some((shown, _)), Some(stream)) = (&next, encoded.stream()) else {
            return Err(Error::Source("there is no frame in this part".into()));
        };
        // It starts with the whole of its first frame, unless that is on the
        // screen for longer than frames usually are.
        let part = (shown.max(asked - video.frame()), to);
        let ticks = f64::from(stream.time_base).recip();
        let zero = (part.0 * ticks).round() as i64;
        let track = NewTrack {
            parameters: stream.parameters.clone(),
            time_base: stream.time_base,
            frame_rate: None,
            pixels: None,
            ..video.track.clone()
        };
        let (tracks, heard) = self.copied(format);
        let new = std::iter::once(&track).chain(tracks);
        let mut writer = self.writer(format, file, new, part)?;
        let clock = f64::from(video.track.time_base);
        let clock = Some((video.stream, clock, Video::Clock));
        let mut reading = Reading::open(self.input()?, clock, heard, part)?;
        let mut reads = true;
        // The packets of all tracks go in the file by their times.
        while reads || next.is_some() {
            self.stopped()?;
            match next.take() {
                Some((time, mut packet)) if !reads || time <= reading.reached() => {
                    let shown = time.max(part.0);
                    let most = ((to - shown) * ticks).round() as i64;
                    packet.set_duration(packet.duration().min(most.max(1)));
                    let by = packet.pts().map_or(zero, |pts| pts.min(zero));
                    writer.write(moved(packet, -by), 0)?;
                    next = encoded.next()?;
                    progress(done(time, part));
                }
                waits => {
                    next = waits;
                    reads = reading.step(&mut writer)?;
                }
            }
        }
        writer.finish()?;
        Ok(part)
    }

    /// The tracks of sound and subtitles that `format` holds, and how to copy
    /// each.
    fn copied(&self, format: ClipFormat) -> (Vec<&NewTrack>, Vec<Copied>) {
        let first = usize::from(self.video.is_some());
        let held = self.held.iter().find(|held| held.format == format);
        let held = held.map_or(&[][..], |held| &held.tracks);
        (self.tracks.iter().zip(held))
            .filter(|(_, held)| **held)
            .enumerate()
            .map(|(index, (heard, _))| {
                let request = &self.request;
                let (speed, delay, kind) = if heard.sound {
                    (1.0, request.audio_delay, Kind::Sound)
                } else {
                    let cues = Kind::Subtitles(Cues::default());
                    (request.subtitle_speed, request.subtitle_delay, cues)
                };
                let copied = Copied {
                    input: heard.stream,
                    output: first + index,
                    moved: Moved {
                        time_base: f64::from(heard.track.time_base),
                        origin: self.start,
                        speed,
                        delay,
                    },
                    kind,
                };
                (&heard.track, copied)
            })
            .unzip()
    }

    /// A writer of a file in `format` with `tracks`, for a clip of `part`.
    fn writer<'a>(
        &'a self,
        format: ClipFormat,
        file: impl Write + Seek + Send + 'static,
        tracks: impl Iterator<Item = &'a NewTrack>,
        part: (f64, f64),
    ) -> Result<Writer, Error> {
        // Only Matroska has room for fonts, which its styled subtitles need.
        let fonts = (format == ClipFormat::Mkv).then_some(&self.fonts);
        let tracks = tracks.chain(fonts.into_iter().flatten());
        Writer::new(format, file, tracks, &about_part(&self.about, part))
    }

    /// Its file, opened again.
    fn input(&self) -> Result<Input, Error> {
        self.opener.open(&self.source, Arc::clone(&self.stop))
    }

    /// What the exact way encodes, by `plan`.
    fn media(&self, plan: Plan) -> Media {
        Media {
            source: self.source.clone(),
            opener: self.opener.clone(),
            info: self.media.clone(),
            plan,
            kind: Segments::Fmp4,
            segment: 0.0,
            subtitle_delay: 0.0,
            subtitle_speed: 1.0,
            hvcc: None,
            text: None,
            subtitle_style: SubtitleStyle::default(),
            decoders: self.request.decoders.clone(),
        }
    }

    fn stopped(&self) -> Result<(), Error> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(Error::Source("saving the clip was stopped".into()));
        }
        Ok(())
    }
}

fn is_empty(from: f64, to: f64) -> bool {
    from.is_nan() || to.is_nan() || to - from <= EPSILON
}

fn nothing() -> Error {
    Error::Source("there is nothing in this part".into())
}

/// How much of `part` is done at `time`, from 0 to 1.
fn done(time: f64, (from, to): (f64, f64)) -> f64 {
    ((time - from) / (to - from)).clamp(0.0, 1.0)
}

/// `packet`, with its times `by` later.
fn moved(mut packet: Packet, by: i64) -> Packet {
    packet.set_pts(packet.pts().map(|pts| pts + by));
    packet.set_dts(packet.dts().map(|dts| dts + by));
    packet
}

/// `stream`, as a track of a new file.
fn track(stream: &Stream) -> NewTrack {
    StreamSetup::of(stream).into()
}

impl From<StreamSetup> for NewTrack {
    fn from(setup: StreamSetup) -> Self {
        Self {
            parameters: setup.parameters,
            time_base: setup.time_base,
            frame_rate: setup.frame_rate,
            pixels: setup.pixels,
            disposition: setup.disposition - Disposition::ATTACHED_PIC,
            tags: still_true(setup.tags),
        }
    }
}

/// Those of `tags` that are true for a part of the file as well.
fn still_true(tags: Vec<(String, String)>) -> Vec<(String, String)> {
    (tags.into_iter())
        .filter(|(key, _)| {
            let key = key.to_ascii_lowercase();
            // Those of mkvmerge can have a language after them.
            let name = key.split('-').next().unwrap_or_default();
            !NOT_KEPT.contains(&name) && !name.starts_with("_statistics")
        })
        .collect()
}

/// What `input` says of itself, on its own timeline.
fn about(input: &Input) -> About {
    About {
        tags: still_true(ffmpeg_safe::tags(&input.metadata())),
        chapters: (input.chapters())
            .map(|chapter| {
                let time_base = f64::from(chapter.time_base());
                Chapter {
                    from: chapter.start() as f64 * time_base,
                    to: chapter.end() as f64 * time_base,
                    title: ffmpeg_safe::tag(&chapter.metadata(), c"title").unwrap_or_default(),
                }
            })
            .collect(),
    }
}

/// `about` for a clip of `part`: with the chapters in it, by its own times.
fn about_part(about: &About, (from, to): (f64, f64)) -> About {
    About {
        tags: about.tags.clone(),
        chapters: (about.chapters.iter())
            .filter(|chapter| chapter.to > from + EPSILON && chapter.from < to - EPSILON)
            .map(|chapter| Chapter {
                from: chapter.from.max(from) - from,
                to: chapter.to.min(to) - from,
                title: chapter.title.clone(),
            })
            .collect(),
    }
}

/// The video of a clip of `part`: which of its frames both ways start at. A
/// copy starts at the last keyframe at or before the start of the part, or
/// else at the first one in it.
fn picture(
    input: &mut Input,
    video: usize,
    mut track: NewTrack,
    (from, to): (f64, f64),
) -> Result<Picture, Error> {
    let time_base = f64::from(track.time_base);
    set_discard(input, Some(video));
    let ts = (from * f64::from(ffmpeg::ffi::AV_TIME_BASE)).round() as i64;
    keyframe_by(input, ts, video)?;
    let (mut keyframe, mut on_screen) = (None, None::<f64>);
    for (stream, packet) in input.packets() {
        let Some(ts) = packet.dts().or(packet.pts()) else {
            continue;
        };
        if stream.index() != video {
            continue;
        }
        let shows = packet.pts().unwrap_or(ts);
        let time = shows as f64 * time_base;
        let is_late = time > from + EPSILON;
        if packet.is_key() && (!is_late || keyframe.is_none()) {
            keyframe = Some(shows);
            complete(&mut track, &packet);
        }
        if !is_late && keyframe.is_some() {
            on_screen = Some(on_screen.map_or(time, |shown| shown.max(time)));
        }
        // Nothing after this shows before the clip starts.
        let read_to = ts as f64 * time_base;
        if (keyframe.is_some() && read_to > from + EPSILON) || read_to >= to {
            break;
        }
    }
    let keyframe =
        keyframe.ok_or_else(|| Error::Source("there is no keyframe in this part".into()))?;
    Ok(Picture {
        stream: video,
        track,
        keyframe,
        on_screen,
    })
}

/// Give `track` the parameter sets of `keyframe`, if it is HEVC and only its
/// frames have them: MP4 needs them in its header.
fn complete(track: &mut NewTrack, keyframe: &Packet) {
    if track.parameters.id() != ffmpeg::codec::Id::HEVC {
        return;
    }
    let record = ffmpeg_safe::extradata(&track.parameters);
    let whole = (keyframe.data())
        .and_then(|sample| hvcc::completed(record, sample))
        .and_then(|record| ffmpeg_safe::with_extradata(&track.parameters, &record));
    if let Some(whole) = whole {
        track.parameters = whole;
    }
}

#[cfg(test)]
#[path = "tests/clip_samples.rs"]
mod samples;
#[cfg(test)]
#[path = "tests/clip.rs"]
mod tests;
