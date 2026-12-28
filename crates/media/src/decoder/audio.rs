//! Decodes audio packets.
//!
//! The sound is resampled to interleaved stereo `f32` at the sample rate of
//! the mixer, and then goes into the audio source of the player. The dialogue
//! boost adds more of the center channel to it.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use effects::Pauses;
use ffmpeg::util::{channel_layout::ChannelLayout, format::Sample};
use ffmpeg::{Dictionary, Packet, codec, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{Layout, Resampler};

use super::center::Center;
use super::{Session, StreamInfo, codec_name};
use crate::audio::{AudioChunk, AudioSource, SOURCE_CHANNELS};
use crate::tempo::MAX_SPEED;

/// Decoded audio kept ahead of the playhead.
const AUDIO_QUEUE_SECONDS: f64 = 0.75;
/// The least the decode thread waits for the mixer to make room for more
/// sound: about a callback's worth, should the mixer stop taking it.
const AUDIO_ROOM_WAIT: Duration = Duration::from_millis(10);
/// A gap in the sound's timestamps longer than this, in seconds, plays as
/// silence, so the clock, which follows the sound, doesn't jump the
/// picture over it.
const GAP: f64 = 0.1;
/// The most silence a gap plays as, in seconds: the clock jumps the rest.
const MAX_SILENCE: f64 = 10.0;
/// The fewest samples a second sound can have to play. Telephones take
/// 8000; fewer than this is a broken or hostile file, a frame of which,
/// resampled, would take gigabytes.
const MIN_RATE: u32 = 1000;
/// The longest a frame of sound lasts, in seconds. A longer one is from a
/// broken or hostile file, and resampled whole, as it is, would take
/// gigabytes; a block of a second or so is as long as files give.
const LONGEST_FRAME: f64 = 10.0;

pub(super) struct AudioDecoder {
    pub(super) index: usize,
    pub(super) decoder: ffmpeg::decoder::Audio,
    source: Arc<AudioSource>,
    pub(super) time_base: f64,
    resampler: Option<Resampler>,
    /// The center channel of what goes through the resampler, if it has one.
    center: Option<Center>,
    /// Finds its pauses, which play faster if they're to be skipped.
    pauses: Pauses,
    decoded: frame::Audio,
    next_pts: Option<f64>,
    /// Its sound is due from where playing started, or a seek went, so a
    /// gap before its first plays as silence: not when where the media
    /// starts isn't known, nor for a track picked as a live stream plays.
    pub(super) due_from_the_start: bool,
    /// Its sound comes from a file of its own, whose times are the
    /// video's, from where that starts.
    pub(super) from_file: bool,
    pub(super) finished: bool,
}

const OUTPUT_FORMAT: Sample = Sample::F32(ffmpeg::util::format::sample::Type::Packed);

impl AudioDecoder {
    pub(super) fn new(stream: &StreamInfo, source: Arc<AudioSource>) -> Result<Self> {
        let context = codec::context::Context::from_parameters(stream.parameters.clone())?;
        let decoder = context
            .decoder()
            .audio()
            .context("opening the audio decoder")?;
        let rate = decoder.rate();
        // Not yet known is learned from the first frame.
        if rate != 0 && rate < MIN_RATE {
            bail!("its sound has {rate} samples a second, too few to play");
        }
        Ok(Self {
            index: stream.index,
            decoder,
            source,
            time_base: f64::from(stream.time_base),
            resampler: None,
            center: None,
            pauses: Pauses::new(),
            decoded: frame::Audio::empty(),
            next_pts: None,
            due_from_the_start: false,
            from_file: false,
            finished: false,
        })
    }

    pub(super) fn codec_name(&self) -> String {
        codec_name(self.decoder.id())
    }

    /// How fast it plays.
    fn speed(&self) -> f64 {
        f64::from(self.source.speed.load())
    }

    /// How much of its sound is kept queued, in seconds: as much as plays for
    /// as long at its speed, faster or not, and in its pauses.
    fn ahead(&self) -> f64 {
        let fastest = if self.source.effects().skip_silence {
            MAX_SPEED
        } else {
            self.speed().max(1.0)
        };
        AUDIO_QUEUE_SECONDS * fastest
    }

    /// Whether there's room for more.
    pub(super) fn has_room(&self) -> bool {
        self.source.queued().1 < self.ahead()
    }

    /// How soon the mixer, playing, makes room for more.
    pub(super) fn until_room(&self) -> Option<Duration> {
        if !self.source.playing.load(Ordering::Relaxed) {
            return None;
        }
        let over = (self.source.queued().1 - self.ahead()) / self.speed();
        Some(Duration::from_secs_f64(over.max(0.0)).max(AUDIO_ROOM_WAIT))
    }

    /// Where its times start: a file of its own's where the video's do.
    fn start(&self, session: &Session) -> f64 {
        if self.from_file {
            0.0
        } else {
            session.start_offset()
        }
    }

    pub(super) fn reset(&mut self) {
        self.decoder.flush();
        self.resampler = None;
        self.center = None;
        self.next_pts = None;
        self.due_from_the_start = true;
        self.finished = false;
    }

    pub(super) fn decode(&mut self, packet: &Packet, session: &Session) {
        if let Err(err) = self.decoder.send_packet(packet) {
            log::debug!("audio decode error: {err}");
        }
        self.drain(session);
    }

    /// Queue all the sound left of its file, which ends: what the decoder
    /// holds, and then what the resampler does, the last of it.
    pub(super) fn finish(&mut self, session: &Session) {
        let _ = self.decoder.send_eof();
        self.drain(session);
        self.flush(session);
        self.finished = true;
        session.shared.set_audio_finished(session.serial);
    }

    fn drain(&mut self, session: &Session) {
        while self.decoder.receive_frame(&mut self.decoded).is_ok() {
            if let Err(err) = self.process(session) {
                log::warn!("audio conversion failed: {err:#}");
            }
        }
    }

    fn process(&mut self, session: &Session) -> Result<()> {
        let out_rate = self.source.sample_rate();
        let in_rate = self.decoded.rate();
        if in_rate < MIN_RATE {
            bail!("sound with {in_rate} samples a second, too few to play");
        }
        let in_samples = self.decoded.samples();
        if in_samples == 0 {
            return Ok(());
        }
        if in_samples as f64 / f64::from(in_rate) > LONGEST_FRAME {
            bail!("a frame of {in_samples} samples at {in_rate} a second, too long to play");
        }

        let input = (
            self.decoded.format(),
            Layout::of(&mut self.decoded),
            in_rate,
        );
        // Rebuilt for a new input format, or a new output rate (the mixer's
        // for another device).
        if self
            .resampler
            .as_ref()
            .is_none_or(|r| *r.input() != input || r.output_rate() != out_rate)
        {
            let output = (OUTPUT_FORMAT, ChannelLayout::STEREO, out_rate);
            let same = (input.0, Layout::of(&mut self.decoded), in_rate);
            self.center = Center::new(same, output)?;
            self.resampler = Some(Resampler::new(input, output, Dictionary::new())?);
        }

        let pts = self
            .decoded
            .timestamp()
            .map(|ts| ts as f64 * self.time_base - self.start(session))
            .or(self.next_pts)
            .unwrap_or(0.0);
        let due = self.next_pts.or_else(|| {
            self.due_from_the_start
                .then(|| session.seek_target.unwrap_or(0.0))
        });
        self.next_pts = Some(pts + in_samples as f64 / in_rate as f64);
        if let Some(due) = due
            && pts - due > GAP
        {
            let silence = ((pts - due).min(MAX_SILENCE) * f64::from(out_rate)) as usize;
            let silence = vec![0.0; silence * SOURCE_CHANNELS];
            self.push(due, silence, false, out_rate, session);
        }

        let resampler = self.resampler.as_mut().expect("resampler was just created");
        let mut samples = resampled(resampler, &self.decoded)?;
        let boosted = match &mut self.center {
            Some(center) => center.boost(
                &self.decoded,
                &mut samples,
                self.source.effects().dialogue_boost,
            )?,
            None => false,
        };
        self.push(pts, samples, boosted, out_rate, session);
        Ok(())
    }

    /// Queue what the resampler holds back, as the sound ends: the last
    /// samples it was given, which it gives only once it has those after
    /// them. Unheard, the sound would stop short of its end, and the next
    /// file's, run into, would jump from there. Its resampler is let go of
    /// then, done.
    fn flush(&mut self, session: &Session) {
        let Some(mut resampler) = self.resampler.take() else {
            return;
        };
        let center = self.center.take();
        if resampler.delay().is_none() {
            return;
        }
        let rate = resampler.output_rate();
        let last = flushed(&mut resampler).and_then(|mut samples| {
            let boosted = match center {
                Some(mut center) => center.finish(&mut samples)?,
                None => false,
            };
            Ok((samples, boosted))
        });
        match last {
            Ok((samples, boosted)) => {
                // It ends where the sound it was given does.
                let end = self.next_pts.unwrap_or(0.0);
                let pts = end - (samples.len() / SOURCE_CHANNELS) as f64 / f64::from(rate);
                self.push(pts, samples, boosted, rate, session);
            }
            Err(err) => log::warn!("audio conversion failed at its end: {err:#}"),
        }
    }

    /// Queue `samples`, with more of their center in them if `boosted`, at
    /// `rate` from `pts`, but for what's before where the last seek went.
    fn push(
        &mut self,
        mut pts: f64,
        mut samples: Vec<f32>,
        boosted: bool,
        rate: u32,
        session: &Session,
    ) {
        if let Some(target) = session.seek_target
            && pts < target
        {
            let frames = samples.len() / SOURCE_CHANNELS;
            let skip = (((target - pts) * f64::from(rate)) as usize).min(frames);
            samples.drain(..skip * SOURCE_CHANNELS);
            pts += skip as f64 / f64::from(rate);
        }
        if !samples.is_empty() {
            let mut pauses = self.pauses.hear(pts, &samples, rate);
            // A live stream comes no faster than it plays.
            if !pauses.is_empty() && session.shared.info().is_some_and(|info| info.live) {
                pauses.clear();
            }
            self.source.push(AudioChunk {
                pts,
                samples,
                pos: 0,
                rate,
                boosted,
                pauses,
            });
        }
    }
}

/// What `resampler`, which mixes down to stereo, makes of `frame`.
pub(super) fn resampled(resampler: &mut Resampler, frame: &frame::Audio) -> Result<Vec<f32>> {
    let (from, to) = (resampler.input().2, resampler.output_rate());
    // Leave room for everything the resampler may still be holding.
    let pending = resampler.delay().map_or(0, |d| d.output.max(0) as usize);
    let capacity = frame.samples() * to as usize / from as usize + pending + 64;
    let mut output = frame::Audio::new(OUTPUT_FORMAT, capacity, ChannelLayout::STEREO);
    resampler.run(frame, &mut output)?;
    Ok(samples(&output))
}

/// What `resampler` still holds of the sound it was given, which ends: none if
/// it holds nothing.
pub(super) fn flushed(resampler: &mut Resampler) -> Result<Vec<f32>> {
    let Some(delay) = resampler.delay() else {
        return Ok(Vec::new());
    };
    let capacity = delay.output.max(0) as usize + 64;
    let mut output = frame::Audio::new(OUTPUT_FORMAT, capacity, ChannelLayout::STEREO);
    resampler.flush(&mut output)?;
    Ok(samples(&output))
}

/// The samples `output`, resampled, holds: interleaved stereo.
fn samples(output: &frame::Audio) -> Vec<f32> {
    let bytes = &output.data(0)[..output.samples() * SOURCE_CHANNELS * 4];
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_ne_bytes(*b))
        .collect()
}

#[cfg(test)]
#[path = "tests/audio.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "tests/audio_properties.rs"]
mod properties;
