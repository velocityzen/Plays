//! Keeps a part of a stream in a file, to make a clip of it.
//!
//! A clip reads its file several times, and a stream can be read only once, or
//! not again soon. So the part is read once, with what a clip needs around it,
//! and goes in a file that no folder lists. The clip is then made from that
//! file in the same way as from any other.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::FileExt as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use ffmpeg::format::context::StreamIo;
use ffmpeg::{Packet, format, media};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::StreamSetup;

use super::cut::Moved;
use super::format::{About, ClipFormat, NewTrack, Writer};
use super::reading::{LAG, SUBTITLES_BEFORE, WAITS};
use super::{ClipRequest, complete, moved};
use crate::Error;
use crate::decode_times::DecodeTimes;
use crate::media::{Opened, Opener, Source, Stopped, stopping};
use crate::plan::Pick;
use crate::seeking::{EPSILON, MAX_SEEKS_BACK, SEEK_BACK};

/// What the source of a clip is called that is a part of a stream.
const NAME: &str = "the part of the stream";

/// How long before the first keyframe the file starts, in seconds. Sound that
/// is there as that shows started before it, and MKV has no negative times.
const LEAD: f64 = 1.0;

/// A stream that is open, to read a part of it.
///
/// All times are on the timeline of the stream, in seconds.
pub trait StreamPackets {
    /// Returns the streams in it. The packets give the index of theirs.
    fn streams(&self) -> Vec<StreamSetup>;

    /// Returns the index of the stream with the video for the clip, or `None`
    /// if it has only sound.
    fn video(&self) -> Option<usize>;

    /// Goes to a packet at or before `early`, a keyframe if possible.
    ///
    /// If the stream is not kept from there any more, but still from `from`, it
    /// goes to the first packet that is kept.
    ///
    /// # Errors
    ///
    /// Returns the reason if the stream at `from` cannot be read any more.
    fn seek(&mut self, early: f64, from: f64) -> Result<(), String>;

    /// Returns the next packet, or `None` at the end of the stream.
    ///
    /// # Errors
    ///
    /// Returns the reason if a piece of the stream does not come.
    fn read(&mut self) -> Result<Option<Packet>, String>;
}

/// Opens a stream, until it's `Stopped`, or says why it can't.
type Open = dyn Fn(Stopped) -> Result<Box<dyn StreamPackets>, String> + Send + Sync;

/// Makes an empty file for the part of a stream.
type Room = dyn Fn() -> io::Result<File> + Send + Sync;

/// A stream that a clip can be saved from.
#[derive(Clone)]
pub struct ClipStream {
    room: Arc<Room>,
    open: Arc<Open>,
}

impl ClipStream {
    /// Creates a source from two functions.
    ///
    /// `room` makes an empty file, open to read and to write. The part that a
    /// clip needs is kept there until the clip is dropped. The clip does not
    /// delete the file, so give one that is already gone from its folder.
    ///
    /// `open` opens the stream. It gets another function, which returns `true`
    /// when it must stop, and so must the reads of what it returns. If it
    /// fails, it returns the reason as text.
    pub fn new(
        room: impl Fn() -> io::Result<File> + Send + Sync + 'static,
        open: impl Fn(Stopped) -> Result<Box<dyn StreamPackets>, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            room: Arc::new(room),
            open: Arc::new(open),
        }
    }
}

/// A part of a stream, kept in a file.
pub(super) struct Kept {
    file: Arc<File>,
    /// The time of the stream at which the file starts, in seconds.
    pub(super) zero: f64,
    /// The video of the file, if it has any.
    pub(super) video: Pick,
    /// How many tracks of the stream no file can hold with the others.
    pub(super) lost: usize,
}

impl Kept {
    /// The file as the source of a clip, and what opens it.
    pub(super) fn source(&self) -> (Source, Opener) {
        let file = Arc::clone(&self.file);
        let opener =
            Opener::new(move |_, _, stopped| open(&file, stopped).map_err(|err| err.to_string()));
        (Source::File(PathBuf::from(NAME)), opener)
    }
}

fn open(file: &Arc<File>, stopped: Stopped) -> Result<Opened, ffmpeg::Error> {
    let io = StreamIo::from_read_seek(At {
        file: Arc::clone(file),
        at: 0,
    })?;
    let input = format::input_from_stream_with_interrupt(io, None, None, move || stopped())?;
    Ok(input.into())
}

/// A place in a file that is read in several places at once.
struct At {
    file: Arc<File>,
    at: u64,
}

