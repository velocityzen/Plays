//! The demux thread, and the packet queues between it and the decode thread.
//!
//! The demux thread reads packets ahead into the queues and carries out seeks.

use std::collections::VecDeque;
use std::mem;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use ffmpeg::format::context::Input;
use ffmpeg::{Packet, Rational, Rescale};
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex, MutexGuard};

use super::hooks::{Count, Counting as _, Hooks as _, changed};
use super::{AV_TIME_BASE, Seek, SeekMode, Shared};
use crate::tracks::TrackKind;

/// How long the packets of subtitles are kept from before the next packet to
/// decode, so a track picked shows what's on now without a seek, and at most
/// how many of each track.
const SPARE_SUBTITLE_SECONDS: f64 = 10.0;
const SPARE_SUBTITLE_PACKETS: usize = 128;
/// How far the demux thread reads ahead of the decoders.
pub(super) const FILE_READ_AHEAD: ReadAhead = ReadAhead {
    seconds: 1.0,
    bytes: 16 * 1024 * 1024,
};
pub(super) const STREAM_READ_AHEAD: ReadAhead = ReadAhead {
    seconds: 15.0,
    bytes: 48 * 1024 * 1024,
};
/// Hard caps on queued packets, reached only when one stream starves while
/// another one is far ahead (badly interleaved files).
const MAX_QUEUED_PACKETS: usize = 8192;
const MAX_QUEUED_BYTES: usize = 64 * 1024 * 1024;
/// The most bytes queued while the sound, moved from its picture, starves
/// with the other stream that much ahead of it: six seconds of 4K ProRes
/// 422 HQ, the furthest the sound can be moved and a second more, fit.
const MAX_DELAYED_BYTES: usize = 1024 * 1024 * 1024;
/// How far before where its file says a stream ends its last packet may
/// end, in seconds, for its packets to be taken as all read.
const ENDS_WITHIN: f64 = 0.001;
/// How far a skip's target can be from the keyframe before it and still be
/// landed on exactly; further, it lands on the nearest keyframe its way
/// instead of decoding everything in between, in seconds.
pub(crate) const EXACT_SKIP: f64 = 1.0;
/// Packets read after a seek to find the video's first, at most.
const PEEK_PACKETS: usize = 512;
/// How far before its target a seek goes again, at first, where the
/// picture's keyframe after where it landed is past the target, in
/// seconds: twice as far each time after.
const SEEK_BACK: f64 = 1.0;
/// The most times a seek goes further back: some 4 minutes back in all.
const MAX_SEEKS_BACK: u32 = 8;
/// How far past a seek's target a keyframe can be and still be at it,
/// for times rounded on the way, in seconds.
const AT_TARGET: f64 = 0.001;
/// How long a network read that has nothing yet waits to try again.
pub(super) const READ_AGAIN_WAIT: Duration = Duration::from_millis(4);
/// The most reads in a row that find what can't be read, as a damaged
/// part of a file, read past before it's taken as the end, as players do.
pub(crate) const MAX_DAMAGED: u32 = 32;

pub(super) fn packet_time(packet: &Packet, time_base: f64) -> Option<f64> {
    packet
        .pts()
        .or(packet.dts())
        .map(|ts| ts as f64 * time_base)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct ReadAhead {
    seconds: f64,
    bytes: usize,
}

/// Packets read ahead for one stream.
pub(super) struct PacketQueue {
    index: usize,
    time_base: f64,
    /// Another stream whose packets come in this one's, in its time base:
    /// Dolby Vision's enhancement layer, with the video's.
    layer: Option<Layer>,
    packets: VecDeque<Packet>,
    /// Where its stream ends, in seconds, when the file says.
    end: Option<f64>,
    /// A packet as late as `end` is read: no more are to come, till a seek.
    ended: bool,
}

#[derive(Clone, Copy)]
struct Layer {
    index: usize,
    /// Its time base, and the queue's.
    from: Rational,
    to: Rational,
}

impl PacketQueue {
    pub(super) fn new(index: usize, time_base: f64) -> Self {
        Self {
            index,
            time_base,
            layer: None,
            packets: VecDeque::new(),
            end: None,
            ended: false,
        }
    }

    /// Its stream ends at `end`, in seconds, as its file says.
    pub(super) fn ending_at(mut self, end: Option<f64>) -> Self {
        self.end = end;
        self
    }

    /// Queue the packets of stream `index`, whose time base is `from`, with
    /// these, in this stream's time base, `to`.
    pub(super) fn with_layer(mut self, index: usize, from: Rational, to: Rational) -> Self {
        self.layer = Some(Layer { index, from, to });
        self
    }

    /// Whether the packets of stream `index` go here, and the layer it is
    /// if they're another stream's.
    fn takes(&self, index: usize) -> Option<Option<Layer>> {
        if self.index == index {
            Some(None)
        } else {
            self.layer.filter(|layer| layer.index == index).map(Some)
        }
    }

    /// When the next packet starts, in seconds.
    fn front_time(&self) -> Option<f64> {
        let packet = self.packets.front()?;
        Some(packet.dts().or(packet.pts())? as f64 * self.time_base)
    }

    /// Forget the packets over before `time`, and the oldest past `max`.
    fn keep_from(&mut self, time: f64, max: usize) {
        while let Some(packet) = self.packets.front() {
            let end = packet.pts().or(packet.dts()).map(|start| {
                start.saturating_add(packet.duration().max(0)) as f64 * self.time_base
            });
            if self.packets.len() > max || end.is_some_and(|end| end < time) {
                self.packets.pop_front();
            } else {
                break;
            }
        }
    }

    /// Seconds between the first and the last queued packet.
    fn span(&self) -> f64 {
        let time = |p: &Packet| p.dts().or(p.pts());
        match (
            self.packets.front().and_then(time),
            self.packets.back().and_then(time),
        ) {
            (Some(first), Some(last)) => last.saturating_sub(first).max(0) as f64 * self.time_base,
            // No timestamps: guess from the count.
            _ => self.packets.len() as f64 / 50.0,
        }
    }
}

/// A file's cover, the first packet of a stream of its own.
pub(super) enum Cover {
    /// It's yet to be read.
    Awaited,
    Read(Packet),
    /// The decode thread took it.
    Taken,
}

/// How the demux thread's reading goes.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum Reading {
    #[default]
    On,
    /// It came to the file's end: there's no more to read till a seek or a
    /// rewind.
    AtEnd,
    /// For good, as its decode thread ended.
    Stopped,
}

