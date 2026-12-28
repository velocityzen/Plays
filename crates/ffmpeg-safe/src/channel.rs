//! One channel of a sound frame, on its own.

use std::slice;

use ffmpeg_next::{Error, ffi, frame};

/// Copies `frame` with only the sound of `channel`. All other channels are
/// silent.
///
/// `channel` is an index into the channels of the frame, for example from
/// [`Layout::center`](crate::Layout::center). The copy has the sample format,
/// the channel layout and the sample rate of `frame`.
///
/// # Errors
///
/// Returns an error if there is no memory for the copy, if `frame` holds no
/// sound, or if it has no such channel.
pub fn only_channel(frame: &frame::Audio, channel: usize) -> Result<frame::Audio, Error> {
    let mut copy = frame::Audio::empty();
    // SAFETY: both frames are valid, the copy's layout, format and buffers its
    // own to set. The planes of both are as long as `linesize[0]` or more, of
    // which the samples said take no more than `bytes` of `width` each.
    unsafe {
        let from = frame.as_ptr();
        let to = copy.as_mut_ptr();
        let layout = &(*from).ch_layout;
        let (Ok(channels), Ok(samples)) = (
            usize::try_from(layout.nb_channels),
            usize::try_from((*from).nb_samples),
        ) else {
            return Err(Error::InvalidData);
        };
        if channel >= channels || samples == 0 || (*from).extended_data.is_null() {
            return Err(Error::InvalidData);
        }
        (*to).format = (*from).format;
        (*to).nb_samples = (*from).nb_samples;
        (*to).sample_rate = (*from).sample_rate;
        checked(ffi::av_channel_layout_copy(&mut (*to).ch_layout, layout))?;
        checked(ffi::av_frame_get_buffer(to, 0))?;
        let format = ffi::AVSampleFormat::from(frame.format());
        checked(ffi::av_samples_set_silence(
            (*to).extended_data,
            0,
            (*to).nb_samples,
            layout.nb_channels,
            format,
        ))?;
        let width = usize::try_from(ffi::av_get_bytes_per_sample(format)).unwrap_or(0);
        // Interleaved, a frame's channels follow one another.
        let (plane, first, step) = match ffi::av_sample_fmt_is_planar(format) {
            0 => (0, channel, channels),
            _ => (channel, 0, 1),
        };
        let bytes = samples * step * width;
        let from = slice::from_raw_parts(*(*from).extended_data.add(plane), bytes);
        let to = slice::from_raw_parts_mut(*(*to).extended_data.add(plane), bytes);
        let one = |bytes: usize| bytes + first * width..bytes + (first + 1) * width;
        for at in (0..bytes).step_by((step * width).max(1)) {
            to[one(at)].copy_from_slice(&from[one(at)]);
        }
    }
    Ok(copy)
}

/// What FFmpeg says of a call, as an error if it's one.
fn checked(code: i32) -> Result<(), Error> {
    if code < 0 {
        return Err(Error::from(code));
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests/channel.rs"]
mod tests;
