//! Reading the source from where a job starts, turning each track's
//! packets into output packets and writing them through a muxer.

mod composed;
mod work;

use std::collections::BTreeMap;
use std::sync::Arc;
#[cfg(test)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use decoders::decoding::{Decoding, Job, Out as Decoded};
use ffmpeg::format::context::Input;
use ffmpeg::{Packet, ffi, frame};
use ffmpeg_next as ffmpeg;
use filters::Filtered;
#[cfg(test)]
use network::lock;

use super::{Broken, EPSILON, Keys, Mark, Media, Out, Start};
use crate::Error;
use crate::encode::{AudioEncoder, VideoEncoder};
use crate::media::{self, StreamKind};
use crate::mux::Muxer;
use crate::segments::{Domain, set_discard_all_but};
use crate::subtitles::SubtitleSource;
use work::{PACKETS_AHEAD, Stopped, VideoWork, Work, audio_work, video_work};

/// Reads that fail partway, for the tests: a source's location, and how
/// many packets the next job reading it gets before its reads fail as a
/// disk's or a network's might. Jobs after it read the source as it is.
#[cfg(test)]
pub(crate) static BREAKS: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());

struct Track {
    input: usize,
    output: usize,
    time_base: f64,
    /// Seconds its timestamps are moved later (negative: earlier).
    shift: f64,
    work: Work,
}

/// Reading a source and turning its packets into output packets, written
/// through a muxer.
pub(super) struct Pipeline {
    input: Input,
    pub(super) muxer: Muxer,
    tracks: Vec<Track>,
    lengths: Lengths,
    /// Each output stream's latest time, for packets that have none.
    times: Vec<f64>,
    /// Seconds subtitles drawn in show after their times, and what their
    /// times are multiplied by first.
    subtitles: (f64, f64),
    /// The latest time a packet read decodes at, in seconds: as packets
    /// are interleaved by it, every subtitle due before it is read.
    read_to: f64,
    /// Packets read before reads fail, from `BREAKS`.
    #[cfg(test)]
    reads_left: Option<usize>,
}

/// Each output stream's latest packet, held until the next one says how
/// long it lasts, when it doesn't say itself: an MP4 fragment's last
/// sample needs it, or the next fragment starts early.
struct Lengths {
    held: Vec<Option<Out>>,
    /// Each stream's last length known, for its very last packet.
    last: Vec<i64>,
}

impl Lengths {
    fn new(streams: usize) -> Self {
        Self {
            held: (0..streams).map(|_| None).collect(),
            last: vec![0; streams],
        }
    }

    /// Hold `out`, and pass on its stream's previous packet.
    fn pass(&mut self, out: Out) -> Option<Out> {
        let output = out.output;
        let previous = self.held[output].replace(out).map(|mut previous| {
            let next = self.held[output].as_ref().expect("just held");
            if previous.packet.duration() <= 0
                && let (Some(this), Some(next)) = (
                    previous.packet.dts().or(previous.packet.pts()),
                    next.packet.dts().or(next.packet.pts()),
                )
                && next > this
            {
                previous.packet.set_duration(next - this);
            }
            previous
        })?;
        if previous.packet.duration() > 0 {
            self.last[output] = previous.packet.duration();
        }
        Some(previous)
    }

    /// The packets still held, at the end, each as long as its stream's
    /// last one when it doesn't say.
    fn rest(&mut self) -> Vec<Out> {
        let last = &self.last;
        self.held
            .iter_mut()
            .enumerate()
            .filter_map(|(output, held)| {
                let mut out = held.take()?;
                if out.packet.duration() <= 0 {
                    out.packet.set_duration(last[output]);
                }
                Some(out)
            })
            .collect()
    }
}