pub(super) struct Packets {
    pub(super) video: Option<PacketQueue>,
    pub(super) audio: Option<PacketQueue>,
    /// Decoded as soon as they are read, so they don't count towards
    /// read-ahead.
    pub(super) subtitle: Option<PacketQueue>,
    /// The latest packets of each subtitle stream, kept for when it's
    /// picked: the one playing's too, as it can be picked again once
    /// `subtitle`'s are decoded.
    pub(super) spare: Vec<PacketQueue>,
    /// The stream of its cover, where it has one, and the cover.
    pub(super) cover: Option<(usize, Cover)>,
    pub(super) bytes: usize,
    /// The seek generation the queued packets belong to.
    pub(super) serial: u64,
    pub(super) reading: Reading,
    /// A seek for the demux thread.
    pub(super) seek: Option<Seek>,
    /// For the demux thread: back to the picture's keyframe before this
    /// target, in `AV_TIME_BASE` units, for its packets alone
    /// (`Demuxer::rewind`).
    pub(super) rewind: Option<i64>,
    /// Where each stream has been read to since the last seek, by its
    /// latest packet's time in its own time base: `(index, time)`.
    pub(super) read_to: Vec<(usize, i64)>,
    /// After a rewind, the other streams, and where to their packets read
    /// already are passed over as they're read again.
    pub(super) passing: Vec<(usize, i64)>,
    /// The last seek was a scrub's: its sound, dropped as it's read, isn't
    /// read ahead for.
    pub(super) scrubbing: bool,
    /// Where the last seek landed, once it has, when that isn't where it
    /// was asked to: the keyframe's time on the file's timeline. Taken by
    /// the decode thread.
    pub(super) landed: Option<Option<f64>>,
    /// Whether the demux thread waits for something to do, for tests.
    pub(super) waiting: Count,
}

impl Packets {
    /// No queues, as of seek `serial`.
    pub(super) fn new(serial: u64) -> Self {
        Self {
            video: None,
            audio: None,
            subtitle: None,
            spare: Vec::new(),
            cover: None,
            bytes: 0,
            serial,
            reading: Reading::On,
            seek: None,
            rewind: None,
            read_to: Vec::new(),
            passing: Vec::new(),
            scrubbing: false,
            landed: None,
            waiting: Count::default(),
        }
    }

    fn queue(&mut self, kind: TrackKind) -> &mut Option<PacketQueue> {
        match kind {
            TrackKind::Video => &mut self.video,
            TrackKind::Audio => &mut self.audio,
            TrackKind::Subtitle => &mut self.subtitle,
        }
    }

    fn queues(&self) -> impl Iterator<Item = &PacketQueue> {
        self.video.iter().chain(self.audio.iter())
    }

    /// The queues read ahead for: both, but the sound while scrubbing, as
    /// it's dropped as it comes, and so always short.
    fn read_for(&self) -> impl Iterator<Item = &PacketQueue> {
        let sound = self.audio.iter().filter(|_| !self.scrubbing);
        self.video.iter().chain(sound)
    }

    /// Whether to read on, the sound moved `delay` seconds from its
    /// picture: while a stream starves, the other is read as far ahead of
    /// it as that, and as far again as `limits` say, within
    /// `MAX_DELAYED_BYTES`. A stream read to its end starves for nothing;
    /// once all are, the file's read on to its end, which their decoders
    /// wait for to give their last frames.
    fn wants_more(&self, limits: ReadAhead, delay: f64) -> bool {
        let count: usize = self.queues().map(|q| q.packets.len()).sum();
        if self.reading == Reading::AtEnd || count >= MAX_QUEUED_PACKETS {
            return false;
        }
        let playing = || self.read_for().filter(|q| !q.ended);
        let all_ended = self.read_for().next().is_some() && playing().next().is_none();
        let starving = all_ended || playing().any(|q| q.packets.is_empty());
        let short = playing().any(|q| q.span() < limits.seconds);
        let reach = if delay.abs() > 0.0 {
            delay.abs() + limits.seconds
        } else {
            0.0
        };
        let ahead = self.read_for().map(PacketQueue::span).fold(0.0, f64::max);
        let delayed = ahead < reach && self.bytes < MAX_DELAYED_BYTES;
        (starving && (self.bytes < MAX_QUEUED_BYTES || delayed))
            || (short && self.bytes < limits.bytes)
    }

