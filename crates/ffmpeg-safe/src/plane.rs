//! The planes of a video frame, as slices with checked sizes.
//!
//! A plane holds one component of the picture, or several interleaved ones.
//! `ffmpeg-next` computes the wrong size if the rows are stored from bottom to
//! top, or if the picture is cropped. The slice can then reach past the memory
//! of the frame.

use std::{ptr, slice};

use ffmpeg_next::{ffi, frame};

/// Returns the bytes of a plane, and its stride.
///
/// The stride is the number of bytes from the start of one row to the start of
/// the next. The last row ends where the picture ends, so it can be shorter
/// than the stride.
///
/// Returns `None` if the frame does not have this plane, or if [`bottom_up`]
/// returns `true` for it. It also returns `None` for frames on a hardware
/// surface and for the palette of a frame.
pub fn plane(frame: &frame::Video, index: usize) -> Option<(&[u8], usize)> {
    let (length, stride) = extent(frame, index)?;
    // SAFETY: `extent` found the plane's start, and by FFmpeg's own sums
    // its rows, within the frame's pictures, borrowed with it.
    let data = unsafe { slice::from_raw_parts((*frame.as_ptr()).data[index], length) };
    Some((data, stride))
}

/// Returns the bytes of a plane for writing, and its stride.
///
/// If the frame shares its memory with another frame, this function first
/// copies the picture, so that the other frame does not change.
///
/// Returns `None` in the same cases as [`plane()`], and if there is no memory
/// for the copy.
pub fn plane_mut(frame: &mut frame::Video, index: usize) -> Option<(&mut [u8], usize)> {
    extent(frame, index)?;
    // SAFETY: the frame is valid and borrowed mutably; FFmpeg copies its
    // pictures if another frame refers to them too.
    if unsafe { ffi::av_frame_make_writable(frame.as_mut_ptr()) } < 0 {
        return None;
    }
    let (length, stride) = extent(frame, index)?;
    // SAFETY: as in `plane`; the pictures are this frame's alone, and
    // borrowed mutably with it.
    let data = unsafe { slice::from_raw_parts_mut((*frame.as_mut_ptr()).data[index], length) };
    Some((data, stride))
}

/// Returns the first `N` planes for writing, each with its stride.
///
/// If the frame shares its memory with another frame, this function first
/// copies the picture, so that the other frame does not change.
///
/// Returns `None` if [`plane_mut`] returns `None` for one of the planes, or if
/// two planes overlap.
pub fn planes_mut<const N: usize>(frame: &mut frame::Video) -> Option<[(&mut [u8], usize); N]> {
    for index in 0..N {
        extent(frame, index)?;
    }
    // SAFETY: as in `plane_mut`.
    if unsafe { ffi::av_frame_make_writable(frame.as_mut_ptr()) } < 0 {
        return None;
    }
    let mut spans = [(ptr::null_mut(), 0, 0); N];
    for (index, span) in spans.iter_mut().enumerate() {
        let (length, stride) = extent(frame, index)?;
        // SAFETY: the frame is valid and borrowed mutably; its plane's
        // start, read.
        let start: *mut u8 = unsafe { (*frame.as_mut_ptr()).data[index] };
        *span = (start, length, stride);
    }
    let end = |(start, length, _): (*mut u8, usize, usize)| start.addr().checked_add(length);
    for (index, &span) in spans.iter().enumerate() {
        let apart = |other: &(*mut u8, usize, usize)| {
            end(span).is_some_and(|end| end <= other.0.addr())
                || end(*other).is_some_and(|end| end <= span.0.addr())
        };
        if !spans[index + 1..].iter().all(apart) {
            return None;
        }
    }
    Some(spans.map(|(start, length, stride)| {
        // SAFETY: as in `plane_mut`, each plane's bytes apart from the
        // others', as checked, so no two slices share any.
        let data = unsafe { slice::from_raw_parts_mut(start, length) };
        (data, stride)
    }))
}

/// Returns `true` if the frame stores the rows of a plane from bottom to top,
/// which means that the plane has a negative stride.
///
/// [`plane()`] does not support such frames. Convert them with the software
/// scaler of FFmpeg first.
pub fn bottom_up(frame: &frame::Video) -> bool {
    // SAFETY: the frame is valid while borrowed, its linesizes numbers.
    let linesizes = unsafe { (*frame.as_ptr()).linesize };
    linesizes[..4].iter().any(|&linesize| linesize < 0)
}

/// Returns `true` if the pixels of the frame have an alpha channel.
///
/// For a frame on a hardware surface, this describes the format that the
/// surface is copied to. The alpha values of a palette do not count.
pub fn has_alpha(frame: &frame::Video) -> bool {
    alpha_depth(frame).is_some()
}

