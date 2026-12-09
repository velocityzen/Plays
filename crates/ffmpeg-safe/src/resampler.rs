//! A resampler that keeps the layout of the sound it takes. ffmpeg-next's
//! keeps a bare copy of the layout it's given, which, for one in an
//! uncommon order, points into the `Layout` lent it: this one keeps that
//! `Layout`, freed only after it.

use ffmpeg_next::software::resampling::{self, Delay};
use ffmpeg_next::util::format::Sample;
use ffmpeg_next::{ChannelLayout, Dictionary, ffi, frame};

use crate::Layout;

/// Sound resampled from one format, layout and rate to another.
pub struct Resampler {
    /// Dropped before the layout it was made with, and never lent out,
    /// as what it keeps of that layout points into it.
    context: resampling::Context,
    input: (Sample, Layout, u32),
}

impl Resampler {
    /// A resampler of sound in `input`'s format, layout and rate to
    /// `output`'s, set with `options`.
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

    /// The format, layout and rate it takes.
    pub fn input(&self) -> &(Sample, Layout, u32) {
        &self.input
    }

    /// The rate it gives.
    pub fn output_rate(&self) -> u32 {
        self.context.output().rate
    }

    /// What it holds still to give, if anything.
    pub fn delay(&self) -> Option<Delay> {
        self.context.delay()
    }

    /// `input` resampled into `output`.
    pub fn run(
        &mut self,
        input: &frame::Audio,
        output: &mut frame::Audio,
    ) -> Result<Option<Delay>, ffmpeg_next::Error> {
        self.context.run(input, output)
    }

    /// What it holds still, given into `output`.
    pub fn flush(
        &mut self,
        output: &mut frame::Audio,
    ) -> Result<Option<Delay>, ffmpeg_next::Error> {
        self.context.flush(output)
    }

    /// Its FFmpeg context, to tell one resampler from another.
    pub fn as_ptr(&self) -> *const ffi::SwrContext {
        // SAFETY: only the address is given.
        unsafe { self.context.as_ptr() }
    }

    /// Where the next sound it's given starts, in its units: a second is
    /// the input's rate times the output's. It pads up to it with silence,
    /// or drops what overlaps it, as it's set to.
    pub fn next_pts(&mut self, pts: i64) {
        // SAFETY: the context is open, and any time is one it takes.
        unsafe { ffi::swr_next_pts(self.context.as_mut_ptr(), pts) };
    }
}

#[cfg(test)]
#[path = "tests/resampler.rs"]
mod tests;
