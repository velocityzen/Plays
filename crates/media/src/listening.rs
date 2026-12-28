//! The decoding of the sound of a file as fast as it goes, to learn something
//! about it, not to play it.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, bail};
use ffmpeg::format::context::Input;
use ffmpeg::util::channel_layout::ChannelLayout;
use ffmpeg::util::format::Sample;
use ffmpeg::util::format::sample::Type;
use ffmpeg::{Dictionary, Packet, codec, frame, media};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{Layout, Resampler};

use crate::decoder::{MAX_DAMAGED, open_file};

/// The sound as it's heard: `f32`, its channels one after another.
const HEARD: Sample = Sample::F32(Type::Packed);

/// The longest a frame of a file's sound lasts, in seconds: longer, it's a
/// broken or hostile file's, which would take gigabytes to resample.
const LONGEST_FRAME: f64 = 10.0;

/// An audio stream of a file, decoded and mixed to one or two channels.
pub(crate) struct Listening {
    input: Input,
    stream: usize,
    time_base: f64,
    /// Where the stream starts in its timestamps, in seconds.
    start: f64,
    decoder: ffmpeg::decoder::Audio,
    decoded: frame::Audio,
    layout: ChannelLayout,
    rate: u32,
    resampler: Option<Resampler>,
}

impl Listening {
    /// Open the audio stream `stream` of the file at `path`, to hear it mixed
    /// to `layout` at `rate`, or at its own rate, or 48 kHz where the file
    /// doesn't say it.
    pub(crate) fn open(
        path: &Path,
        stream: usize,
        layout: ChannelLayout,
        rate: Option<u32>,
    ) -> Result<Self> {
        let mut input = open_file(path, Dictionary::new()).context("FFmpeg can't read it")?;
        let (time_base, start, parameters) = {
            let stream = input
                .stream(stream)
                .filter(|stream| stream.parameters().medium() == media::Type::Audio)
                .context("it has no such sound")?;
            let time_base = f64::from(stream.time_base());
            let start = match stream.start_time() {
                ffmpeg::ffi::AV_NOPTS_VALUE => 0.0,
                start => start as f64 * time_base,
            };
            (time_base, start, stream.parameters())
        };
        ffmpeg_safe::read_only(&mut input, stream);
        let decoder = codec::context::Context::from_parameters(parameters)?
            .decoder()
            .audio()
            .context("opening its decoder")?;
        let rate = rate.unwrap_or(match decoder.rate() {
            0 => 48_000,
            own => own,
        });
        Ok(Self {
            input,
            stream,
            time_base,
            start,
            decoder,
            decoded: frame::Audio::empty(),
            layout,
            rate,
            resampler: None,
        })
    }

    /// The rate it's heard at, in Hz.
    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }

    /// How long the file is, in seconds, if it says.
    pub(crate) fn duration(&self) -> Option<f64> {
        let duration = self.input.duration();
        (duration > 0).then(|| duration as f64 / f64::from(ffmpeg::ffi::AV_TIME_BASE))
    }

    /// Go on from around `seconds` into the sound.
    pub(crate) fn seek(&mut self, seconds: f64) -> Result<()> {
        let at = ((self.start + seconds) * f64::from(ffmpeg::ffi::AV_TIME_BASE)) as i64;
        self.input.seek(at, ..at)?;
        self.decoder.flush();
        self.resampler = None;
        Ok(())
    }

    /// Give `hear` each piece of the sound from here on, with where it starts
    /// in the file's timestamps, in seconds, if it says, until that has heard
    /// enough, or to the end: whether it went to the end. A packet it can't
    /// decode is passed over. Once `stop` is set, it's an error.
    pub(crate) fn hear(
        &mut self,
        stop: &AtomicBool,
        mut hear: impl FnMut(Option<f64>, &[f32]) -> ControlFlow<()>,
    ) -> Result<bool> {
        loop {
            if stop.load(Ordering::Relaxed) {
                bail!("no longer wanted");
            }
            let mut packet = Packet::empty();
            let ended = !reads_past_damage(|| packet.read(&mut self.input));
            if !ended && packet.stream() != self.stream {
                continue;
            }
            let sent = match ended {
                false => self.decoder.send_packet(&packet),
                true => self.decoder.send_eof(),
            };
            if let Err(err) = sent {
                log::debug!("passing over sound it can't decode: {err}");
            } else if self.hear_decoded(&mut hear)?.is_break() {
                return Ok(false);
            }
            if ended {
                return Ok(true);
            }
        }
    }

    fn hear_decoded(
        &mut self,
        hear: &mut impl FnMut(Option<f64>, &[f32]) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>> {
        while self.decoder.receive_frame(&mut self.decoded).is_ok() {
            let (rate, samples) = (self.decoded.rate(), self.decoded.samples());
            if rate == 0 || samples == 0 {
                continue;
            }
            if samples as f64 / f64::from(rate) > LONGEST_FRAME {
                bail!("a frame of {samples} samples at {rate} a second, too long to hear");
            }
            let input = (self.decoded.format(), Layout::of(&mut self.decoded), rate);
            if self.resampler.as_ref().is_none_or(|r| *r.input() != input) {
                let output = (HEARD, self.layout, self.rate);
                self.resampler = Some(Resampler::new(input, output, Dictionary::new())?);
            }
            let resampler = self.resampler.as_mut().expect("resampler was just made");
            let pending = resampler.delay().map_or(0, |d| d.output.max(0) as usize);
            let capacity = samples * self.rate as usize / rate as usize + pending + 64;
            let mut output = frame::Audio::new(HEARD, capacity, self.layout);
            resampler.run(&self.decoded, &mut output)?;
            let channels = self.layout.channels() as usize;
            let sound: Vec<f32> = output.data(0)[..output.samples() * channels * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| f32::from_ne_bytes(*bytes))
                .collect();
            let at = (self.decoded.timestamp()).map(|pts| pts as f64 * self.time_base);
            if hear(at, &sound).is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}

/// Whether `read` has a packet, tried again past what's damaged, as playing
/// does ([`MAX_DAMAGED`]): what's wrong with one packet isn't with those after
/// it, but a file that can't be read at all ends there.
fn reads_past_damage(mut read: impl FnMut() -> Result<(), ffmpeg::Error>) -> bool {
    (0..=MAX_DAMAGED)
        .find_map(|_| match read() {
            Ok(()) => Some(true),
            Err(ffmpeg::Error::InvalidData) => None,
            Err(_) => Some(false),
        })
        .unwrap_or(false)
}

#[cfg(test)]
#[path = "tests/listening.rs"]
mod tests;