/// Returns the number of bits of each alpha value.
///
/// Returns `None` if [`has_alpha`] returns `false` for the frame.
pub fn alpha_depth(frame: &frame::Video) -> Option<u8> {
    let descriptor = descriptor(frame)?;
    let flags = |flag: i32| descriptor.flags & flag as u64 != 0;
    if !flags(ffi::AV_PIX_FMT_FLAG_ALPHA) || flags(ffi::AV_PIX_FMT_FLAG_PAL) {
        return None;
    }
    // Alpha is a format's last component.
    let last = usize::from(descriptor.nb_components).checked_sub(1)?;
    u8::try_from(descriptor.comp.get(last)?.depth).ok()
}

/// Returns the number of bits of each sample of the first component, which is
/// luma or red. Examples are 10 for ProRes 422 and 8 for NV12.
///
/// For a frame on a hardware surface, this describes the format that the
/// surface is copied to. Returns `None` if FFmpeg does not know the format.
pub fn depth(frame: &frame::Video) -> Option<u8> {
    u8::try_from(descriptor(frame)?.comp.first()?.depth).ok()
}

/// Returns `true` if the frame has 4:2:0 chroma, such as NV12 and P010.
///
/// In 4:2:0, each chroma component has half the width and half the height of
/// the luma. For a frame on a hardware surface, this describes the format that
/// the surface is copied to.
pub fn is_420(frame: &frame::Video) -> bool {
    descriptor(frame).is_some_and(|descriptor| {
        descriptor.nb_components >= 3
            && descriptor.flags & ffi::AV_PIX_FMT_FLAG_RGB as u64 == 0
            && (descriptor.log2_chroma_w, descriptor.log2_chroma_h) == (1, 1)
    })
}

/// The descriptor of `frame`'s format, or, for one kept on a hardware
/// surface, of the format its surfaces copy back to.
fn descriptor(frame: &frame::Video) -> Option<&'static ffi::AVPixFmtDescriptor> {
    // SAFETY: the frame is valid while borrowed. A hardware frame's frames
    // context is an AVHWFramesContext, which the frame keeps alive. The
    // format is read as the number it is, and made a pixel format only
    // where FFmpeg has one by that number. Descriptors are FFmpeg's static
    // table.
    unsafe {
        let raw = frame.as_ptr();
        let format = if (*raw).hw_frames_ctx.is_null() {
            (*raw).format
        } else {
            let frames = (*(*raw).hw_frames_ctx)
                .data
                .cast::<ffi::AVHWFramesContext>();
            (*frames).sw_format as i32
        };
        if !(0..ffi::AVPixelFormat::AV_PIX_FMT_NB as i32).contains(&format) {
            return None;
        }
        let format = std::mem::transmute::<i32, ffi::AVPixelFormat>(format);
        ffi::av_pix_fmt_desc_get(format).as_ref()
    }
}

/// Plane `index`'s length in bytes, to the end of its last row's picture,
/// and its stride.
fn extent(frame: &frame::Video, index: usize) -> Option<(usize, usize)> {
    if index >= 4 {
        return None;
    }
    // SAFETY: the frame is valid while borrowed. Its format is read as the
    // number it is, and made a pixel format only where FFmpeg has one by
    // that number; FFmpeg writes four numbers into each array.
    unsafe {
        let raw = frame.as_ptr();
        if (*raw).data[index].is_null() {
            return None;
        }
        let stride = usize::try_from((*raw).linesize[index]).ok()?;
        let format = (*raw).format;
        if !(0..ffi::AVPixelFormat::AV_PIX_FMT_NB as i32).contains(&format) {
            return None;
        }
        let format = std::mem::transmute::<i32, ffi::AVPixelFormat>(format);
        // The bytes a row of the picture takes in each plane, then each
        // plane's rows of them: FFmpeg's sums, which refuse hardware
        // surfaces.
        let mut row = [0; 4];
        if ffi::av_image_fill_linesizes(row.as_mut_ptr(), format, (*raw).width) < 0 {
            return None;
        }
        let rows = row.map(|bytes| bytes as isize);
        let mut sizes = [0; 4];
        if ffi::av_image_fill_plane_sizes(sizes.as_mut_ptr(), format, (*raw).height, rows.as_ptr())
            < 0
        {
            return None;
        }
        let row = usize::try_from(row[index]).ok().filter(|&row| row > 0)?;
        let size = sizes[index];
        if size == 0 || size % row != 0 || row > stride {
            return None;
        }
        Some((stride * (size / row - 1) + row, stride))
    }
}

#[cfg(test)]
#[path = "tests/plane.rs"]
mod tests;