    /// Seconds that can be played from queued packets alone.
    fn read_ahead(&self) -> f64 {
        if self.reading == Reading::AtEnd {
            return f64::INFINITY;
        }
        self.queues()
            .map(PacketQueue::span)
            .fold(f64::INFINITY, f64::min)
    }

    /// Queue `packet`; whether the decode thread may be waiting for it,
    /// its queue having been empty.
    fn push(&mut self, mut packet: Packet) -> bool {
        let index = packet.stream();
        if !self.read_again(index, packet.dts().or(packet.pts())) {
            return false;
        }
        let queue = [&mut self.video, &mut self.audio, &mut self.subtitle]
            .into_iter()
            .flatten()
            .find_map(|q| q.takes(index).map(|layer| (q, layer)));
        if let Some((queue, layer)) = queue {
            if let Some(layer) = layer {
                packet.rescale_ts(layer.from, layer.to);
            }
            let spare = (self.spare.iter().any(|q| q.index == index)).then(|| packet.clone());
            self.bytes += packet.size();
            let waited = queue.packets.is_empty();
            if layer.is_none()
                && queue
                    .end
                    .is_some_and(|end| ends_by(&packet, queue.time_base) >= end - ENDS_WITHIN)
            {
                queue.ended = true;
            }
            queue.packets.push_back(packet);
            if let Some(spare) = spare {
                self.keep(spare);
            }
            return waited;
        }
        if let Some((_, cover)) = self.cover.as_mut().filter(|(of, _)| *of == index) {
            let awaited = matches!(cover, Cover::Awaited);
            if awaited {
                *cover = Cover::Read(packet);
            }
            return awaited;
        }
        self.keep(packet);
        false
    }

    /// Keep `packet` if it's of subtitles, for when they're picked, with
    /// those from a little before the next packet to decode, or this one.
    fn keep(&mut self, packet: Packet) {
        let Some(start) = packet.pts().or(packet.dts()) else {
            return;
        };
        let next = self
            .queues()
            .filter_map(PacketQueue::front_time)
            .reduce(f64::min);
        let index = packet.stream();
        if let Some(spare) = self.spare.iter_mut().find(|q| q.index == index) {
            let next = next.unwrap_or(start as f64 * spare.time_base);
            spare.packets.push_back(packet);
            spare.keep_from(next - SPARE_SUBTITLE_SECONDS, SPARE_SUBTITLE_PACKETS);
        }
    }

    /// Note a packet of stream `index` at `time` read: whether it's new,
    /// not one read already before a rewind.
    fn read_again(&mut self, index: usize, time: Option<i64>) -> bool {
        if let Some(at) = self.passing.iter().position(|&(i, _)| i == index) {
            match time {
                Some(time) if time > self.passing[at].1 => {
                    self.passing.swap_remove(at);
                }
                _ => return false,
            }
        }
        if let Some(time) = time {
            match self.read_to.iter_mut().find(|(i, _)| *i == index) {
                Some((_, to)) => *to = (*to).max(time),
                None => self.read_to.push((index, time)),
            }
        }
        true
    }

    /// Back for the picture's packets alone, as the demux thread rewinds:
    /// those of the streams it doesn't take read already are passed over.
    fn rewound(&mut self) {
        let video = self.video.as_ref();
        self.passing = (self.read_to.iter())
            .filter(|&&(index, _)| video.is_none_or(|q| q.takes(index).is_none()))
            .copied()
            .collect();
    }

    fn clear(&mut self) {
        self.rewind = None;
        self.read_to.clear();
        self.passing.clear();
        for queue in [&mut self.video, &mut self.audio, &mut self.subtitle]
            .into_iter()
            .flatten()
            .chain(&mut self.spare)
        {
            queue.packets.clear();
            queue.ended = false;
        }
        self.bytes = 0;
        self.read_on();
    }

    /// Nothing more is to be read till a seek or a rewind.
    pub(super) fn at_end(&mut self) {
        if self.reading == Reading::On {
            self.reading = Reading::AtEnd;
        }
    }

    /// There may be more to read again.
    pub(super) fn read_on(&mut self) {
        if self.reading == Reading::AtEnd {
            self.reading = Reading::On;
        }
    }
}

pub(super) enum Next {
    Packet(Packet),
    /// No more packets until the next seek.
    End,
    /// None queued, and none read until the other stream's are taken: the
    /// demux thread has read as far ahead as it may, and the next of this
    /// one, if any, is further on.
    Later,
    /// Nothing queued yet.
    Wait,
}

