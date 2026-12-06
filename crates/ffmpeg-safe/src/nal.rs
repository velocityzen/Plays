//! H.264's and HEVC's NAL units, and a stream's extradata, which holds them
//! in Annex B or a record of them (avcC, hvcC).

use std::ffi::c_int;
use std::ptr;

use ffmpeg_next::{codec, ffi};

/// `parameters`' extradata, empty where they have none.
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

/// `parameters` with `data` for their extradata, in place of what they
/// had: a clone, leaving them as they are, as a stream's are its own and
/// what `extradata` gives of them is borrowed. None where FFmpeg can't hold
/// that much.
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

/// The NAL units of an Annex B byte stream, without their start codes, or
/// the zeros before one (a 4-byte start code's).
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
