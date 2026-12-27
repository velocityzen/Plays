//! Reads which part of a PGS image shows.
//!
//! PGS is the bitmap format of Blu-ray discs. A track can show only a part of
//! an image. FFmpeg decodes the whole image and does not apply this crop.

/// Left, top, width and height of the part that shows, in pixels of the image.
pub type Crop = [u16; 4];

/// The segment that composes a display set's objects.
const PRESENTATION: u8 = 0x16;

/// The most objects a composition shows, as FFmpeg reads it.
const OBJECTS: usize = 2;

/// The crops of the images that the last packet of a PGS track shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Crops([Option<Crop>; OBJECTS]);

impl Crops {
    /// Reads the crops from a packet.
    ///
    /// Call it for each packet before FFmpeg decodes the packet. The crops
    /// stay the same if the packet does not say what to show.
    pub fn read(&mut self, packet: &[u8]) {
        let mut rest = packet;
        while let [kind, high, low, after @ ..] = rest {
            let Some((segment, next)) =
                after.split_at_checked(usize::from(u16::from_be_bytes([*high, *low])))
            else {
                return;
            };
            if *kind == PRESENTATION {
                self.presentation(segment);
            }
            rest = next;
        }
    }

    /// Those of a presentation segment: its canvas, frame rate, number,
    /// state, palette update flag, palette and count of objects, then its
    /// objects, each with its id, window, flags, place and, if cropped,
    /// its crop.
    fn presentation(&mut self, segment: &[u8]) {
        *self = Self::default();
        let Some((&count, mut objects)) = segment.get(10).zip(segment.get(11..)) else {
            return;
        };
        for crop in self.0.iter_mut().take(usize::from(count)) {
            let [_, _, _, flags, _, _, _, _, after @ ..] = objects else {
                return;
            };
            objects = after;
            if *flags & 0x80 == 0 {
                continue;
            }
            let [x0, x1, y0, y1, w0, w1, h0, h1, after @ ..] = objects else {
                return;
            };
            let bytes = [[*x0, *x1], [*y0, *y1], [*w0, *w1], [*h0, *h1]];
            *crop = Some(bytes.map(u16::from_be_bytes));
            objects = after;
        }
    }

    /// Returns the crop for the image with number `index`, in the order in
    /// which FFmpeg returns the images.
    ///
    /// Returns `None` if the whole image shows.
    pub fn of(&self, index: usize) -> Option<Crop> {
        self.0.get(index).copied().flatten()
    }
}

/// Returns the part of an image that `crop` shows, with its width and height.
///
/// The image has `height` rows of `width` palette indices, and each row starts
/// `stride` bytes after the previous one. The result starts at the first pixel
/// of the part and has the same `stride`. A crop that extends over the edge of
/// the image is made smaller.
///
/// Without a crop, the result is the whole image. Returns `None` if the crop
/// leaves nothing to show.
pub fn cropped(
    indices: &[u8],
    stride: usize,
    (width, height): (usize, usize),
    crop: Option<Crop>,
) -> Option<(&[u8], (usize, usize))> {
    let Some([x, y, w, h]) = crop.map(|crop| crop.map(usize::from)) else {
        return Some((indices, (width, height)));
    };
    let shown = (w.min(width.checked_sub(x)?), h.min(height.checked_sub(y)?));
    let start = y.checked_mul(stride)?.checked_add(x)?;
    (shown.0 > 0 && shown.1 > 0).then_some((indices.get(start..)?, shown))
}

#[cfg(test)]
#[path = "tests/pgs.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/pgs_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/pgs_fuzz.rs"]
mod fuzz;
