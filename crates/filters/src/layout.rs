//! The memory layout of a frame, which the shaders need to read its samples.

use ffmpeg_next::{ffi, frame};

/// The memory layout of one plane of a frame. A plane contains the samples of
/// one or two color components.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plane {
    /// The number of pixels in a row.
    pub width: u32,
    /// The number of rows.
    pub height: u32,
    /// The number of samples for each pixel. It is 2 if the plane contains
    /// both chroma components, as in NV12, and 1 otherwise.
    pub channels: u32,
    /// The number of bytes for each sample: 1, or 2 in little-endian order.
    pub bytes: u32,
    /// The number of bits in the value of a sample.
    pub bits: u32,
    /// The number of unused bits below the value. It is 6 for P010.
    pub shift: u32,
    /// Whether the plane contains chroma. Its edges are smoothed less.
    pub chroma: bool,
}

impl Plane {
    /// Returns the number of bytes in a row, without the padding at its end.
    pub fn row_bytes(&self) -> usize {
        (self.width * self.channels * self.bytes) as usize
    }
}

/// The memory layout of all planes of a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The planes, in the order of the frame.
    pub planes: Vec<Plane>,
}

impl Layout {
    /// Returns the layout of a frame in main memory, or `None` if the filters
    /// do not support its format.
    ///
    /// RGB, palettes, transparency, floating point samples, big-endian samples
    /// and packed formats are not supported. Frames that are stored with the
    /// last row first are not supported either.
    pub fn of(frame: &frame::Video) -> Option<Self> {
        // SAFETY: the frame is valid while borrowed; its format is read as
        // the number it is, and a descriptor looked up for it, FFmpeg's
        // static table, or null.
        let descriptor = unsafe {
            let format = (*frame.as_ptr()).format;
            if !(0..ffi::AVPixelFormat::AV_PIX_FMT_NB as i32).contains(&format) {
                return None;
            }
            ffi::av_pix_fmt_desc_get(std::mem::transmute::<i32, ffi::AVPixelFormat>(format))
                .as_ref()?
        };
        let flags = |flag: i32| descriptor.flags & flag as u64 != 0;
        if [
            ffi::AV_PIX_FMT_FLAG_HWACCEL,
            ffi::AV_PIX_FMT_FLAG_RGB,
            ffi::AV_PIX_FMT_FLAG_PAL,
            ffi::AV_PIX_FMT_FLAG_ALPHA,
            ffi::AV_PIX_FMT_FLAG_BE,
            ffi::AV_PIX_FMT_FLAG_BITSTREAM,
            ffi::AV_PIX_FMT_FLAG_FLOAT,
        ]
        .into_iter()
        .any(flags)
            || ffmpeg_safe::bottom_up(frame)
        {
            return None;
        }
        let components = &descriptor.comp[..usize::from(descriptor.nb_components)];
        let count = components.iter().map(|c| c.plane).max()? + 1;
        let (width, height) = (frame.width(), frame.height());
        if width == 0 || height == 0 {
            return None;
        }
        let mut planes = Vec::new();
        for index in 0..count {
            let within: Vec<_> = (components.iter().enumerate())
                .filter(|(_, c)| c.plane == index)
                .collect();
            let (first, component) = *within.first()?;
            let channels = u32::try_from(within.len()).ok()?;
            let bits = u32::try_from(component.depth).ok()?;
            let bytes = if bits > 8 { 2 } else { 1 };
            if channels > 2 || bits > 16 {
                return None;
            }
            // Each sample in its own bytes, the plane's channels in turn.
            let step = i32::try_from(channels * bytes).ok()?;
            let mut offsets: Vec<_> = within.iter().map(|(_, c)| c.offset).collect();
            offsets.sort_unstable();
            let laid = within.iter().all(|(_, c)| {
                c.step == step && c.depth == component.depth && c.shift == component.shift
            }) && offsets
                .iter()
                .enumerate()
                .all(|(at, &offset)| offset == at as i32 * bytes as i32);
            if !laid {
                return None;
            }
            let chroma = first != 0;
            let across = |size: u32, shift: u8| {
                if chroma {
                    size.div_ceil(1 << shift)
                } else {
                    size
                }
            };
            planes.push(Plane {
                width: across(width, descriptor.log2_chroma_w),
                height: across(height, descriptor.log2_chroma_h),
                channels,
                bytes,
                bits,
                shift: u32::try_from(component.shift).ok()?,
                chroma,
            });
        }
        Some(Self { planes })
    }
}

/// Whether `frame` is interlaced, and its top field first.
pub(crate) fn fields(frame: &frame::Video) -> Option<bool> {
    frame.is_interlaced().then(|| frame.is_top_first())
}

/// Mark `frame` progressive, as a field made a frame is.
pub(crate) fn progressive(frame: &mut frame::Video) {
    let interlaced = ffi::AV_FRAME_FLAG_INTERLACED | ffi::AV_FRAME_FLAG_TOP_FIELD_FIRST;
    // SAFETY: the frame is valid and borrowed mutably; its flags a number.
    unsafe { (*frame.as_mut_ptr()).flags &= !interlaced };
}

/// Another reference to `frame`'s pictures, which aren't copied.
pub(crate) fn reference(frame: &frame::Video) -> Option<frame::Video> {
    let mut copy = frame::Video::empty();
    // SAFETY: both frames are valid, and the new one is blank.
    let referenced = unsafe { ffi::av_frame_ref(copy.as_mut_ptr(), frame.as_ptr()) };
    (referenced >= 0).then_some(copy)
}

/// A frame in memory like `frame`: its format and size, its properties,
/// and pictures of its own, not yet written.
pub(crate) fn like(frame: &frame::Video) -> Option<frame::Video> {
    let mut made = frame::Video::new(frame.format(), frame.width(), frame.height());
    // SAFETY: both frames are valid; the new one has pictures of its own.
    let copied = unsafe { ffi::av_frame_copy_props(made.as_mut_ptr(), frame.as_ptr()) };
    (copied >= 0).then_some(made)
}

/// `frame` copied from its hardware surface into memory, its properties
/// with it, if it's on one.
pub(crate) fn in_memory(frame: &frame::Video) -> Option<frame::Video> {
    let mut copy = frame::Video::empty();
    // SAFETY: both frames are valid; the new one is blank, and FFmpeg
    // gives it pictures of the format the surface copies back to.
    unsafe {
        if ffi::av_hwframe_transfer_data(copy.as_mut_ptr(), frame.as_ptr(), 0) < 0
            || ffi::av_frame_copy_props(copy.as_mut_ptr(), frame.as_ptr()) < 0
        {
            return None;
        }
    }
    Some(copy)
}

/// Whether `frame` is kept on a hardware surface.
pub(crate) fn on_hardware(frame: &frame::Video) -> bool {
    // SAFETY: reading a field of a valid frame.
    unsafe { !(*frame.as_ptr()).hw_frames_ctx.is_null() }
}

#[cfg(test)]
#[path = "tests/layout.rs"]
mod tests;