impl Pipeline {
    /// Open the source, seek to `start`, set up each track and write the
    /// output's header.
    pub(super) fn open(
        media: &Media,
        start: Start,
        keys: Keys,
        domain: Domain,
        stop: Arc<AtomicBool>,
    ) -> Result<Self, Error> {
        let mut input = media::open(&media.source, stop)?;
        let video = media.plan.video_stream();
        let audio = media.plan.audio_stream();
        // Dolby Vision's enhancement layer, where it's composed and has a
        // track of its own.
        let layer = media.plan.composes().then(|| {
            media
                .info
                .streams
                .iter()
                .find_map(|stream| match &stream.kind {
                    StreamKind::Video(video) if video.layer_only => Some(stream.index),
                    _ => None,
                })
        });
        let keep: Vec<usize> = video
            .into_iter()
            .chain(layer.flatten())
            .chain(audio)
            .chain(
                media
                    .plan
                    .subtitles
                    .as_ref()
                    .and_then(SubtitleSource::track),
            )
            .collect();
        set_discard_all_but(&mut input, &keep, false);
        // Sound sent later is read from earlier on.
        let delay = media.plan.audio_delay;
        seek(&mut input, &start, video, delay.max(0.0))?;

        let (from_key, from_time) = match start {
            Start::Beginning => (None, f64::NEG_INFINITY),
            Start::Key { key, time } => (Some(Mark::Key(key)), time),
            Start::Cut { key, time } => (Some(Mark::Cut(key)), time),
            Start::Time(time) => (None, time),
        };
        let mut tracks = Vec::new();
        let mut outputs = Vec::new();
        if let Some(plan) = &media.plan.video {
            let (stream_index, time_base, work, out) =
                video_work(media, &input, plan, from_key, from_time, keys, domain)?;
            tracks.push(Track {
                input: stream_index,
                output: outputs.len(),
                time_base: f64::from(time_base),
                shift: 0.0,
                work,
            });
            outputs.push(out);
        }
        if let Some(plan) = &media.plan.audio {
            // Sound sent earlier starts no sooner than the media.
            let from = if delay < 0.0 {
                from_time.max(media.info.start)
            } else {
                from_time
            };
            let (stream_index, time_base, work, out) = audio_work(media, &input, plan, from)?;
            tracks.push(Track {
                input: stream_index,
                output: outputs.len(),
                time_base: f64::from(time_base),
                shift: delay,
                work,
            });
            outputs.push(out);
        }
        let mut muxer = Muxer::new(media.plan.format(), &outputs)?;
        muxer.write_header()?;
        let count = outputs.len();
        Ok(Self {
            input,
            muxer,
            tracks,
            lengths: Lengths::new(count),
            times: vec![0.0; count],
            subtitles: (media.subtitle_delay, media.subtitle_speed),
            read_to: f64::NEG_INFINITY,
            #[cfg(test)]
            reads_left: {
                let location = media.source.location();
                let mut breaks = lock(&BREAKS);
                let at = breaks.iter().position(|(source, _)| *source == location);
                at.map(|at| breaks.remove(at).1)
            },
        })
    }

