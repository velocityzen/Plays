//! The detection of speech in the sound of a file.
//!
//! [`hear`] decodes the sound and mixes it to one channel. The detector of the
//! `earshot` crate then rates how likely each short frame is speech. The
//! [`fitting`](crate::fitting) module uses this to match the times of
//! subtitles to the sound.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::Result;
use ffmpeg_next::ChannelLayout;

use crate::listening::Listening;

/// The length of a frame that the detector rates, in seconds.
pub const FRAME: f64 = earshot::FRAME_SIZE as f64 / earshot::SAMPLE_RATE as f64;

/// How many samples a second it's heard at.
const RATE: u32 = earshot::SAMPLE_RATE as u32;

/// The longest gap in a sound's timestamps heard as silence, in seconds:
/// longer, it's a broken or hostile file's, and the sound after it is
/// heard straight after what's before.
const LONGEST_GAP: f64 = 600.0;

/// The parts of a sound where people speak.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speech {
    /// The probability of speech in each frame, from 0.0 to 1.0. The first
    /// frame is at the start of the media, and each frame has the length
    /// [`FRAME`].
    pub scores: Vec<f32>,
}

/// Rates each frame of an audio stream by how likely it is speech.
///
/// `stream` is the index of the stream in the file at `path`. `start` is the
/// time in the file where the media starts, in seconds. Packets that cannot be
/// decoded are skipped.
///
/// This decodes the whole stream, which takes a while for a film. Do not call
/// it on the UI thread. Set `stop` to `true` from another thread to end the
/// call early.
///
/// # Errors
///
/// Returns an error if the file cannot be read, if the stream is not audio, or
/// if its sound cannot be decoded. Also returns an error after `stop` is set.
pub fn hear(path: &Path, stream: usize, start: f64, stop: &AtomicBool) -> Result<Speech> {
    let mut listening = Listening::open(path, stream, ChannelLayout::MONO, Some(RATE))?;
    let mut ear = Ear::new();
    listening.hear(stop, |at, sound| {
        ear.hear(at.map(|at| at - start), sound);
        ControlFlow::Continue(())
    })?;
    Ok(ear.speech)
}

/// What hears a sound, a frame at a time, and how likely each was speech.
struct Ear {
    detector: Box<earshot::Detector>,
    /// What's heard of the frame to come.
    frame: Vec<f32>,
    /// How many samples have been heard, the frame to come's too.
    heard: usize,
    speech: Speech,
}

impl Ear {
    fn new() -> Self {
        Self {
            detector: earshot::Detector::default_boxed(),
            frame: Vec::with_capacity(earshot::FRAME_SIZE),
            heard: 0,
            speech: Speech::default(),
        }
    }

    /// Hear `sound`, from `at` seconds into the media where it's known:
    /// a gap before it heard as silence, and what's heard already of it
    /// passed over.
    fn hear(&mut self, at: Option<f64>, mut sound: &[f32]) {
        if let Some(at) = at {
            let due = (at.max(0.0) * f64::from(RATE)).round() as usize;
            let gap = due.saturating_sub(self.heard);
            if gap as f64 <= LONGEST_GAP * f64::from(RATE) {
                self.silence(gap);
            }
            let over = self.heard.saturating_sub(due).min(sound.len());
            sound = &sound[over..];
        }
        for &sample in sound {
            self.push(sample);
        }
    }

    fn silence(&mut self, samples: usize) {
        for _ in 0..samples {
            self.push(0.0);
        }
    }

    fn push(&mut self, sample: f32) {
        self.frame.push(sample.clamp(-1.0, 1.0));
        self.heard += 1;
        if self.frame.len() == earshot::FRAME_SIZE {
            let score = self.detector.predict(self.frame.as_slice());
            self.speech.scores.push(score.as_f32());
            self.frame.clear();
        }
    }
}

#[cfg(test)]
#[path = "tests/speech.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/speech_samples.rs"]
mod samples;
