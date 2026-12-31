//! Reads the file of a clip, and writes the packets that go in the clip.

use ffmpeg::format::context::Input;
use ffmpeg::{Packet, ffi};
use ffmpeg_next as ffmpeg;

use super::cut::{Cues, Heard, Moved, VideoCut, sound};
use super::format::Writer;
use crate::Error;
use crate::decode_times::DecodeTimes;
use crate::seeking::{keyframe_by, seek_to};
use crate::segments::set_discard_all_but;

/// How far apart in time packets can be that are beside each other in the
/// file, in seconds.
pub(super) const LAG: f64 = 1.0;
/// How long before the clip its subtitles are read from, in seconds, for those
/// that still show when it starts.
pub(super) const SUBTITLES_BEFORE: f64 = 10.0;
/// How long after the clip a track that has no packets is waited for, in
/// seconds.
pub(super) const WAITS: f64 = 10.0;

/// A track of the file, copied, that is not its video.
pub(super) struct Copied {
    /// The index of its stream in the file.
    pub(super) input: usize,
    /// Its index in the clip.
    pub(super) output: usize,
    pub(super) moved: Moved,
    pub(super) kind: Kind,
}

/// What a copied track has.
pub(super) enum Kind {
    Sound,
    Subtitles(Cues),
}

/// What the video of the file is read for.
pub(super) enum Video {
    /// It goes in the clip, as the first track.
    Copied(VideoCut),
    /// It says how far the file is read. Another part of the program
    /// re-encodes it.
    Clock,
}

/// The stream of the video, the length of its ticks in seconds, and what it
/// is read for.
pub(super) type VideoStream = (usize, f64, Video);

/// The file of a clip, being read.
pub(super) struct Reading {
    input: Input,
    /// Gives the video's packets the decode times that they lack.
    decode_times: Option<DecodeTimes>,
    video: Option<VideoStream>,
    tracks: Vec<Copied>,
    /// The part of the file that the clip has, in seconds of its timeline.
    /// Copied video can move its end.
    part: (f64, f64),
    /// The streams that are not read to the end of the clip yet, without those
    /// of subtitles, which can have no packets for a long time.
    waits: Vec<usize>,
    /// Sound after the end of the clip, by track, while the end can still
    /// move.
    late: Vec<(usize, Packet)>,
    /// The latest time at which a packet read is decoded, in seconds.
    reached: f64,
}

impl Reading {
    /// Starts to read `input` for a clip of `part`, in seconds of the file's
    /// timeline.
    pub(super) fn open(
        mut input: Input,
        video: Option<VideoStream>,
        tracks: Vec<Copied>,
        part: (f64, f64),
    ) -> Result<Self, Error> {
        let leader = video.as_ref().map(|(stream, ..)| *stream);
        let sounds = (tracks.iter())
            .filter(|track| matches!(track.kind, Kind::Sound))
            .map(|track| track.input);
        let waits: Vec<usize> = leader.into_iter().chain(sounds).collect();
        let keep: Vec<usize> = (leader.into_iter())
            .chain(tracks.iter().map(|track| track.input))
            .collect();
        set_discard_all_but(&mut input, &keep, false);
        let first = (tracks.iter())
            .map(|track| {
                let before = match track.kind {
                    Kind::Sound => LAG,
                    Kind::Subtitles(_) => SUBTITLES_BEFORE,
                };
                track.moved.stored(part.0) - before
            })
            .fold(part.0, f64::min);
        let ts = (first * f64::from(ffi::AV_TIME_BASE)).round() as i64;
        match leader {
            Some(stream) => keyframe_by(&mut input, ts, stream)?,
            None => seek_to(&mut input, -1, ts)?,
        }
        let copies = matches!(video, Some((_, _, Video::Copied(_))));
        Ok(Self {
            decode_times: DecodeTimes::of(&input, leader.filter(|_| copies)),
            input,
            video,
            tracks,
            part,
            waits,
            late: Vec::new(),
            reached: f64::NEG_INFINITY,
        })
    }

    /// The latest time that was read, in seconds of the file's timeline.
    pub(super) fn reached(&self) -> f64 {
        self.reached
    }

    /// The part of the file that the clip has. Its end is certain after the
    /// last [`step`](Self::step).
    pub(super) fn part(&self) -> (f64, f64) {
        self.part
    }

    /// Whether any copied video went in the clip.
    pub(super) fn has_video(&self) -> bool {
        matches!(&self.video, Some((_, _, Video::Copied(cut))) if cut.has_started())
    }

