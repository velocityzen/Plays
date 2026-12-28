//! The sound effects of a cast: the same ones, in the same order, as a player
//! on this computer has.
//!
//! The effects work between the resampler and the encoder, on the channels that
//! the device gets. A surround sound thus stays one.

use effects::{ChainOf, DialogueBoost, Effects, MAX_FEED, Shape, loudness_gain};
use ffmpeg::format::Sample;
use ffmpeg::format::sample::Type;
use ffmpeg::{ChannelLayout, Dictionary, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::{Layout, Resampler, only_channel};

use crate::Error;
use crate::media::AudioInfo;

/// The samples that the effects work on.
pub(crate) const FORMAT: Sample = Sample::F32(Type::Packed);
/// How long before a job starts its effects hear the sound, in seconds: a
/// little longer than night mode takes to turn quiet sound up again.
const WARM_UP: f64 = 0.5;
/// The most channels that the effects work on.
const MAX_CHANNELS: u16 = 8;

/// The effects that the server applies to the sound of a cast.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SoundEffects {
    /// Whether the center channel is louder.
    pub dialogue_boost: bool,
    /// All that the chain of effects does.
    pub shape: Shape,
}

impl SoundEffects {
    /// Returns the effects of `asked` that change this sound, or `None` if none
    /// does.
    ///
    /// `loudness` is the loudness of the sound in LUFS, if it is known. The
    /// device plays pauses as long as they are, because its position goes by
    /// the media.
    pub(crate) fn of(asked: Effects, loudness: Option<f32>, info: &AudioInfo) -> Option<Self> {
        let dialogue_boost = asked.dialogue_boost && info.center;
        let loudness = loudness.filter(|_| asked.same_loudness);
        let shape = Shape {
            loudness: loudness.map_or(1.0, loudness_gain),
            night_mode: asked.night_mode,
            bands: asked.equalizer.heard(),
            too_loud: dialogue_boost,
            ..Shape::default()
        };
        (shape != Shape::default()).then_some(Self {
            dialogue_boost,
            shape,
        })
    }

    /// These effects for sound mixed down to fewer channels. Channels that are
    /// loud together can be past full scale in the mix, so it is limited.
    pub(crate) fn mixed_down(mut self) -> Self {
        self.shape.too_loud = true;
        self
    }

    /// How much of the sound before a job these effects go by, in seconds.
    ///
    /// Night mode, the equalizer and the limiter remember what they heard. Told
    /// this much of it, the sound of a job goes on from the one before it
    /// without a jump.
    pub(crate) fn warm_up(&self) -> f64 {
        if self.shape.is_plain() { 0.0 } else { WARM_UP }
    }
}

/// The effects at work on one sound.
pub(crate) struct Sound {
    shape: Shape,
    channels: usize,
    chain: Box<dyn Chained>,
    boost: Option<DialogueBoost>,
    /// What the center of the sound gives in the mix. It is made with each
    /// resampler that mixes.
    center: Option<Center>,
    /// From the samples of the chain to those of the encoder, which are of this
    /// format.
    converter: Resampler,
    format: Sample,
}

/// The center channel, resampled as all of the channels are, so that it is in
/// time with them.
struct Center {
    channel: usize,
    resampler: Resampler,
}

impl Sound {
    /// Returns `effects` for a sound with these channels and this sample rate,
    /// which the encoder takes in `format`.
    pub(crate) fn new(
        effects: &SoundEffects,
        (format, channels, rate): (Sample, u16, u32),
    ) -> Result<Self, Error> {
        let chain = chain(channels, rate)
            .ok_or_else(|| Error::Unsupported(format!("effects on {channels} channels")))?;
        let mixed = (FORMAT, Layout::usual(channels), rate);
        let output = (format, layout(usize::from(channels)), rate);
        let converter = Resampler::new(mixed, output, Dictionary::new()).map_err(failed)?;
        let boost = effects.dialogue_boost.then(|| {
            let mut boost = DialogueBoost::new(rate, usize::from(channels));
            boost.turn(true);
            boost
        });
        Ok(Self {
            shape: effects.shape,
            channels: usize::from(channels),
            chain,
            boost,
            center: None,
            converter,
            format,
        })
    }

    /// Another resampler mixes from now on. `made` makes one like it.
    pub(crate) fn mixed_by(
        &mut self,
        center: Option<usize>,
        made: impl FnOnce() -> Result<Resampler, Error>,
    ) -> Result<(), Error> {
        self.center = match center.filter(|_| self.boost.is_some()) {
            Some(channel) => Some(Center {
                channel,
                resampler: made()?,
            }),
            None => None,
        };
        Ok(())
    }

    /// Returns how many frames it took and still holds.
    pub(crate) fn held(&self) -> usize {
        self.chain.held()
    }

