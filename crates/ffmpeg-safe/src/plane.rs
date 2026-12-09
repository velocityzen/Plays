//! A video frame's planes, sliced soundly. ffmpeg-next takes a plane's
//! linesize for a `usize` and slices a whole linesize a row: a frame stored
//! bottom up, whose linesize is negative, makes a slice far longer than
//! memory, and a cropped one's last row can run past its buffer.

use std::{ptr, slice};

use ffmpeg_next::{ffi, frame};

/// `frame`'s plane `index`: its bytes, and the stride from the start of
/// one row to the next. Its last row is only as long as the picture is
/// wide. None where the frame has no such plane, keeps it on a hardware
/// surface or as a palette, or stores it bottom up (`bottom_up`).
pub fn plane(frame: &frame::Video, index: usize) -> Option<(&[u8], usize)> {
    let (length, stride) = extent(frame, index)?;
    // SAFETY: `extent` found the plane's start, and by FFmpeg's own sums
    // its rows, within the frame's pictures, borrowed with it.
    let data = unsafe { slice::from_raw_parts((*frame.as_ptr()).data[index], length) };
    Some((data, stride))
}

/// `frame`'s plane `index`, as `plane` gives it, to write. A frame sharing
/// its pictures with another gets a copy of its own first, so the other
/// is left as it is.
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

/// `frame`'s first `N` planes, as `plane_mut` gives each, to write at
/// once: None unless it has each, nowhere sharing its bytes with another.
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

/// Whether `frame` stores a plane bottom up, its rows going back through
/// memory (a negative linesize): `plane` slices none of those, and
/// swscale turns them the right way up.
pub fn bottom_up(frame: &frame::Video) -> bool {
    // SAFETY: the frame is valid while borrowed, its linesizes numbers.
    let linesizes = unsafe { (*frame.as_ptr()).linesize };
    linesizes[..4].iter().any(|&linesize| linesize < 0)
}

/// Whether `frame`'s pixels say how opaque each is: its format has an
/// alpha channel, or, for one kept on a hardware surface, the format its
/// surfaces copy back to has. A palette's alpha doesn't count.
pub fn has_alpha(frame: &frame::Video) -> bool {
    alpha_depth(frame).is_some()
}

/// How many bits `frame` keeps each pixel's alpha in, where it has alpha
/// (`has_alpha`).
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

/// How many bits `frame` keeps each sample of its first component in (its
/// luma, or its red): 10 for ProRes 422's, 8 for NV12's.
pub fn depth(frame: &frame::Video) -> Option<u8> {
    u8::try_from(descriptor(frame)?.comp.first()?.depth).ok()
}

/// Whether `frame` keeps a quarter as many samples of each of its two
/// chroma as of its luma, half across and half down: 4:2:0, as NV12 and
/// P010 do; not 4:2:2 or 4:4:4, nor RGB or grey. As `depth`, for one kept
/// on a hardware surface, the format its surfaces copy back to.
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
