//! Where people speak in a file's sound: how likely each `FRAME` of it is
//! speech, as earshot's detector hears it, the sound decoded and mixed to
//! one channel, `earshot::SAMPLE_RATE` times a second, in a pass of its
//! own. What subtitles are fitted to (`fitting`). A film's takes a while,
//! so not on the UI thread.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, bail};
use ffmpeg::util::channel_layout::ChannelLayout;
use ffmpeg::util::format::Sample;
use ffmpeg::util::format::sample::Type;
use ffmpeg::{Dictionary, Packet, codec, frame, media};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{Layout, Resampler};

use crate::decoder::open_file;

/// How long a frame of the sound, heard at once, is, in seconds.
pub const FRAME: f64 = earshot::FRAME_SIZE as f64 / earshot::SAMPLE_RATE as f64;

/// The sound as it's heard: one channel of `f32`.
const HEARD: Sample = Sample::F32(Type::Packed);
/// How many samples a second it's heard at.
const RATE: u32 = earshot::SAMPLE_RATE as u32;

/// The longest gap in a sound's timestamps heard as silence, in seconds:
/// longer, it's a broken or hostile file's, and the sound after it is
/// heard straight after what's before.
const LONGEST_GAP: f64 = 600.0;
/// The longest a frame of a file's sound lasts, in seconds: longer, it's a
/// broken or hostile file's, which would take gigabytes to resample.
const LONGEST_FRAME: f64 = 10.0;

/// How likely each frame of a sound is speech.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speech {
    /// From 0 to 1 each, the first at the start of the media's timeline.
    pub scores: Vec<f32>,
}

/// How likely each frame of stream `stream` of the file at `path` is
/// speech, its timestamps from `start`, the time the media starts at in
/// the file, on. Fails once `stop` is set.
pub fn hear(path: &Path, stream: usize, start: f64, stop: &AtomicBool) -> Result<Speech> {
    let mut input = open_file(path, Dictionary::new()).context("FFmpeg can't read it")?;
    let (index, time_base, parameters) = {
        let stream = input
            .stream(stream)
            .filter(|stream| stream.parameters().medium() == media::Type::Audio)
            .context("it has no such sound")?;
        (
            stream.index(),
            f64::from(stream.time_base()),
            stream.parameters(),
        )
    };
    let decoder = codec::context::Context::from_parameters(parameters)?
        .decoder()
        .audio()
        .context("opening its decoder")?;
    let mut listening = Listening {
        decoder,
        time_base,
        start,
        resampler: None,
        decoded: frame::Audio::empty(),
        ear: Ear::new(),
    };
    for (stream, packet) in input.packets() {
        if stop.load(Ordering::Relaxed) {
            bail!("no longer wanted");
        }
        if stream.index() == index {
            listening.feed(Some(&packet))?;
        }
    }
    listening.feed(None)?;
    Ok(listening.ear.speech)
}

/// A sound being decoded and heard.
struct Listening {
    decoder: ffmpeg::decoder::Audio,
    time_base: f64,
    start: f64,
    resampler: Option<Resampler>,
    decoded: frame::Audio,
    ear: Ear,
}

impl Listening {
    /// Decode `packet`, or what the decoder holds at the end, and hear
    /// what it gives. A packet it can't decode is passed over.
    fn feed(&mut self, packet: Option<&Packet>) -> Result<()> {
        let sent = match packet {
            Some(packet) => self.decoder.send_packet(packet),
            None => self.decoder.send_eof(),
        };
        if let Err(err) = sent {
            log::debug!("passing over sound it can't decode: {err}");
            return Ok(());
        }
        while self.decoder.receive_frame(&mut self.decoded).is_ok() {
            self.hear_decoded()?;
        }
        Ok(())
    }

    fn hear_decoded(&mut self) -> Result<()> {
        let (rate, samples) = (self.decoded.rate(), self.decoded.samples());
        if rate == 0 || samples == 0 {
            return Ok(());
        }
        if samples as f64 / f64::from(rate) > LONGEST_FRAME {
            bail!("a frame of {samples} samples at {rate} a second, too long to hear");
        }
        let input = (self.decoded.format(), Layout::of(&mut self.decoded), rate);
        if self.resampler.as_ref().is_none_or(|r| *r.input() != input) {
            let output = (HEARD, ChannelLayout::MONO, RATE);
            self.resampler = Some(Resampler::new(input, output, Dictionary::new())?);
        }
        let resampler = self.resampler.as_mut().expect("resampler was just made");
        let pending = resampler.delay().map_or(0, |d| d.output.max(0) as usize);
        let capacity = samples * RATE as usize / rate as usize + pending + 64;
        let mut output = frame::Audio::new(HEARD, capacity, ChannelLayout::MONO);
        resampler.run(&self.decoded, &mut output)?;
        let heard = output.samples();
        let sound: Vec<f32> = output.data(0)[..heard * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_ne_bytes(*bytes))
            .collect();
        let at = self
            .decoded
            .timestamp()
            .map(|pts| pts as f64 * self.time_base - self.start);
        self.ear.hear(at, &sound);
        Ok(())
    }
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
