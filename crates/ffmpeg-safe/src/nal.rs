//! The NAL units of H.264 and HEVC video, and the extradata of a stream.
//!
//! A NAL unit is the smallest separate part of such a video. The extradata
//! holds the units that a decoder needs before the first picture. It has one
//! of two forms: the Annex B byte stream, or a configuration record (`avcC` or
//! `hvcC`).

use std::ffi::c_int;
use std::ptr;

use ffmpeg_next::{codec, ffi};

/// Returns the extradata of a stream, which is the setup data for its decoder.
/// It is empty if the stream has none.
pub fn extradata(parameters: &codec::Parameters) -> &[u8] {
    // SAFETY: the parameters own `extradata_size` bytes of extradata while
    // they are borrowed.
    unsafe {
        let raw = parameters.as_ptr();
        let (data, size) = ((*raw).extradata, (*raw).extradata_size);
        match usize::try_from(size) {
            Ok(size) if !data.is_null() && size > 0 => std::slice::from_raw_parts(data, size),
            _ => &[],
        }
    }
}

/// Returns a copy of `parameters` that has `data` as its extradata.
///
/// `parameters` does not change. Returns `None` if the data is too large for
/// FFmpeg, or if there is no memory for it.
pub fn with_extradata(parameters: &codec::Parameters, data: &[u8]) -> Option<codec::Parameters> {
    let size = c_int::try_from(data.len()).ok()?;
    let padding = ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize;
    let mut own = parameters.clone();
    // SAFETY: the clone's extradata is FFmpeg's, the clone's alone to free,
    // and nothing borrows it; it's replaced by a buffer of FFmpeg's as big
    // as the bytes and the zeroed padding FFmpeg reads past them.
    unsafe {
        let copy = ffi::av_mallocz(data.len() + padding).cast::<u8>();
        if copy.is_null() {
            return None;
        }
        ptr::copy_nonoverlapping(data.as_ptr(), copy, data.len());
        let raw = own.as_mut_ptr();
        ffi::av_freep((&raw mut (*raw).extradata).cast());
        (*raw).extradata = copy;
        (*raw).extradata_size = size;
    }
    Some(own)
}

/// Returns the NAL units of an Annex B byte stream.
///
/// The units do not include their start codes or the zeros before the next
/// start code.
pub fn nal_units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut index = 0;
    while index + 3 <= data.len() {
        if data[index..index + 3] == [0, 0, 1] {
            starts.push(index + 3);
            index += 3;
        } else {
            index += 1;
        }
    }
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&next| {
            let mut end = next - 3;
            while end > 0 && data[end - 1] == 0 {
                end -= 1;
            }
            end
        })
        .chain([data.len()])
        .collect();
    starts
        .into_iter()
        .zip(ends)
        .map(move |(start, end)| &data[start..end.max(start)])
}

#[cfg(test)]
#[path = "tests/nal.rs"]
mod tests;
