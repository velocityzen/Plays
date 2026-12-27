//! Sound output through the default output of this computer, with cpal.
//!
//! The speaker plays the stereo sound of a [`Screen`]. An output with one
//! channel gets the average of both channels. An output with more than two
//! channels gets the sound in the first two.
//!
//! If the computer has no output, there is no speaker. The picture then
//! follows the position of the player.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::screen::Screen;

/// The sample rate for decoded sound if there is no speaker, in Hz.
pub const RATE: u32 = 48_000;

/// The screen whose sound it plays.
type Playing = Arc<Mutex<Option<Arc<Screen>>>>;

/// The default sound output, which plays the sound of a screen.
pub struct Speaker {
    rate: u32,
    playing: Playing,
    /// None in a test.
    _stream: Option<cpal::Stream>,
}

impl Speaker {
    /// Opens the default output. Returns `None` and logs the reason if there
    /// is no output that works.
    pub fn open() -> Option<Self> {
        match open() {
            Ok(speaker) => Some(speaker),
            Err(err) => {
                log::warn!("no sound: {err}");
                None
            }
        }
    }

    /// Creates a speaker without an output, for tests.
    #[cfg(test)]
    pub fn silent() -> Self {
        Self {
            rate: RATE,
            playing: Playing::default(),
            _stream: None,
        }
    }

    /// Returns the screen whose sound plays, or `None` if no sound plays.
    #[cfg(test)]
    pub fn playing(&self) -> Option<Arc<Screen>> {
        network::lock(&self.playing).clone()
    }

    /// Returns the sample rate of the output, in Hz. Decoded sound must have
    /// this rate.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Plays the sound of `screen` instead of the current one. `None` stops
    /// the sound.
    pub fn play(&self, screen: Option<Arc<Screen>>) {
        *self.playing.lock().unwrap_or_else(PoisonError::into_inner) = screen;
    }
}

fn open() -> Result<Speaker, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("there's no output")?;
    let supported = device
        .default_output_config()
        .map_err(|err| format!("the output says no format: {err}"))?;
    let config = supported.config();
    let rate = config.sample_rate;
    let playing = Playing::default();
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config, &playing),
        SampleFormat::F64 => build::<f64>(&device, config, &playing),
        SampleFormat::I16 => build::<i16>(&device, config, &playing),
        SampleFormat::I32 => build::<i32>(&device, config, &playing),
        SampleFormat::U16 => build::<u16>(&device, config, &playing),
        SampleFormat::U8 => build::<u8>(&device, config, &playing),
        SampleFormat::I8 => build::<i8>(&device, config, &playing),
        other => return Err(format!("the output takes {other:?}")),
    }
    .map_err(|err| format!("the output doesn't open: {err}"))?;
    stream
        .play()
        .map_err(|err| format!("the output doesn't play: {err}"))?;
    log::info!("plays sound at {rate} Hz");
    Ok(Speaker {
        rate,
        playing,
        _stream: Some(stream),
    })
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    playing: &Playing,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let rate = config.sample_rate;
    let playing = Arc::clone(playing);
    let mut stereo: Vec<f32> = Vec::new();
    device.build_output_stream::<T, _, _>(
        config,
        move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
            let frames = out.len() / channels;
            stereo.resize(frames * 2, 0.0);
            let timestamp = info.timestamp();
            let latency = timestamp
                .playback
                .checked_duration_since(timestamp.callback)
                .map_or(frames as f64 / f64::from(rate), |latency| {
                    latency.as_secs_f64()
                });
            let screen = playing
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            match screen {
                Some(screen) => screen.fill(&mut stereo, rate, latency, Instant::now()),
                None => stereo.fill(0.0),
            }
            for (frame, &pair) in out.chunks_exact_mut(channels).zip(stereo.as_chunks().0) {
                mix(frame, pair);
            }
        },
        |err| log::warn!("sound: {err}"),
        None,
    )
}

/// A stereo pair into a frame of the output's channels: one gets them
/// mixed, the rest silence.
fn mix<T: SizedSample + FromSample<f32>>(frame: &mut [T], [left, right]: [f32; 2]) {
    match frame {
        [one] => *one = T::from_sample((left + right) / 2.0),
        [first, second, rest @ ..] => {
            *first = T::from_sample(left);
            *second = T::from_sample(right);
            rest.fill(T::EQUILIBRIUM);
        }
        [] => {}
    }
}

#[cfg(test)]
#[path = "tests/speaker.rs"]
mod tests;
