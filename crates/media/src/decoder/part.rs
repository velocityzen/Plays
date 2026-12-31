//! A part of a stream, read again so that it can be saved.
//!
//! A file can be read as often as it is needed, and a stream cannot. So a
//! [`PartSource`] says who still has the packets of a stream. For a live
//! stream that Plays records, that is the recording. For any other stream, it
//! is the server, which is asked a second time.

use std::thread;

use anyhow::{Context as _, Result, anyhow, bail};
use ffmpeg::Packet;
use ffmpeg::format::context::Input;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::StreamSetup;

use super::demux::{Feed as _, MAX_DAMAGED, READ_AGAIN_WAIT, seek_before};
use super::ladder;
use super::open::{best_video, open, open_ladders};
use super::timeshift::{Past, Recording, Unread};
use super::versions::{Switching, Versions};
use super::{AV_TIME_BASE, MediaInfo};
use crate::certificates::Certificates;
use crate::source::Source;

/// How far apart two times are that count as one, in seconds.
const SAME: f64 = 0.001;

/// Where a part of a stream can be read again.
#[derive(Clone)]
pub struct PartSource {
    keeper: Keeper,
    /// The video track that plays, by its index in the stream.
    video: Option<usize>,
    start: f64,
}

/// Who has the packets of a stream that played.
#[derive(Clone)]
enum Keeper {
    /// The recording that Plays makes of a live stream.
    Recording(Recording),
    /// Its server, asked again.
    Server {
        source: Source,
        certificates: Certificates,
    },
}

impl PartSource {
    /// For the live stream of `info` that is recorded in `recording`, whose
    /// position 0 is at `start`.
    pub(crate) fn recorded(recording: Recording, info: &MediaInfo, start: f64) -> Self {
        Self::new(Keeper::Recording(recording), info, start)
    }

    /// For the stream of `info` at `source`, whose position 0 is at `start`.
    pub(crate) fn streamed(
        source: Source,
        certificates: Certificates,
        info: &MediaInfo,
        start: f64,
    ) -> Self {
        let keeper = Keeper::Server {
            source,
            certificates,
        };
        Self::new(keeper, info, start)
    }

    fn new(keeper: Keeper, info: &MediaInfo, start: f64) -> Self {
        Self {
            keeper,
            video: info.video_track.filter(|_| info.has_video),
            start,
        }
    }

    /// Returns the time on the timeline of the stream at which position 0 of
    /// the player is, in seconds.
    pub fn start(&self) -> f64 {
        self.start
    }

    /// Opens the stream again, so that parts of it can be read.
    ///
    /// This function blocks. Network reads end early when `stop` returns
    /// `true`, also those of the returned value.
    ///
    /// # Errors
    ///
    /// Returns an error if the server does not send the stream a second time,
    /// as with a link that worked only once, or if `stop` ends the attempt.
    pub fn open(&self, stop: impl Fn() -> bool + Clone + Send + Sync + 'static) -> Result<Part> {
        let (source, certificates) = match &self.keeper {
            Keeper::Recording(recording) => {
                return Ok(Part {
                    streams: recording.streams().to_vec(),
                    video: self.video,
                    reads: Reads::Recording(recording.clone(), None),
                });
            }
            Keeper::Server {
                source,
                certificates,
            } => (source, certificates),
        };
        let Some((master, reach)) = ladder::read(source, certificates, stop.clone())? else {
            let input = open(source, certificates, stop, ffmpeg::Dictionary::new())?;
            return Ok(Part {
                streams: setups(&input),
                video: self.video,
                reads: Reads::Input(input),
            });
        };
        // The best version, which may not be the one that plays.
        let ladders = ladder::ladders(&master, reach, None, false);
        let opens =
            |ladder| Switching::open_alone(source, certificates, ladder, None, None, stop.clone());
        let (input, switching) = open_ladders(source, ladders, &stop, opens)?;
        Ok(Part {
            streams: setups(&input),
            video: (self.video).and_then(|_| best_video(&input).map(|stream| stream.index())),
            reads: Reads::Versions(Box::new(Versions::new(input, switching))),
        })
    }
}

/// The streams of `input`, to write them again.
pub(super) fn setups(input: &Input) -> Vec<StreamSetup> {
    (input.streams())
        .map(|stream| StreamSetup::of(&stream))
        .collect()
}