/// The packet queues between the demux thread and the decode thread.
pub(super) struct Demuxer {
    pub(super) packets: Mutex<Packets>,
    /// Wakes the demux thread when there's room, a seek or a stop.
    pub(super) wake: Condvar,
    pub(super) limits: ReadAhead,
    pub(super) shared: Arc<Shared>,
    /// It reads what plays, the file's own, rather than a sound file's
    /// beside it: how far it's read ahead is what's said of buffering, and
    /// its seeks are what a read waiting on the network gives up for.
    pub(super) publishes: bool,
}

impl Demuxer {
    fn publish(&self, packets: &Packets) {
        if self.publishes {
            self.shared.set_read_ahead(packets.read_ahead());
        }
    }

    /// How far the sound is moved from its picture, in seconds.
    fn delay(&self) -> f64 {
        self.shared
            .audio()
            .map_or(0.0, |audio| f64::from(audio.delay.load()))
    }

    pub(super) fn pop(&self, kind: TrackKind, serial: u64) -> Next {
        let mut packets = self.packets.lock();
        if packets.serial != serial {
            // The demux thread hasn't got to the seek yet.
            return Next::Wait;
        }
        let next = packets
            .queue(kind)
            .as_mut()
            .and_then(|q| q.packets.pop_front());
        match next {
            Some(packet) => {
                packets.bytes -= packet.size();
                self.publish(&packets);
                self.wake.notify_one();
                Next::Packet(packet)
            }
            None if packets.reading == Reading::AtEnd => Next::End,
            None if !packets.wants_more(self.limits, self.delay()) => Next::Later,
            None => Next::Wait,
        }
    }

    /// Pass over the picture's packets queued before the last keyframe
    /// among them due by `due`, its time in the file, as their frames
    /// would all show late: whether any were. Not where another stream's
    /// packets come in its queue, Dolby Vision's enhancement layer, whose
    /// packets of the keyframe can come before it.
    pub(super) fn pass_to_keyframe(&self, serial: u64, due: f64) -> bool {
        let mut packets = self.packets.lock();
        if packets.serial != serial {
            return false;
        }
        let Some(queue) = packets.video.as_mut().filter(|q| q.layer.is_none()) else {
            return false;
        };
        let key = |packet: &Packet| {
            packet.is_key() && packet_time(packet, queue.time_base).is_some_and(|time| time <= due)
        };
        let Some(at) = queue.packets.iter().rposition(key).filter(|&at| at > 0) else {
            return false;
        };
        let gone: usize = queue.packets.drain(..at).map(|packet| packet.size()).sum();
        packets.bytes -= gone;
        self.publish(&packets);
        self.wake.notify_one();
        true
    }

    /// Queue packets of another stream for a kind of track, or none.
    /// Subtitles start with the packets kept of them, which stay kept.
    pub(super) fn select(&self, kind: TrackKind, mut queue: Option<PacketQueue>) {
        let mut packets = self.packets.lock();
        if let Some(queue) = &mut queue
            && let Some(spare) = packets.spare.iter().find(|q| q.index == queue.index)
        {
            queue.packets.clone_from(&spare.packets);
            packets.bytes += queue.packets.iter().map(Packet::size).sum::<usize>();
        }
        if let Some(old) = std::mem::replace(packets.queue(kind), queue) {
            packets.bytes -= old.packets.iter().map(Packet::size).sum::<usize>();
        }
        self.publish(&packets);
        self.wake.notify_one();
    }

    /// Read the picture's packets again into `queue` from its keyframe
    /// before `target`, in `AV_TIME_BASE` units, for its decoder opened
    /// again: the other streams' queues stay as they are, their packets
    /// read already passed over, and the seek's serial. Not while a seek
    /// is under way, which reads them again anyway.
    pub(super) fn rewind(&self, queue: PacketQueue, target: i64) {
        let mut packets = self.packets.lock();
        if let Some(old) = packets.video.replace(queue) {
            packets.bytes -= old.packets.iter().map(Packet::size).sum::<usize>();
        }
        if packets.seek.is_none() {
            packets.rewind = Some(target);
            packets.read_on();
        }
        self.publish(&packets);
        self.wake.notify_one();
    }

    pub(super) fn take_cover(&self) -> Option<Packet> {
        let mut packets = self.packets.lock();
        let (_, cover) = packets.cover.as_mut()?;
        match mem::replace(cover, Cover::Taken) {
            Cover::Read(packet) => Some(packet),
            was => {
                *cover = was;
                None
            }
        }
    }

    /// Give what is queued, and read next, the serial of a scrub that
    /// decodes on rather than seeking. Not while a seek is under way.
    pub(super) fn renumber(&self, serial: u64) -> bool {
        let mut packets = self.packets.lock();
        if packets.seek.is_some() {
            return false;
        }
        packets.serial = serial;
        true
    }

    pub(super) fn seek(&self, seek: Seek) {
        let mut packets = self.packets.lock();
        packets.clear();
        packets.scrubbing = seek.mode == SeekMode::Scrub;
        packets.seek = Some(seek);
        // A read it waits for gives up.
        if self.publishes {
            self.shared.set_seek_waits(true);
        }
        packets.landed = None;
        self.publish(&packets);
        self.wake.notify_one();
    }

