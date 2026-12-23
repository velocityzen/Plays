//! What FFmpeg's PGS decoder reads of a display set but doesn't apply:
//! the part of each object its composition shows. A cropped object shows
//! that part alone, its top left where the composition places the object,
//! as Blu-ray players show it.

/// The part of an object shown: its left, top, width and height, in the
/// object's pixels.
pub type Crop = [u16; 4];

/// The segment that composes a display set's objects.
const PRESENTATION: u8 = 0x16;

/// The most objects a composition shows, as FFmpeg reads it.
const OBJECTS: usize = 2;

/// The crops of the objects the latest presentation segment of a PGS track
/// composes, in its order, which is that of the rects FFmpeg decodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Crops([Option<Crop>; OBJECTS]);

impl Crops {
    /// The segments of a PGS `packet` read, as FFmpeg's decoder reads
    /// them, before it decodes it.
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

    /// The crop of the object a subtitle's `index`th rect shows, if it's
    /// cropped.
    pub fn of(&self, index: usize) -> Option<Crop> {
        self.0.get(index).copied().flatten()
    }
}

/// The part `crop` shows of an image's `height` rows of `width` palette
/// indices, `stride` bytes apart in `indices`: as much of it as is in the
/// image, from where it starts in `indices`, and its width and height.
/// All of it without a crop; None if it shows nothing.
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