    /// Read the next packet and turn it into output packets; false at the
    /// end of the source, or where reading it fails if `broken` says so.
    pub(super) fn step(&mut self, outs: &mut Vec<Out>, broken: Broken) -> Result<bool, Error> {
        let mut packet = Packet::empty();
        let read = packet.read(&mut self.input);
        #[cfg(test)]
        let read = match &mut self.reads_left {
            Some(0) => Err(ffmpeg::Error::Other {
                errno: ffmpeg::util::error::EIO,
            }),
            Some(left) => {
                *left -= 1;
                read
            }
            None => read,
        };
        match read {
            Ok(()) => {}
            Err(ffmpeg::Error::Eof) => {
                self.flush(outs)?;
                return Ok(false);
            }
            Err(ffmpeg::Error::Exit) => return Err(Error::Source("stopped".into())),
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                thread::sleep(Duration::from_millis(10));
                return Ok(true);
            }
            Err(err) => match broken {
                Broken::Ends => {
                    // As FFmpeg's own tools do: what was read plays, to here.
                    log::warn!("reading the media stopped: {err}");
                    self.flush(outs)?;
                    return Ok(false);
                }
                Broken::Fails => {
                    return Err(Error::Source(format!("reading the media failed: {err}")));
                }
            },
        }
        let index = packet.stream();
        if let Some(stream) = self.input.stream(index)
            && let Some(time) = packet.dts().or(packet.pts())
        {
            let time = time as f64 * f64::from(stream.time_base());
            self.read_to = self.read_to.max(time);
        }
        for track in &mut self.tracks {
            let Work::Video(video) = &mut track.work else {
                continue;
            };
            if let Some(overlay) = &mut video.overlay
                && overlay.stream() == Some(index)
            {
                overlay.take(&packet);
            }
            if let Some(composed) = &mut video.composed {
                composed.read(&packet, index, track.input);
            }
        }
        if let Some(track) = self.tracks.iter().position(|track| track.input == index) {
            self.process(track, Some(packet), outs)?;
        }
        Ok(true)
    }

    /// Everything still in the decoders, encoders and held back.
    fn flush(&mut self, outs: &mut Vec<Out>) -> Result<(), Error> {
        for track in 0..self.tracks.len() {
            self.process(track, None, outs)?;
        }
        outs.extend(self.lengths.rest());
        Ok(())
    }

    /// Turn a packet of a track (or, with `None`, the end of it) into
    /// output packets.
    fn process(
        &mut self,
        track: usize,
        packet: Option<Packet>,
        outs: &mut Vec<Out>,
    ) -> Result<(), Error> {
        let mut made = Vec::new();
        let Track {
            output,
            time_base,
            shift,
            work,
            ..
        } = &mut self.tracks[track];
        let (output, time_base, shift) = (*output, *time_base, *shift);
        let subtitles = (self.subtitles, self.read_to);
        match work {
            Work::CopyVideo {
                started,
                from,
                domain,
            } => made.extend(copy_video(packet, started, *from, *domain, time_base)),
            Work::CopyAudio { started, from } => {
                made.extend(copy_audio(packet, started, *from, time_base, shift));
            }
            Work::Video(video) => {
                reencode_video(video, packet, time_base, subtitles, &mut made)?;
            }
            Work::Audio {
                decoder,
                encoder,
                from,
            } => {
                let end = packet.is_none();
                send(decoder, packet.as_ref(), "sound");
                let mut decoded = frame::Audio::empty();
                while decoder.receive_frame(&mut decoded).is_ok() {
                    let Some(ts) = decoded.timestamp().or(decoded.pts()) else {
                        continue;
                    };
                    encoder.send(&mut decoded, ts as f64 * time_base + shift, *from)?;
                    drain_audio(encoder, &mut made);
                }
                if end {
                    encoder.send_eof()?;
                    drain_audio(encoder, &mut made);
                }
            }
        }
        for (time, key, mark, packet) in made {
            let time = time.unwrap_or(self.times[output]);
            self.times[output] = time;
            let out = Out {
                packet,
                output,
                time,
                key,
                mark,
            };
            outs.extend(self.lengths.pass(out));
        }
        Ok(())
    }

    pub(super) fn write(&mut self, out: Out) -> Result<(), Error> {
        self.muxer.write(out.packet, out.output)
    }
}

/// An output packet a track made: when it shows, in seconds, whether it
/// is a keyframe, its mark (see `Out`) and the packet.
type Made = (Option<f64>, bool, Option<i64>, Packet);

/// Decode a packet of `video`'s track (or, with `None`, the end of it),
/// its time in `time_base`, filter the frames as it asks, and encode each
/// from where it's re-encoded from again into `made`: adjusted and fitted,
/// its subtitles drawn in at their times multiplied by `speed`, then
/// `delay` late, a keyframe where it's the first or one is due, each
/// frame's pts after the last's.
fn reencode_video(
    video: &mut VideoWork,
    packet: Option<Packet>,
    time_base: f64,
    ((delay, speed), read_to): ((f64, f64), f64),
    made: &mut Vec<Made>,
) -> Result<(), Error> {
    let VideoWork {
        decoding,
        stopped,
        filter,
        by_field,
        encoder,
        keys,
        from,
        first,
        last,
        overlay,
        held,
        text,
        adjustments,
        fitted,
        composed,
        kept,
        sent,
    } = video;
    let end = packet.is_none();
    if let Some(sent) = sent
        && let Some(packet) = &packet
        && let (Some(pts), Some(dts)) = (packet.pts(), packet.dts())
    {
        sent.insert(pts, dts);
    }
    // Each frame to encode, and when it shows in ticks of `time_base`.
    let mut frames = Vec::new();
    let mut decoded = decoded(decoding, stopped, packet)?;
    if let Some(composed) = composed {
        decoded = composed.compose(decoded, end, *from);
    }
    for decoded in decoded {
        let Some(ts) = decoded.timestamp().or(decoded.pts()) else {
            continue;
        };
        match filter {
            // Frames before `from` too, a field made from those either side.
            Some(filter) => frames.extend(filtered(filter.push(&decoded, ts as f64))),
            None => frames.push((decoded, ts as f64)),
        }
    }
    if end && let Some(filter) = filter {
        frames.extend(filtered(filter.finish()));
    }
    // The source's own bitmap subtitles are taken as it's read, after the
    // frames they show on where those decoded at once.
    if overlay
        .as_ref()
        .is_some_and(|overlay| overlay.stream().is_some())
    {
        held.extend(frames);
        let cues: Vec<f64> = (held.iter())
            .map(|(_, at)| (at * time_base - delay) / speed)
            .collect();
        let ready = if end {
            cues.len()
        } else {
            drawable(&cues, read_to)
        };
        frames = held.drain(..ready).collect();
    }
    // A field's time is half a tick of the stream's, a tick of the encoder's.
    let ticks = if *by_field { 2.0 } else { 1.0 };
    for (frame, at) in frames {
        let time = at * time_base;
        // Where it's cut by: when its packet is decoded, where a copy of
        // it is cut so; else when it shows.
        let cut_by = (sent.as_mut())
            .and_then(|sent| decoded_at(sent, at))
            .map_or(time, |dts| dts as f64 * time_base);
        if cut_by < *from - EPSILON || kept.as_mut().is_some_and(|kept| !kept.keeps(time)) {
            continue;
        }
        let due = keys.due(cut_by);
        let ts = (at * ticks).round() as i64;
        let pts = match *last {
            Some(last) if ts <= last => last + 1,
            _ => ts,
        };
        *last = Some(pts);
        let frame = encoder.prepare(frame, adjustments.as_ref(), *fitted)?;
        // Where the subtitles are on their own timeline.
        let cue_time = (time - delay) / speed;
        if let Some(overlay) = overlay {
            overlay.draw(encoder.layer(), cue_time);
        }
        if let Some(text) = text {
            text.draw(encoder.layer(), cue_time);
        }
        encoder.encode(frame, pts, *first || due)?;
        *first = false;
        drain_video(encoder, made);
    }
    if end {
        encoder.send_eof()?;
        drain_video(encoder, made);
    }
    Ok(())
}