    /// Returns the sound that is ready for the encoder once `mix` was taken in,
    /// which `decoded` was mixed to. `pts` is the time of `decoded`, as the
    /// resampler takes it.
    pub(crate) fn apply(
        &mut self,
        decoded: &frame::Audio,
        pts: i64,
        mix: &frame::Audio,
    ) -> Result<frame::Audio, Error> {
        let mut samples = samples(mix, self.channels);
        if let (Some(boost), Some(center)) = (&mut self.boost, &mut self.center) {
            let only = only_channel(decoded, center.channel).map_err(failed)?;
            center.resampler.set_next_pts(pts);
            let mut part = part_of(mix, self.channels);
            center.resampler.run(&only, &mut part).map_err(failed)?;
            boost.add(&mut samples, &self::samples(&part, self.channels));
        }
        let mut ready = Vec::new();
        self.chain.pass(&samples, &self.shape, &mut ready);
        self.converted(&ready)
    }

    /// As `apply`, for the last sound of the resampler, which held it back. No
    /// more comes from it, so all is ready.
    pub(crate) fn finish(&mut self, mix: Option<&frame::Audio>) -> Result<frame::Audio, Error> {
        let mut ready = Vec::new();
        let center = self.center.take();
        if let Some(mix) = mix {
            let mut samples = samples(mix, self.channels);
            if let (Some(boost), Some(mut center)) = (&mut self.boost, center) {
                let mut part = part_of(mix, self.channels);
                center.resampler.flush(&mut part).map_err(failed)?;
                boost.add(&mut samples, &self::samples(&part, self.channels));
            }
            self.chain.pass(&samples, &self.shape, &mut ready);
        }
        self.chain.end(&mut ready);
        self.converted(&ready)
    }

    /// `samples` as the encoder takes them.
    fn converted(&mut self, samples: &[f32]) -> Result<frame::Audio, Error> {
        let frames = samples.len() / self.channels;
        if frames == 0 {
            return Ok(frame::Audio::empty());
        }
        let layout = layout(self.channels);
        let mut from = frame::Audio::new(FORMAT, frames, layout);
        from.set_rate(self.converter.output_rate());
        from.data_mut(0)[..samples.len() * 4].copy_from_slice(bytemuck::cast_slice(samples));
        let mut to = frame::Audio::new(self.format, frames, layout);
        self.converter.run(&from, &mut to).map_err(failed)?;
        Ok(to)
    }
}

/// An empty frame for as much of the center as `mix` holds.
fn part_of(mix: &frame::Audio, channels: usize) -> frame::Audio {
    frame::Audio::new(FORMAT, mix.samples() + 64, layout(channels))
}

/// The usual layout of so many channels.
fn layout(channels: usize) -> ChannelLayout {
    ChannelLayout::default(channels as i32)
}

fn failed(err: ffmpeg::Error) -> Error {
    Error::Encode(format!("sound effects: {err}"))
}

/// The interleaved samples of `frame`, which is in `FORMAT`.
fn samples(frame: &frame::Audio, channels: usize) -> Vec<f32> {
    let count = frame.samples() * channels;
    if count == 0 {
        return Vec::new();
    }
    let (samples, _) = frame.data(0)[..count * 4].as_chunks::<4>();
    samples.iter().map(|b| f32::from_ne_bytes(*b)).collect()
}

/// A chain for a number of channels that is known only when it runs.
trait Chained: Send {
    /// Takes in all of `sound`, and adds what is ready to `ready`.
    fn pass(&mut self, sound: &[f32], shape: &Shape, ready: &mut Vec<f32>);
    /// Adds all that is left to `ready`.
    fn end(&mut self, ready: &mut Vec<f32>);
    /// How many frames it took and did not give yet.
    fn held(&self) -> usize;
}

impl<const N: usize> Chained for ChainOf<N> {
    fn pass(&mut self, sound: &[f32], shape: &Shape, ready: &mut Vec<f32>) {
        for part in sound.chunks(MAX_FEED * N) {
            self.feed(part, shape);
            take(self, ready);
        }
    }

    fn end(&mut self, ready: &mut Vec<f32>) {
        self.finish();
        take(self, ready);
    }

    fn held(&self) -> usize {
        Self::held(self)
    }
}

fn take<const N: usize>(chain: &mut ChainOf<N>, ready: &mut Vec<f32>) {
    let from = ready.len();
    ready.resize(from + chain.ready() * N, 0.0);
    chain.add_into(&mut ready[from..]);
}

/// A chain for sound with this many channels; none for more than there are.
fn chain(channels: u16, rate: u32) -> Option<Box<dyn Chained>> {
    Some(match channels {
        1 => Box::new(ChainOf::<1>::new(rate)),
        2 => Box::new(ChainOf::<2>::new(rate)),
        3 => Box::new(ChainOf::<3>::new(rate)),
        4 => Box::new(ChainOf::<4>::new(rate)),
        5 => Box::new(ChainOf::<5>::new(rate)),
        6 => Box::new(ChainOf::<6>::new(rate)),
        7 => Box::new(ChainOf::<7>::new(rate)),
        MAX_CHANNELS => Box::new(ChainOf::<8>::new(rate)),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "tests/sound.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/sound_properties.rs"]
mod properties;