    /// Once the demux thread has carried out the seek for `serial`: the
    /// keyframe it landed on, if not where it was asked to.
    pub(super) fn landed(&self, serial: u64) -> Option<Option<f64>> {
        let mut packets = self.packets.lock();
        if packets.serial != serial {
            return None;
        }
        Some(packets.landed.take().flatten())
    }

    fn stop(&self) {
        self.packets.lock().reading = Reading::Stopped;
        self.wake.notify_one();
    }
}

pub(super) struct StopOnDrop(pub(super) Arc<Demuxer>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// What the demux thread reads packets from: the input as opened, or a
/// live stream's recording.
pub(super) trait Feed {
    /// The next packet.
    fn read(&mut self) -> Result<Packet, ffmpeg::Error>;
    /// Go to the keyframe before `target`, in `AV_TIME_BASE` units: stream
    /// `by`'s, or that of the stream it picks.
    fn seek_before(&mut self, target: i64, by: Option<usize>) -> Result<(), ffmpeg::Error>;
    /// Go to the keyframe after `target`.
    fn seek_after(&mut self, target: i64) -> Result<(), ffmpeg::Error>;
    /// Whether stream `index` says it ends before `seconds`.
    fn ends_before(&self, index: usize, seconds: f64) -> bool;
    /// Go to where a live stream is now, and read to the first keyframe of
    /// the `first` stream (index, time base): the picture's, else the
    /// sound's.
    fn go_live(&mut self, first: Option<(usize, f64)>, name: &str) -> Landing;
}

/// An input as opened, opened again with `reopen` to go live.
pub(super) struct Opened<F> {
    pub(super) input: Input,
    pub(super) reopen: F,
}

impl<F: Fn() -> anyhow::Result<Input>> Feed for Opened<F> {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        next_packet(&mut self.input)
    }

    fn seek_before(&mut self, target: i64, by: Option<usize>) -> Result<(), ffmpeg::Error> {
        seek_before(&mut self.input, target, by)
    }

    fn seek_after(&mut self, target: i64) -> Result<(), ffmpeg::Error> {
        self.input.seek(target, target..)
    }

    fn ends_before(&self, index: usize, seconds: f64) -> bool {
        ends_before(&self.input, index, seconds)
    }

    fn go_live(&mut self, first: Option<(usize, f64)>, name: &str) -> Landing {
        go_live(&mut self.input, &self.reopen, first, name)
    }
}

/// The next packet of `input`.
pub(super) fn next_packet(input: &mut Input) -> Result<Packet, ffmpeg::Error> {
    let mut packet = Packet::empty();
    packet.read(input).map(|()| packet)
}

/// The next packet of `input`'s `stream`; none at the end, or on an error.
pub(super) fn next_packet_of(input: &mut Input, stream: usize) -> Option<Packet> {
    loop {
        let mut packet = Packet::empty();
        packet.read(input).ok()?;
        if packet.stream() == stream {
            return Some(packet);
        }
    }
}

/// The demux thread: reads packets of `feed` until the queues are full
/// enough, and carries out seeks.
pub(super) fn demux(feed: impl Feed, demuxer: &Demuxer, name: &str) {
    let hooks = demuxer.shared.hooks();
    hooks.demuxing(name);
    demux_feed(hooks.fed(feed, name), demuxer, name);
}

/// `demux`, of `feed` as it is.
fn demux_feed(mut feed: impl Feed, demuxer: &Demuxer, name: &str) {
    let stopping = || demuxer.shared.stopped();
    let mut damaged = 0;
    loop {
        let seek = match wanted(&mut feed, demuxer, name) {
            Wanted::Stop => return,
            Wanted::Seek(seek) => Some(seek),
            Wanted::Read => None,
        };
        if let Some(seek) = seek {
            let (video, sound) = {
                let packets = demuxer.packets.lock();
                (
                    packets.video.as_ref().map(|q| (q.index, q.time_base)),
                    packets.audio.as_ref().map(|q| (q.index, q.time_base)),
                )
            };
            let landing = if seek.mode == SeekMode::Live {
                feed.go_live(video.or(sound), name)
            } else {
                land(&mut feed, seek, video, sound, name)
            };
            let mut packets = demuxer.packets.lock();
            // A newer seek may have come in meanwhile; it runs next time round.
            if packets.seek == Some(seek) {
                packets.seek = None;
                packets.serial = seek.serial;
                packets.landed = Some(landing.keyframe);
                for packet in landing.packets {
                    packets.push(packet);
                }
                match landing.error {
                    None => {}
                    Some(_) if stopping() => return,
                    Some(ffmpeg::Error::Eof) => packets.at_end(),
                    // Read past, as below.
                    Some(ffmpeg::Error::InvalidData) => {}
                    Some(err) => {
                        log::warn!("{name}: read error, treating it as the end: {err}");
                        packets.at_end();
                    }
                }
                demuxer.publish(&packets);
                drop(packets);
                demuxer.shared.ring();
            }
            continue;
        }

        let result = feed.read();
        let mut packets = demuxer.packets.lock();
        if packets.seek.is_some() || packets.rewind.is_some() {
            // Read from before the seek position.
            continue;
        }
        let waited = match result {
            Ok(packet) => {
                damaged = 0;
                packets.push(packet)
            }
            Err(ffmpeg::Error::InvalidData) if damaged < MAX_DAMAGED => {
                damaged += 1;
                log::debug!("{name}: reading past what can't be read");
                continue;
            }
            Err(ffmpeg::Error::Eof) => {
                packets.at_end();
                true
            }
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                drop(packets);
                thread::sleep(READ_AGAIN_WAIT);
                continue;
            }
            Err(_) if stopping() => return,
            Err(err) => {
                log::warn!("{name}: read error, treating it as the end: {err}");
                packets.at_end();
                true
            }
        };
        demuxer.publish(&packets);
        drop(packets);
        if waited {
            demuxer.shared.ring();
        }
    }
}