/// The frames `decoding` decoded by the time it's given `packet`, waiting
/// only while it has `PACKETS_AHEAD` waiting; or, with `None`, all the
/// rest, once it decoded them. An error says why it stopped, where it did.
fn decoded(
    decoding: &Decoding,
    stopped: &Stopped,
    packet: Option<Packet>,
) -> Result<Vec<frame::Video>, Error> {
    let mut frames = Vec::new();
    let mut keep = |out| {
        if let Decoded::Frame(frame) = out {
            frames.push(frame);
        }
    };
    let Some(packet) = packet else {
        if !decoding.give(Job::End) {
            return Err(stopped.error());
        }
        loop {
            match decoding.next_out() {
                Some(Decoded::Ended) => return Ok(frames),
                Some(out) => keep(out),
                None => return Err(stopped.error()),
            }
        }
    };
    let left_out = false;
    if !decoding.give(Job::Packet { packet, left_out }) {
        return Err(stopped.error());
    }
    while decoding.waiting() >= PACKETS_AHEAD {
        match decoding.next_out() {
            Some(out) => keep(out),
            None if decoding.gone() => return Err(stopped.error()),
            None => break,
        }
    }
    while let Some(out) = decoding.take() {
        keep(out);
    }
    Ok(frames)
}

/// Frames held for their subtitles at most: those past it are drawn with
/// the subtitles taken by then.
const HELD_MAX: usize = 16;

/// How many frames held, first to last, are drawn with the source read to
/// `read_to`, given their `cues`, their times on the subtitles' timeline:
/// each before it, whose subtitles are all read, and the oldest past
/// `HELD_MAX`.
fn drawable(cues: &[f64], read_to: f64) -> usize {
    let read = (cues.iter())
        .position(|cue| *cue >= read_to)
        .unwrap_or(cues.len());
    read.max(cues.len().saturating_sub(HELD_MAX))
}

/// The frames `made` by a filter, each with when it shows.
fn filtered(made: Vec<Filtered>) -> impl Iterator<Item = (frame::Video, f64)> {
    made.into_iter()
        .map(|filtered| (filtered.frame, filtered.time))
}

/// When the packet of the frame that shows at `at` is decoded, as `sent`
/// has it, in the stream's ticks: that of the last frame shown by then,
/// as a field shows after its frame does. Those of frames before it,
/// which never came out, are let go of.
fn decoded_at(sent: &mut BTreeMap<i64, i64>, at: f64) -> Option<i64> {
    let (&shown, &dts) = sent.range(..=at.floor() as i64).next_back()?;
    *sent = sent.split_off(&shown);
    Some(dts)
}