    /// Reads the next packet, and writes what is ready. Returns `false` after
    /// the last packet of the clip.
    pub(super) fn step(&mut self, writer: &mut Writer) -> Result<bool, Error> {
        let mut packet = Packet::empty();
        match packet.read(&mut self.input) {
            Ok(()) => {
                let ready = match &mut self.decode_times {
                    Some(times) => times.pass(packet),
                    None => vec![packet],
                };
                for packet in ready {
                    self.take(packet, writer)?;
                }
            }
            Err(ffmpeg::Error::Eof) => {
                let held = (self.decode_times.as_mut()).map_or_else(Vec::new, DecodeTimes::rest);
                for packet in held {
                    self.take(packet, writer)?;
                }
                self.waits.clear();
            }
            Err(err) => return Err(Error::Source(format!("can't read the file: {err}"))),
        }
        if !self.waits.is_empty() {
            return Ok(true);
        }
        self.end_video(writer)?;
        self.start_subtitles(f64::INFINITY, writer)?;
        Ok(false)
    }

    fn take(&mut self, packet: Packet, writer: &mut Writer) -> Result<(), Error> {
        let index = packet.stream();
        if self
            .video
            .as_ref()
            .is_some_and(|(video, ..)| *video == index)
        {
            self.take_video(packet, writer)?;
        } else if let Some(track) = self.tracks.iter().position(|track| track.input == index) {
            self.take_track(track, packet, writer)?;
        }
        self.start_subtitles(self.reached, writer)?;
        // A track that ended before the clip does has no packet to say so.
        let last = (self.tracks.iter())
            .map(|track| track.moved.stored(self.part.1))
            .fold(self.part.1, f64::max);
        if self.reached > last + WAITS {
            self.waits.clear();
        }
        Ok(())
    }

    fn take_video(&mut self, packet: Packet, writer: &mut Writer) -> Result<(), Error> {
        let Some((stream, time_base, video)) = &mut self.video else {
            return Ok(());
        };
        if let Some(ts) = packet.dts().or(packet.pts()) {
            self.reached = self.reached.max(ts as f64 * *time_base);
        }
        let ended = match video {
            Video::Clock => self.reached >= self.part.1,
            Video::Copied(cut) => {
                let from = cut.from();
                for mut packet in cut.take(packet) {
                    packet.set_pts(packet.pts().map(|pts| pts - from));
                    packet.set_dts(packet.dts().map(|dts| dts - from));
                    writer.write(packet, 0)?;
                }
                cut.has_ended()
            }
        };
        if ended {
            let stream = *stream;
            self.waits.retain(|waits| *waits != stream);
            self.end_video(writer)?;
        }
        Ok(())
    }

    /// End the copied video, and so the clip: write the sound that waited for
    /// its end.
    fn end_video(&mut self, writer: &mut Writer) -> Result<(), Error> {
        let Some((_, time_base, Video::Copied(cut))) = &mut self.video else {
            return Ok(());
        };
        cut.end();
        if cut.has_started() {
            self.part.1 = cut.ends() as f64 * *time_base;
        }
        for (track, packet) in std::mem::take(&mut self.late) {
            self.take_track(track, packet, writer)?;
        }
        Ok(())
    }

    /// Whether the end of the clip can still move.
    fn end_moves(&self) -> bool {
        matches!(&self.video, Some((_, _, Video::Copied(cut))) if !cut.has_ended())
    }

    fn take_track(
        &mut self,
        track: usize,
        packet: Packet,
        writer: &mut Writer,
    ) -> Result<(), Error> {
        let end_moves = self.end_moves();
        let Copied {
            input,
            output,
            moved,
            kind,
        } = &mut self.tracks[track];
        match kind {
            Kind::Sound => {
                if let Some(ts) = packet.dts().or(packet.pts()) {
                    self.reached = self.reached.max(ts as f64 * moved.time_base);
                }
                match sound(packet, moved, self.part) {
                    Heard::Before => {}
                    Heard::Inside(packet) => writer.write(packet, *output)?,
                    Heard::After(packet) if end_moves => self.late.push((track, packet)),
                    Heard::After(_) => {
                        let input = *input;
                        self.waits.retain(|waits| *waits != input);
                    }
                }
            }
            Kind::Subtitles(cues) => {
                for packet in cues.take(packet, moved, self.part) {
                    writer.write(packet, *output)?;
                }
            }
        }
        Ok(())
    }

    /// Write the subtitles that show when the clip starts, of each track that
    /// was read past that by `read`.
    fn start_subtitles(&mut self, read: f64, writer: &mut Writer) -> Result<(), Error> {
        for track in &mut self.tracks {
            if let Kind::Subtitles(cues) = &mut track.kind
                && read > track.moved.stored(self.part.0) + LAG
            {
                for packet in cues.start(&track.moved) {
                    writer.write(packet, track.output)?;
                }
            }
        }
        Ok(())
    }
}