impl Read for At {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.file.read_at(buffer, self.at)?;
        self.at += read as u64;
        Ok(read)
    }
}

impl Seek for At {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let (from, by) = match to {
            SeekFrom::Start(at) => (at, 0),
            SeekFrom::Current(by) => (self.at, by),
            SeekFrom::End(by) => (self.file.metadata()?.len(), by),
        };
        self.at = (from.checked_add_signed(by))
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

/// The times that a clip needs of a stream, in seconds of its timeline. Its
/// sound and its subtitles can play earlier or later than they are stored.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Needed {
    /// Where to read from, if the stream still has that.
    early: f64,
    /// Where the clip starts and ends.
    from: f64,
    to: f64,
    /// Where the last packet is that plays in the clip.
    last: f64,
}

impl Needed {
    /// For what `request` asks for of `tracks`, whose position 0 is at `start`.
    fn of(request: &ClipRequest, start: f64, tracks: &[Track]) -> Self {
        let (from, to) = (start + request.from, start + request.to);
        let mut needed = Self {
            early: from - LAG,
            from,
            to,
            last: to,
        };
        for track in tracks {
            let (speed, delay, before) = match track.kind {
                Kind::Video => continue,
                Kind::Sound => (1.0, request.audio_delay, LAG),
                Kind::Subtitles => (
                    request.subtitle_speed,
                    request.subtitle_delay,
                    SUBTITLES_BEFORE,
                ),
            };
            let moved = Moved {
                time_base: 1.0,
                origin: start,
                speed,
                delay,
            };
            needed.early = needed.early.min(moved.stored(from) - before);
            needed.last = needed.last.max(moved.stored(to));
        }
        needed
    }

    /// Where to read to, if the stream has that. Copied video ends a little
    /// after the part, with frames that the last one needs, and the sound with
    /// it.
    fn late(&self) -> f64 {
        self.last + LAG
    }

    /// How much is read at `time`, from 0 to 1.
    fn done(&self, time: f64) -> f64 {
        ((time - self.early) / (self.late() - self.early)).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Video,
    Sound,
    Subtitles,
}

/// A stream of the source that can go in the file.
struct Track {
    setup: StreamSetup,
    kind: Kind,
}

impl Track {
    fn time_base(&self) -> f64 {
        self.setup.time_base.into()
    }
}

/// The video of `packets` first, and then all sound and subtitles.
fn tracks(packets: &dyn StreamPackets) -> Vec<Track> {
    let video = packets.video();
    let mut tracks: Vec<Track> = (packets.streams().into_iter())
        .filter_map(|setup| {
            let kind = match setup.parameters.medium() {
                _ if Some(setup.index) == video => Kind::Video,
                media::Type::Audio => Kind::Sound,
                _ if ffmpeg_safe::is_subtitles(&setup.parameters) => Kind::Subtitles,
                _ => return None,
            };
            Some(Track { setup, kind })
        })
        .collect();
    tracks.sort_by_key(|track| track.kind != Kind::Video);
    tracks
}

/// Reads what `request` needs of `stream` and keeps it, until `stop`. Tells
/// `progress` how much of it came, from 0 to 1.
pub(super) fn keep(
    stream: &ClipStream,
    request: &ClipRequest,
    stop: &Arc<AtomicBool>,
    progress: &mut dyn FnMut(f64),
) -> Result<Kept, Error> {
    let stopped = Arc::clone(stop);
    let mut packets = (stream.open)(Arc::new(move || stopping(&stopped))).map_err(Error::Source)?;
    let mut tracks = tracks(packets.as_ref());
    if !tracks.iter().any(|track| track.kind != Kind::Subtitles) {
        return Err(Error::Source("the stream has no video and no sound".into()));
    }
    let start = request.start.unwrap_or_default();
    let needed = Needed::of(request, start, &tracks);
    let mut coming = Coming::open(packets.as_mut(), &tracks, needed, stop)?;
    // Its first keyframe is the last packet that was read.
    if let (Some(first), Some(track)) = (coming.held.first(), tracks.first_mut()) {
        let mut new = NewTrack::from(track.setup.clone());
        complete(&mut new, first);
        track.setup.parameters = new.parameters;
    }
    let (format, held) = format_for(&tracks)?;
    let lost = held.iter().filter(|held| !**held).count();
    let new: Vec<NewTrack> = (tracks.iter().zip(&held))
        .filter(|(_, held)| **held)
        .map(|(track, _)| track.setup.clone().into())
        .collect();
    let file = Arc::new((stream.room)()?);
    let writer = Writer::new(format, Arc::clone(&file), &new, &About::default())?;
    let zero = coming.first - LEAD;
    let mut keeping = Keeping::new(writer, &tracks, &held, needed, zero);
    loop {
        let packet = match coming.next() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(why) if keeping.has_all_to(needed.last) => {
                log::info!("the stream isn't read past the end of the part: {why}");
                break;
            }
            Err(why) => return Err(why),
        };
        if stopping(stop) {
            return Err(Error::Source("saving the clip was stopped".into()));
        }
        keeping.take(packet)?;
        progress(needed.done(keeping.reached));
        // A track that ended before the part does has no packet to say so.
        if keeping.has_all_to(needed.late()) || keeping.reached > needed.late() + WAITS {
            break;
        }
    }
    keeping.finish()?;
    Ok(Kept {
        file,
        zero,
        video: match tracks[0].kind {
            Kind::Video => Pick::Best,
            _ => Pick::Off,
        },
        lost,
    })
}