/// A copied video packet to pass on, from a keyframe on: the one at `from`,
/// in `domain`, or the first; or from the frame at `from` where it's cut
/// there.
fn copy_video(
    packet: Option<Packet>,
    started: &mut bool,
    from: Option<Mark>,
    domain: Domain,
    time_base: f64,
) -> Option<Made> {
    let packet = packet?;
    let in_domain = match domain {
        Domain::Dts => packet.dts().or(packet.pts()),
        Domain::Pts => packet.pts().or(packet.dts()),
    };
    if !*started {
        let reached = |from: i64| in_domain.is_some_and(|ts| ts >= from);
        // From a keyframe, the one asked for or the first, or the frame.
        let start = match from {
            None => packet.is_key(),
            Some(Mark::Key(from)) => packet.is_key() && reached(from),
            Some(Mark::Cut(from)) => reached(from),
        };
        if !start {
            return None;
        }
        *started = true;
    }
    let key = packet.is_key();
    Some((
        packet
            .pts()
            .or(packet.dts())
            .map(|ts| ts as f64 * time_base),
        key,
        in_domain.filter(|_| key),
        packet,
    ))
}

/// A copied sound packet to pass on, `shift` seconds later, from `from`
/// seconds on.
fn copy_audio(
    packet: Option<Packet>,
    started: &mut bool,
    from: f64,
    time_base: f64,
    shift: f64,
) -> Option<Made> {
    let mut packet = packet?;
    let time = packet
        .pts()
        .or(packet.dts())
        .map(|ts| ts as f64 * time_base + shift);
    if !*started {
        if time.is_none_or(|time| time < from - EPSILON) {
            return None;
        }
        *started = true;
    }
    let by = (shift / time_base).round() as i64;
    if by != 0 {
        packet.set_pts(packet.pts().map(|ts| ts + by));
        packet.set_dts(packet.dts().map(|ts| ts + by));
    }
    Some((time, packet.is_key(), None, packet))
}

/// Give a decoder the next packet of its `what` track, or with `None`,
/// tell it the track has ended.
fn send(decoder: &mut ffmpeg::decoder::Opened, packet: Option<&Packet>, what: &str) {
    match packet {
        Some(packet) => {
            if let Err(err) = decoder.send_packet(packet) {
                log::debug!("a {what} packet didn't decode: {err}");
            }
        }
        None => {
            let _ = decoder.send_eof();
        }
    }
}

fn drain_video(encoder: &mut VideoEncoder, made: &mut Vec<Made>) {
    let time_base = f64::from(encoder.time_base());
    let mut packet = Packet::empty();
    while encoder.receive(&mut packet) {
        made.push((
            packet.pts().map(|pts| pts as f64 * time_base),
            packet.is_key(),
            None,
            std::mem::replace(&mut packet, Packet::empty()),
        ));
    }
}

fn drain_audio(encoder: &mut AudioEncoder, made: &mut Vec<Made>) {
    let time_base = f64::from(encoder.time_base());
    let mut packet = Packet::empty();
    while encoder.receive(&mut packet) {
        made.push((
            packet.pts().map(|pts| pts as f64 * time_base),
            true,
            None,
            std::mem::replace(&mut packet, Packet::empty()),
        ));
    }
}

/// How far before its target a seek goes again, at first, where the
/// picture's keyframe after where it landed is past the target, in
/// seconds: twice as far each time after.
const SEEK_BACK: f64 = 1.0;
/// The most times a seek goes further back: some 4 minutes back in all.
const MOST_SEEKS_BACK: u32 = 8;
/// Packets read after a seek to find the picture's first keyframe, at most.
const PEEK_PACKETS: usize = 512;

/// Seek `input` to where `start` says, `early` seconds before it: from a
/// time, to where the picture has a keyframe by then (`keyframe_by`).
fn seek(input: &mut Input, start: &Start, video: Option<usize>, early: f64) -> Result<(), Error> {
    let at = |time: f64| (time * f64::from(ffi::AV_TIME_BASE)).round() as i64;
    let (stream, ts) = match *start {
        Start::Beginning => return Ok(()),
        // Before the keyframe, which copied video waits for.
        Start::Key { time, .. } | Start::Cut { time, .. } if early > 0.0 => (-1, at(time - early)),
        Start::Key { key, .. } | Start::Cut { key, .. } => {
            (video.map_or(-1, |video| video as i32), key)
        }
        Start::Time(time) => {
            let ts = at(time - early);
            return match video {
                Some(video) => keyframe_by(input, ts, video),
                None => seek_to(input, -1, ts),
            };
        }
    };
    seek_to(input, stream, ts)
}

