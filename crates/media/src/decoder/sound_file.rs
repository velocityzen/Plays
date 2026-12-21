//! Sound played from a file of its own, added to the video: read by a
//! demux thread of its own, the video's read without it, which seeks as
//! the video's does. Its times are the video's, from where that starts.

use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use ffmpeg_next::Dictionary;
use parking_lot::{Condvar, Mutex};

use super::audio::AudioDecoder;
use super::decoders::FileTrack;
use super::demux::{Demuxer, FILE_READ_AHEAD, Opened, PacketQueue, Packets, StopOnDrop};
use super::open::{open_file, spawn_demux};
use super::{AV_TIME_BASE, Seek, SeekMode, Shared, StreamInfo};
use crate::audio::AudioSource;

/// What reads the sound playing from a file of its own.
pub(super) struct SoundFile {
    pub(super) demuxer: Arc<Demuxer>,
    /// Stops its demux thread as it goes.
    _stop: StopOnDrop,
}

impl SoundFile {
    /// Open `file`'s sound to play into `output` from `time` on, as seek
    /// `serial` has it: its decoder, and what reads it.
    pub(super) fn open(
        file: &FileTrack,
        output: Arc<AudioSource>,
        time: f64,
        serial: u64,
        shared: &Arc<Shared>,
    ) -> Result<(AudioDecoder, Self)> {
        let input = open_file(&file.path, Dictionary::new()).context("FFmpeg can't read it")?;
        let stream = input
            .stream(file.stream)
            .ok_or_else(|| anyhow!("it has no stream {}", file.stream))?;
        let info = StreamInfo::of(&stream);
        let mut decoder = AudioDecoder::new(&info, output)?;
        decoder.index = file.index;
        decoder.from_file = true;
        let queue = PacketQueue::new(file.stream, f64::from(info.time_base));
        let demuxer = Arc::new(Demuxer {
            packets: Mutex::new(Packets {
                audio: Some(queue),
                ..Packets::new(serial)
            }),
            wake: Condvar::new(),
            limits: FILE_READ_AHEAD,
            shared: shared.clone(),
            publishes: false,
        });
        let sound_file = Self {
            demuxer: demuxer.clone(),
            _stop: StopOnDrop(demuxer.clone()),
        };
        sound_file.seek(time, serial, SeekMode::Exact);
        let path = file.path.clone();
        let reopen = move || open_file(&path, Dictionary::new());
        let name = file.path.file_name().map_or_else(
            || "sound".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        spawn_demux(Opened { input, reopen }, &demuxer, name)?;
        Ok((decoder, sound_file))
    }

    /// Seek to `time` on the video's timeline, as seek `serial` does: by
    /// the sound alone, to it, but while scrubbing, which reads no sound.
    pub(super) fn seek(&self, time: f64, serial: u64, mode: SeekMode) {
        let mode = match mode {
            SeekMode::Scrub => SeekMode::Scrub,
            _ => SeekMode::Exact,
        };
        self.demuxer.seek(Seek {
            target: (time.max(0.0) * AV_TIME_BASE) as i64,
            serial,
            mode,
        });
    }
}

#[cfg(test)]
#[path = "tests/sound_file.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/sound_file_samples.rs"]
mod samples;