/// What the demux thread is to do next.
enum Wanted {
    Stop,
    Seek(Seek),
    Read,
}

/// Wait till the demux thread has something to do: a seek, or reading on
/// as there's room, rewinding first where it's asked to.
fn wanted(feed: &mut impl Feed, demuxer: &Demuxer, name: &str) -> Wanted {
    // Whether it rang the decode thread as it found it may read no more.
    let mut rang = false;
    loop {
        let mut packets = demuxer.packets.lock();
        loop {
            if packets.reading == Reading::Stopped || demuxer.shared.stopped() {
                return Wanted::Stop;
            }
            if packets.seek.is_some()
                || packets.rewind.is_some()
                || packets.wants_more(demuxer.limits, demuxer.delay())
            {
                break;
            }
            // The next of a stream none of which is queued comes later,
            // which nothing else rings the decode thread to see: it sleeps
            // till rung, paused. Looked at again, the lock let go of.
            if !rang {
                rang = true;
                MutexGuard::unlocked(&mut packets, || demuxer.shared.ring());
                continue;
            }
            packets.waiting.up();
            changed();
            demuxer.wake.wait(&mut packets);
            packets.waiting.down();
        }
        if let Some(seek) = packets.seek {
            if demuxer.publishes {
                demuxer.shared.set_seek_waits(false);
            }
            return Wanted::Seek(seek);
        }
        let Some(target) = packets.rewind.take() else {
            return Wanted::Read;
        };
        let by = packets.video.as_ref().map(|q| q.index);
        drop(packets);
        rewind(feed, target, by, name);
        let mut packets = demuxer.packets.lock();
        if packets.seek.is_none() {
            packets.rewound();
        }
    }
}

/// Take `feed` back to stream `by`'s keyframe before `target`, in
/// `AV_TIME_BASE` units; one that fails reads on from where it is.
fn rewind(feed: &mut impl Feed, target: i64, by: Option<usize>, name: &str) {
    if let Err(err) = feed.seek_before(target, by) {
        let seconds = target as f64 / AV_TIME_BASE;
        log::warn!("{name}: going back to {seconds:.2}s for the picture failed: {err}");
    }
}

/// What carrying out a seek read.
#[derive(Default)]
pub(super) struct Landing {
    /// Read to see where it landed, in the file's order.
    pub(super) packets: Vec<Packet>,
    /// The keyframe landed on, on the file's timeline, when that isn't
    /// where the seek was asked to.
    pub(super) keyframe: Option<f64>,
    /// What stopped the reading short.
    pub(super) error: Option<ffmpeg::Error>,
}

/// Seek `feed` to the picture's keyframe before the target, read to
/// (`keyframe_before`). A skip whose target is far past it lands on that
/// keyframe instead when going back, or on the one after the target when
/// going forward, so it shows at once; one that can't go back as far
/// lands where it can. Past
/// where the `video` stream says it ends, the seek goes by the `sound`
/// stream (index, time base) where the sound there would be passed over
/// (`sound_follows`): Matroska seeks by the picture's cues, and the
/// cluster of its last one can come after most of the sound. A seek that
/// fails goes on from where the reading is (`carry_on`).
fn land(
    feed: &mut impl Feed,
    seek: Seek,
    video: Option<(usize, f64)>,
    sound: Option<(usize, f64)>,
    name: &str,
) -> Landing {
    let target = seek.target;
    let seconds = target as f64 / AV_TIME_BASE;
    let past_picture = video.is_some_and(|(index, _)| feed.ends_before(index, seconds));
    let by = sound
        .filter(|&sound| past_picture && !sound_follows(feed, target, video, sound))
        .map(|(index, _)| index);
    if let Err(err) = feed.seek_before(target, by) {
        log::warn!("{name}: seek to {seconds:.2}s failed, going on from where it is: {err}");
        return carry_on(feed, seconds, video.or(sound));
    }
    let Some(video) = video else {
        return Landing::default();
    };
    let mut landing = keyframe_before(feed, target, by, video);
    let SeekMode::Skip { forward } = seek.mode else {
        // Decoded on from the keyframe to the target.
        landing.keyframe = None;
        return landing;
    };
    // As near as it goes: a live stream's server keeps only so much.
    if landing.keyframe.is_some_and(|k| k > seconds) {
        return landing;
    }
    let Some(keyframe) = landing.keyframe.filter(|k| seconds - k > EXACT_SKIP) else {
        landing.keyframe = None;
        return landing;
    };
    if !forward {
        landing.keyframe = Some(keyframe);
        return landing;
    }
    if feed.seek_after(target).is_ok() {
        let mut after = read_to(|| feed.read(), video, true);
        if after.keyframe.is_some_and(|k| k >= seconds) {
            return after;
        }
        // Where it went isn't past the target after all: decode from there.
        after.keyframe = None;
        return after;
    }
    // No keyframe after it: back to the one before, to decode up to it.
    if let Err(err) = feed.seek_before(target, None) {
        log::warn!("{name}: seek to {seconds:.2}s failed, going on from {keyframe:.2}s: {err}");
        // Still just past the keyframe read: decoded on from there.
        landing.keyframe = None;
        return landing;
    }
    let mut landing = keyframe_before(feed, target, None, video);
    landing.keyframe = None;
    landing
}