/// The format that holds the video and the most other `tracks`, and which of
/// them it holds.
fn format_for(tracks: &[Track]) -> Result<(ClipFormat, Vec<bool>), Error> {
    let new: Vec<NewTrack> = (tracks.iter())
        .map(|track| track.setup.clone().into())
        .collect();
    (ClipFormat::ALL.into_iter())
        .map(|format| (format, new.iter().map(|new| format.holds(new)).collect()))
        .filter(|(_, held): &(_, Vec<bool>)| {
            // The video, or else any sound.
            match tracks[0].kind {
                Kind::Video => held[0],
                _ => (tracks.iter().zip(held)).any(|(it, held)| it.kind == Kind::Sound && *held),
            }
        })
        .min_by_key(|(_, held)| held.iter().filter(|held| !**held).count())
        .ok_or_else(|| Error::Mux("no file can hold this stream".into()))
}

/// The packets of a stream, from the first that is kept.
struct Coming<'a> {
    packets: &'a mut dyn StreamPackets,
    /// Those that were read to find the first, in reverse.
    held: Vec<Packet>,
    /// When the first packet of the leader shows, in seconds. The leader is the
    /// video, or else the sound that comes first.
    first: f64,
}

/// A packet that was read: its stream and its times.
type Seen = (usize, Option<i64>, Option<i64>);

impl<'a> Coming<'a> {
    /// Goes to the last keyframe of the video before what is `needed` of
    /// `tracks`, or else to the first one that the stream still has.
    fn open(
        packets: &'a mut dyn StreamPackets,
        tracks: &[Track],
        needed: Needed,
        stop: &Arc<AtomicBool>,
    ) -> Result<Self, Error> {
        let mut back = 0.0;
        let mut landed: Option<Seen> = None;
        let mut last = None;
        for _ in 0..=MAX_SEEKS_BACK {
            (packets.seek(needed.early - back, needed.from)).map_err(Error::Source)?;
            let Some((seen, held, shows)) = first(packets, tracks, needed, stop)? else {
                // None before the end of the part, so further back.
                last = None;
                back = further(back);
                continue;
            };
            // Further back lands at the same packet, so it is the first.
            let is_first = landed == Some(seen);
            landed = Some(seen);
            last = Some((held, shows));
            if shows <= needed.early + EPSILON || is_first {
                break;
            }
            back = further(back);
        }
        let (held, first) =
            last.ok_or_else(|| Error::Source("there is no keyframe in this part".into()))?;
        Ok(Self {
            packets,
            held,
            first,
        })
    }

    fn next(&mut self) -> Result<Option<Packet>, Error> {
        match self.held.pop() {
            Some(packet) => Ok(Some(packet)),
            None => self.packets.read().map_err(Error::Source),
        }
    }
}

fn further(back: f64) -> f64 {
    if back == 0.0 { SEEK_BACK } else { back * 2.0 }
}

