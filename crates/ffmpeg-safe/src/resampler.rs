//! A resampler that owns the channel layout of its input.
//!
//! The resampler of `ffmpeg-next` keeps only a plain copy of the layout, which
//! can point to memory of the original [`Layout`].

use ffmpeg_next::software::resampling::{self, Delay};
use ffmpeg_next::util::format::Sample;
use ffmpeg_next::{ChannelLayout, Dictionary, ffi, frame};

use crate::Layout;

/// Converts sound from one sample format, channel layout and sample rate to
/// another.
pub struct Resampler {
    /// Dropped before the layout it was made with, and never lent out,
    /// as what it keeps of that layout points into it.
    context: resampling::Context,
    input: (Sample, Layout, u32),
}

impl Resampler {
    /// Creates a resampler.
    ///
    /// `input` and `output` each hold a sample format, a channel layout and a
    /// sample rate in hertz. `options` holds options of the FFmpeg library
    /// `libswresample`.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg does not support the conversion or one of
    /// the options.
    pub fn new(
        input: (Sample, Layout, u32),
        output: (Sample, ChannelLayout, u32),
        options: Dictionary,
    ) -> Result<Self, ffmpeg_next::Error> {
        #[expect(
            clippy::disallowed_methods,
            reason = "what it keeps of the layout is kept with the layout"
        )]
        let context = resampling::Context::get_with(
            input.0,
            input.1.lent(),
            input.2,
            output.0,
            output.1,
            output.2,
            options,
        )?;
        Ok(Self { context, input })
    }

    /// Returns the sample format, the channel layout and the sample rate of
    /// the input.
    pub fn input(&self) -> &(Sample, Layout, u32) {
        &self.input
    }

    /// Returns the sample rate of the output, in hertz.
    pub fn output_rate(&self) -> u32 {
        self.context.output().rate
    }

    /// Returns the amount of sound that the resampler still holds, or `None`
    /// if it holds nothing.
    pub fn delay(&self) -> Option<Delay> {
        self.context.delay()
    }

    /// Converts the samples of `input` and writes them to `output`.
    ///
    /// If `output` is empty, FFmpeg allocates it. Returns the amount of sound
    /// that the resampler still holds, or `None` if it holds nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if `input` or `output` does not have the format,
    /// layout and rate that the resampler was created with.
    pub fn run(
        &mut self,
        input: &frame::Audio,
        output: &mut frame::Audio,
    ) -> Result<Option<Delay>, ffmpeg_next::Error> {
        self.context.run(input, output)
    }

    /// Writes sound that the resampler still holds to `output`. Use it after
    /// the last input.
    ///
    /// `output` must have the sample format and the channel layout of the
    /// output. Returns the amount of sound that the resampler still holds, or
    /// `None` if it holds nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if FFmpeg cannot write to `output`.
    pub fn flush(
        &mut self,
        output: &mut frame::Audio,
    ) -> Result<Option<Delay>, ffmpeg_next::Error> {
        self.context.flush(output)
    }

    /// Returns the address of the FFmpeg context. Use it only to compare
    /// resamplers, because the context belongs to this value.
    pub fn as_ptr(&self) -> *const ffi::SwrContext {
        // SAFETY: only the address is given.
        unsafe { self.context.as_ptr() }
    }

    /// Sets the time at which the next input starts.
    ///
    /// The unit is 1 / (input rate × output rate) seconds. Depending on its
    /// options, the resampler fills a gap before that time with silence, and
    /// drops input that overlaps earlier sound.
    pub fn set_next_pts(&mut self, pts: i64) {
        // SAFETY: the context is open, and any time is one it takes.
        unsafe { ffi::swr_next_pts(self.context.as_mut_ptr(), pts) };
    }
}

#[cfg(test)]
#[path = "tests/resampler.rs"]
mod tests;