/// Read on from where `feed` was sought to for `target`, in
/// `AV_TIME_BASE` units, to the first keyframe of `video` (index, time
/// base): the picture decodes from there. FFmpeg seeks some files, as
/// MPEG-TS, by their packets' times alone, landing on one before the
/// target that needn't be a keyframe, and the first after it can be past
/// the target, or, near the end, there's none. Then it seeks further back,
/// by `SEEK_BACK` and twice as far each time after, by stream `by` as
/// before, until the keyframe read isn't past the target, or going back
/// lands where it did, at the start of what can be read, or can't go back.
fn keyframe_before(
    feed: &mut impl Feed,
    target: i64,
    by: Option<usize>,
    video: (usize, f64),
) -> Landing {
    let seconds = target as f64 / AV_TIME_BASE;
    let mut landing = read_to(|| feed.read(), video, true);
    let mut back = SEEK_BACK;
    // Past the target, or none between the picture's packets and the end.
    let late = |landing: &Landing| {
        let found = (landing.packets.last())
            .is_some_and(|packet| packet.stream() == video.0 && packet.is_key());
        if found {
            landing.keyframe.is_some_and(|k| k > seconds + AT_TARGET)
        } else {
            landing.error.is_some() && landing.keyframe.is_some()
        }
    };
    for _ in 0..MAX_SEEKS_BACK {
        if !late(&landing) {
            break;
        }
        let earlier = target.saturating_sub((back * AV_TIME_BASE) as i64);
        // Not gone back, the reading is just past what was read.
        if feed.seek_before(earlier, by).is_err() {
            break;
        }
        let again = read_to(|| feed.read(), video, true);
        let pinned = first_read(&again) == first_read(&landing);
        landing = again;
        if pinned {
            break;
        }
        back *= 2.0;
    }
    landing
}

/// Whether, sought by its `video` stream (index, time base) to `target`,
/// past where that ends, `feed` reads the `sound` (index, time base) there
/// after the picture's last keyframe: the sound's first packet read from
/// where it lands is no later, or none is read before the end. Read from
/// there, the picture's last frame shows.
fn sound_follows(
    feed: &mut impl Feed,
    target: i64,
    video: Option<(usize, f64)>,
    sound: (usize, f64),
) -> bool {
    let Some(video) = video else {
        return false;
    };
    if feed.seek_before(target, Some(video.0)).is_err() {
        return false;
    }
    let landing = read_to(|| feed.read(), video, true);
    if landing.keyframe.is_none() || landing.error.is_some() {
        return false;
    }
    let first = |landing: &Landing| {
        (landing.packets.iter())
            .find(|packet| packet.stream() == sound.0)
            .and_then(|packet| packet_time(packet, sound.1))
    };
    let (first, ended) = match first(&landing) {
        Some(time) => (Some(time), false),
        None => {
            let more = read_to(|| feed.read(), sound, false);
            (first(&more), more.error == Some(ffmpeg::Error::Eof))
        }
    };
    let seconds = target as f64 / AV_TIME_BASE;
    first.map_or(ended, |time| time <= seconds + AT_TARGET)
}

/// The first packet `landing` read: its stream and times.
fn first_read(landing: &Landing) -> Option<(usize, Option<i64>, Option<i64>)> {
    (landing.packets.first()).map(|packet| (packet.stream(), packet.dts(), packet.pts()))
}

/// Where a seek to `seconds` that failed lands: the reading goes on from
/// where it is, which is where the seek left it, to the first keyframe of
/// the `first` stream (index, time base). A target past that keyframe is
/// decoded on to; one before it lands there, saying so, rather than the
/// clock saying the target while the picture shows what's read.
fn carry_on(feed: &mut impl Feed, seconds: f64, first: Option<(usize, f64)>) -> Landing {
    let Some(first) = first else {
        return Landing::default();
    };
    let mut landing = read_to(|| feed.read(), first, true);
    if landing.keyframe.is_some_and(|keyframe| keyframe <= seconds) {
        landing.keyframe = None;
    }
    landing
}