/// Reads to the first keyframe of the leader of `tracks`: the first packet
/// that was read, the keyframe and what came before it in reverse, and when
/// the keyframe shows. None if there is no keyframe before the end of the part.
fn first(
    packets: &mut dyn StreamPackets,
    tracks: &[Track],
    needed: Needed,
    stop: &Arc<AtomicBool>,
) -> Result<Option<(Seen, Vec<Packet>, f64)>, Error> {
    let (mut seen, mut held) = (None, Vec::new());
    let has_video = tracks[0].kind == Kind::Video;
    while let Some(packet) = packets.read().map_err(Error::Source)? {
        if stopping(stop) {
            return Err(Error::Source("saving the clip was stopped".into()));
        }
        let seen = *seen.get_or_insert((packet.stream(), packet.dts(), packet.pts()));
        let Some(track) = (tracks.iter()).find(|track| track.setup.index == packet.stream()) else {
            continue;
        };
        let leads = track.kind == if has_video { Kind::Video } else { Kind::Sound };
        let time = |ts: Option<i64>| ts.map(|ts| ts as f64 * track.time_base());
        let shows = time(packet.pts().or(packet.dts()));
        let (true, Some(shows)) = (leads, shows) else {
            held.push(packet);
            continue;
        };
        if packet.is_key() {
            held.push(packet);
            held.reverse();
            return Ok(Some((seen, held, shows)));
        }
        if time(packet.dts()).unwrap_or(shows) >= needed.to {
            break;
        }
    }
    Ok(None)
}

/// The file as it is written.
struct Keeping {
    writer: Writer,
    /// Gives the video's packets the decode times that they lack.
    decode_times: Option<DecodeTimes>,
    outputs: Vec<Output>,
    needed: Needed,
    /// How far the stream was read, in seconds of its timeline.
    reached: f64,
}

/// A track that goes in the file.
struct Output {
    /// The index of its stream in the source.
    stream: usize,
    kind: Kind,
    time_base: f64,
    /// The start of the file, in ticks of the stream.
    zero: i64,
    /// The first time that a packet can show at, in ticks. Pictures before the
    /// first keyframe need others that are not here.
    first: i64,
    /// When its last packet is decoded, in seconds of the timeline of the
    /// stream.
    reached: f64,
}

impl Keeping {
    /// Writes those of `tracks` that are `held` with `writer`, into a file that
    /// starts at `zero`.
    fn new(writer: Writer, tracks: &[Track], held: &[bool], needed: Needed, zero: f64) -> Self {
        Self {
            writer,
            decode_times: (tracks.first())
                .filter(|track| track.kind == Kind::Video)
                .and_then(|track| DecodeTimes::of_setup(&track.setup)),
            outputs: (tracks.iter().zip(held))
                .filter(|(_, held)| **held)
                .map(|(track, _)| {
                    let ticks = |time: f64| (time / track.time_base()).round() as i64;
                    let first = match track.kind {
                        Kind::Video => zero + LEAD,
                        _ => zero,
                    };
                    Output {
                        stream: track.setup.index,
                        kind: track.kind,
                        time_base: track.time_base(),
                        zero: ticks(zero),
                        first: ticks(first),
                        reached: f64::NEG_INFINITY,
                    }
                })
                .collect(),
            needed,
            reached: zero,
        }
    }

    /// Whether the video and all sound were read to `time`. Subtitles can have
    /// no packets for a long time.
    fn has_all_to(&self, time: f64) -> bool {
        (self.outputs.iter())
            .filter(|output| output.kind != Kind::Subtitles)
            .all(|output| output.reached >= time)
    }

    fn take(&mut self, packet: Packet) -> Result<(), Error> {
        let ready = match &mut self.decode_times {
            Some(times) => times.pass(packet),
            None => vec![packet],
        };
        for packet in ready {
            self.write(packet)?;
        }
        Ok(())
    }

    fn write(&mut self, packet: Packet) -> Result<(), Error> {
        let found = (self.outputs.iter_mut().enumerate())
            .find(|(_, output)| output.stream == packet.stream());
        let Some((index, output)) = found else {
            return Ok(());
        };
        let (Some(shows), Some(at)) =
            (packet.pts().or(packet.dts()), packet.dts().or(packet.pts()))
        else {
            return Ok(());
        };
        if shows < output.first {
            return Ok(());
        }
        let seconds = |ts: i64| ts as f64 * output.time_base;
        if output.kind != Kind::Subtitles {
            let ends = seconds(shows.max(at) + packet.duration().max(0));
            self.reached = self.reached.max(ends);
            output.reached = output.reached.max(seconds(at));
        }
        self.writer.write(moved(packet, -output.zero), index)
    }

    /// Writes the end of the file, unless the stream stopped before the end of
    /// the part.
    fn finish(mut self) -> Result<(), Error> {
        let rest = (self.decode_times.as_mut()).map_or_else(Vec::new, DecodeTimes::rest);
        for packet in rest {
            self.write(packet)?;
        }
        if self.reached < self.needed.to - LAG {
            return Err(Error::Source(
                "the stream stopped before the end of this part".into(),
            ));
        }
        self.writer.finish()
    }
}

#[cfg(test)]
#[path = "tests/kept.rs"]
mod tests;