/// Seek `input` by `stream`, or the one FFmpeg picks for -1, to where it
/// has a keyframe at or before `ts`, in its time base, or `AV_TIME_BASE`
/// units.
fn seek_to(input: &mut Input, stream: i32, ts: i64) -> Result<(), Error> {
    // SAFETY: the context is open; seeking to the keyframe at or before
    // `ts`.
    let result =
        unsafe { ffi::avformat_seek_file(input.as_mut_ptr(), stream, i64::MIN, ts, ts, 0) };
    if result < 0 {
        return Err(Error::Source(format!(
            "can't seek in the media: {}",
            ffmpeg::Error::from(result)
        )));
    }
    Ok(())
}

/// Seek `input` to where its `video` stream has a keyframe at or before
/// `ts`, in `AV_TIME_BASE` units, to decode or copy the picture from.
/// FFmpeg seeks some files, as MPEG-TS, by their packets' times alone,
/// landing on one before the target that needn't be a keyframe; the first
/// after it can be past the target, or, near the end, there's none. Then
/// it seeks further back, by `SEEK_BACK` and twice as far each time
/// after, until the keyframe read isn't past the target, and then where
/// that seek went, again; or, going back landing where it did, at the
/// start, or only so far, where it first went.
fn keyframe_by(input: &mut Input, ts: i64, video: usize) -> Result<(), Error> {
    let time_base = input
        .stream(video)
        .map(|stream| f64::from(stream.time_base()))
        .unwrap_or_default();
    let target = ts as f64 / f64::from(ffi::AV_TIME_BASE);
    let mut back = 0.0;
    let mut landed = None;
    for _ in 0..=MOST_SEEKS_BACK {
        let earlier = ts.saturating_sub((back * f64::from(ffi::AV_TIME_BASE)) as i64);
        seek_to(input, -1, earlier)?;
        let (first, read) = first_keyframe(input, video);
        match read {
            Read::Key { pts } if pts as f64 * time_base <= target + EPSILON => {
                // Where it landed again, as each format seeks by times of
                // its own: MPEG-TS by decoding times, MP4 by others.
                return seek_to(input, -1, earlier);
            }
            Read::Unknown => break,
            Read::Key { .. } | Read::End => {}
        }
        if first == landed {
            break;
        }
        landed = first;
        back = if back == 0.0 { SEEK_BACK } else { back * 2.0 };
    }
    seek_to(input, -1, ts)
}

/// A packet read: its stream and its decoding and presentation times.
type Seen = (usize, Option<i64>, Option<i64>);

/// What reading for the picture's first keyframe found.
enum Read {
    /// It, when it shows, in its stream's time base.
    Key { pts: i64 },
    /// The picture's packets, but none before the end.
    End,
    /// Nothing of the picture, or none of its first `PEEK_PACKETS` packets
    /// a keyframe.
    Unknown,
}

/// Read `input` to the first keyframe of its `video` stream: the first
/// packet read, its stream and times, and what was found.
fn first_keyframe(input: &mut Input, video: usize) -> (Option<Seen>, Read) {
    let mut first = None;
    let (mut read, mut pictured) = (0, false);
    for (stream, packet) in input.packets().take(PEEK_PACKETS) {
        read += 1;
        first = first.or(Some((stream.index(), packet.dts(), packet.pts())));
        if stream.index() != video {
            continue;
        }
        pictured = true;
        if packet.is_key()
            && let Some(pts) = packet.pts().or(packet.dts())
        {
            return (first, Read::Key { pts });
        }
    }
    // Fewer read than it would, it's read to the end.
    let ended = read < PEEK_PACKETS;
    (
        first,
        if pictured && ended {
            Read::End
        } else {
            Read::Unknown
        },
    )
}

/// Read the source to its end, handing each output packet to `each`, which
/// writes it or holds it for later, and says whether to go on. False if it
/// stopped before the end, for `stop` or as `each` said.
pub(super) fn read_through(
    pipeline: &mut Pipeline,
    stop: &AtomicBool,
    broken: Broken,
    each: &mut dyn FnMut(&mut Pipeline, Out) -> Result<bool, Error>,
) -> Result<bool, Error> {
    let mut outs = Vec::new();
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let more = pipeline.step(&mut outs, broken)?;
        for out in outs.drain(..) {
            if !each(pipeline, out)? {
                return Ok(false);
            }
        }
        if !more {
            return Ok(true);
        }
    }
}

#[cfg(test)]
#[path = "tests/pipeline.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/pipeline_samples.rs"]
mod samples;