/// A stream that is open again, to read a part of it.
pub struct Part {
    streams: Vec<StreamSetup>,
    video: Option<usize>,
    reads: Reads,
}

/// What a part is read from.
enum Reads {
    /// A recording, and the part of it that is read, after a seek.
    Recording(Recording, Option<Past>),
    /// An HLS stream.
    Versions(Box<Versions>),
    /// Any other stream.
    Input(Input),
}

impl Part {
    /// Returns the streams in it. The packets give the index of theirs.
    pub fn streams(&self) -> &[StreamSetup] {
        &self.streams
    }

    /// Returns the index of the stream with the video that plays, or `None` if
    /// there is only sound.
    pub fn video(&self) -> Option<usize> {
        self.video
    }

    /// Goes to `early`, a time on the timeline of the stream in seconds.
    ///
    /// The next packet is a keyframe at or before that time, or, in formats
    /// such as MPEG-TS, any packet there. The keyframe after that one can then
    /// be too late, so check it, and go further back if it is.
    ///
    /// If the stream is not kept from there any more, but still from `from`,
    /// this function goes to the oldest keyframe that is kept. A server that
    /// cannot seek sends the stream from its start.
    ///
    /// # Errors
    ///
    /// Returns an error if the stream at `from` is not kept any more, or if it
    /// cannot be read.
    pub fn seek(&mut self, early: f64, from: f64) -> Result<()> {
        let target = (early * AV_TIME_BASE).round() as i64;
        match &mut self.reads {
            Reads::Recording(recording, past) => {
                *past = Some(recording.past(early, from).map_err(unread)?);
            }
            Reads::Versions(versions) => {
                let sought = versions.seek_before(target, self.video);
                all_came(versions)?;
                sought?;
                if versions.oldest().is_some_and(|oldest| from < oldest - SAME) {
                    bail!("the server no longer has the start of this part");
                }
            }
            Reads::Input(input) => {
                if let Err(err) = seek_before(input, target, self.video) {
                    log::info!("the stream is read from its start, as it can't seek: {err}");
                }
            }
        }
        Ok(())
    }

    /// Reads the next packet, or returns `None` at the end.
    ///
    /// The end of a recording is where it was at the last
    /// [`seek`](Self::seek). A live stream that its server keeps has no end:
    /// this function waits until the server has more of it.
    ///
    /// # Errors
    ///
    /// Returns an error if something in the stream cannot be read, so that a
    /// piece would be missing.
    pub fn read(&mut self) -> Result<Option<Packet>> {
        let mut damaged = 0;
        loop {
            let read = match &mut self.reads {
                Reads::Recording(_, past) => {
                    let past = past.as_mut().context("no part is read yet")?;
                    return past.read().map_err(unread);
                }
                Reads::Versions(versions) => {
                    let read = versions.read();
                    all_came(versions)?;
                    read
                }
                Reads::Input(input) => {
                    let read = ffmpeg_safe::read_packet(input);
                    let ended = matches!(read, Err(ffmpeg::Error::Eof));
                    if let Some(err) = ffmpeg_safe::read_error(input).filter(|_| ended) {
                        return Err(broke_off(err));
                    }
                    read
                }
            };
            match read {
                Ok(packet) => return Ok(Some(packet)),
                Err(ffmpeg::Error::Eof) => return Ok(None),
                Err(ffmpeg::Error::InvalidData) if damaged < MAX_DAMAGED => damaged += 1,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    thread::sleep(READ_AGAIN_WAIT);
                }
                Err(err) => return Err(broke_off(err)),
            }
        }
    }
}

/// An error if a piece of the stream did not come. FFmpeg reads on after it,
/// and the times can then be wrong.
fn all_came(versions: &Versions) -> Result<()> {
    match versions.missed() {
        Some(why) => bail!("a piece of the stream didn't come: {why}"),
        None => Ok(()),
    }
}

fn broke_off(err: ffmpeg::Error) -> anyhow::Error {
    anyhow!("the stream broke off: {err}")
}

fn unread(why: Unread) -> anyhow::Error {
    match why {
        Unread::Over => anyhow!("the recording of the stream is over"),
        Unread::Overwritten => anyhow!("the recording no longer has the start of this part"),
        Unread::Failed(err) => anyhow!("the recording can't be read: {err}"),
    }
}

#[cfg(test)]
#[path = "tests/part.rs"]
mod tests;