/// Seek `input` to the keyframe before `target`, in `AV_TIME_BASE` units:
/// stream `by`'s, or that of the stream FFmpeg picks.
pub(super) fn seek_before(
    input: &mut Input,
    target: i64,
    by: Option<usize>,
) -> Result<(), ffmpeg::Error> {
    let Some(index) = by else {
        return input.seek(target, ..target);
    };
    let stream = input.stream(index).ok_or(ffmpeg::Error::StreamNotFound)?;
    let at = target.rescale(ffmpeg::rescale::TIME_BASE, stream.time_base());
    let index = i32::try_from(index).map_err(|_| ffmpeg::Error::StreamNotFound)?;
    // SAFETY: `input` owns an open format context, and `index` is one of its
    // streams, so `at` is in that stream's time base, as FFmpeg asks.
    let sought =
        unsafe { ffmpeg::ffi::avformat_seek_file(input.as_mut_ptr(), index, i64::MIN, at, at, 0) };
    if sought < 0 {
        Err(ffmpeg::Error::from(sought))
    } else {
        Ok(())
    }
}

/// Whether stream `index` of `input` says it ends before `seconds`:
/// Matroska's muxers tag each track with where it ends, from 0.
pub(super) fn ends_before(input: &Input, index: usize, seconds: f64) -> bool {
    input
        .stream(index)
        .and_then(|stream| ffmpeg_safe::tag(&stream.metadata(), c"DURATION"))
        .and_then(|end| length_in_seconds(&end))
        .is_some_and(|end| end < seconds)
}

/// Where `stream` ends, in seconds, when its file says: as a Matroska
/// track's `DURATION` tag has it, or else as its start and length in its
/// container.
pub(super) fn stream_end(stream: &ffmpeg::format::stream::Stream) -> Option<f64> {
    let tagged =
        ffmpeg_safe::tag(&stream.metadata(), c"DURATION").and_then(|end| length_in_seconds(&end));
    let (start, length) = (stream.start_time(), stream.duration());
    let counted = (length > 0 && length != i64::MIN).then(|| {
        let start = if start == i64::MIN { 0 } else { start };
        start.saturating_add(length) as f64 * f64::from(stream.time_base())
    });
    tagged.or(counted)
}

/// Where `packet` ends, in seconds, its time base `time_base`; where it
/// starts if it doesn't say how long it is, and never if it has no time.
fn ends_by(packet: &Packet, time_base: f64) -> f64 {
    packet
        .pts()
        .or(packet.dts())
        .map_or(f64::NEG_INFINITY, |start| {
            start.saturating_add(packet.duration().max(0)) as f64 * time_base
        })
}

/// The seconds in a length written `HH:MM:SS.fraction`, as Matroska tags
/// one.
fn length_in_seconds(text: &str) -> Option<f64> {
    let mut parts = text.trim().splitn(3, ':');
    let hours: u32 = parts.next()?.parse().ok()?;
    let minutes: u32 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    let length = f64::from(hours) * 3600.0 + f64::from(minutes) * 60.0 + seconds;
    (seconds >= 0.0 && length.is_finite()).then_some(length)
}

/// Open a live stream's `input` again with `reopen`, where it is now, and
/// read to the first keyframe of the `first` stream (index, time base):
/// the picture's, else the sound's. If it won't open as it was, it reads
/// on from where it was, to its next keyframe.
fn go_live(
    input: &mut Input,
    reopen: impl Fn() -> anyhow::Result<Input>,
    first: Option<(usize, f64)>,
    name: &str,
) -> Landing {
    match reopen() {
        Ok(again) if same_streams(input, &again) => *input = again,
        Ok(_) => log::warn!("{name}: its streams changed, so it plays on from where it was"),
        Err(err) => {
            log::warn!("{name}: it plays on from where it was, as it won't open again: {err:#}")
        }
    }
    first.map_or_else(Landing::default, |first| {
        read_to(|| next_packet(input), first, true)
    })
}

/// Whether `a` and `b` have the same streams, by kind and codec.
fn same_streams(a: &Input, b: &Input) -> bool {
    let streams = |input: &Input| -> Vec<_> {
        input
            .streams()
            .map(|stream| {
                let parameters = stream.parameters();
                (parameters.medium(), parameters.id())
            })
            .collect()
    };
    streams(a) == streams(b)
}

/// Read with `read` up to the first packet of `stream` (index, time base),
/// or its first keyframe if `key`, keeping its time in `keyframe`: with no
/// keyframe among the packets peeked, the time of its first.
pub(super) fn read_to(
    mut read: impl FnMut() -> Result<Packet, ffmpeg::Error>,
    stream: (usize, f64),
    key: bool,
) -> Landing {
    let mut landing = Landing::default();
    let mut first = None;
    while landing.packets.len() < PEEK_PACKETS {
        match read() {
            Ok(packet) => {
                let time = (packet.stream() == stream.0).then(|| packet_time(&packet, stream.1));
                let found = time.is_some() && (!key || packet.is_key());
                first = first.or(time);
                landing.packets.push(packet);
                if found {
                    landing.keyframe = time.flatten();
                    return landing;
                }
            }
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                thread::sleep(READ_AGAIN_WAIT);
            }
            Err(err) => {
                landing.error = Some(err);
                break;
            }
        }
    }
    landing.keyframe = first.flatten();
    landing
}

#[cfg(any(test, feature = "testing"))]
#[path = "tests/demux_hooks.rs"]
pub(super) mod hooks;

#[cfg(test)]
#[path = "tests/demux.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/demux_samples.rs"]
mod samples;

#[cfg(test)]
#[path = "tests/demux_properties.rs"]
mod properties;
