//! The background of Music Mode, made from the cover of a sound file.
//!
//! The cover is blurred into a soft gradient that fills the block behind the
//! other content. The background is made once for each cover, at a small size,
//! and is scaled up when it is drawn.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Bounds, DevicePixels, ImageId, Pixels, RenderImage, Size, point, px, size};
use image::{Frame, RgbaImage};

use ui::fade::Crossfade;
use ui::theme::player::{
    COVER_BACKGROUND_BLUR, COVER_BACKGROUND_SATURATION, COVER_BACKGROUND_SIDE,
};

/// The most texels of the cover read across and down for each texel of
/// the background: enough for their colors, however large the cover is.
const SAMPLES: u32 = 8;

/// How much each channel counts in a texel's brightness (BT.709), in the
/// order that gpui keeps them: blue, green, red.
const LUMA: [f32; 3] = [0.0722, 0.7152, 0.2126];

/// The texels around the background, each a copy of the one at the edge
/// next to it. They are drawn past the block's edges, so that the texels
/// at the edge are not blended with what is around the picture as it is
/// scaled up, which darkens them.
pub(super) const BORDER: u32 = 1;

/// A cover's texels, row by row, each blue, green and red, times its alpha,
/// and its alpha, from 0 to 1; and how many there are across and down.
pub(super) type Texels = (Vec<[f32; 4]>, (u32, u32));

/// The background made of a block's cover, kept while that cover shows, and
/// then till the next one's has faded in over it.
#[derive(Default)]
pub(super) struct CoverBackground {
    made: Crossfade<Made>,
}

/// A background.
struct Made {
    /// The cover it was made of; none for no cover.
    of: Option<ImageId>,
    /// None for no cover, or one with nothing that shows.
    image: Option<Arc<RenderImage>>,
    /// Nothing under it shows.
    opaque: bool,
}

impl Made {
    fn of(cover: Option<&RenderImage>) -> Self {
        let image = cover.and_then(blur).map(Arc::new);
        let bytes = image.as_ref().and_then(|image| image.as_bytes(0));
        Self {
            of: cover.map(|cover| cover.id),
            opaque: bytes.is_some_and(|bytes| {
                let (texels, _) = bytes.as_chunks::<4>();
                texels.iter().all(|[.., alpha]| *alpha == 255)
            }),
            image,
        }
    }
}

impl CoverBackground {
    /// Show the background of `cover` from `now` on, or none for no cover,
    /// fading in over what shows now for `over`; at once, where it has
    /// followed none. It is made once for each cover. Returns those that no
    /// longer show, to let go of.
    pub(super) fn follow(
        &mut self,
        cover: Option<&RenderImage>,
        now: Instant,
        over: Duration,
    ) -> Vec<Arc<RenderImage>> {
        let id = cover.map(|cover| cover.id);
        if self.made.last().is_none_or(|made| made.of != id) {
            self.made.show(Made::of(cover), now, over);
        }
        images(self.made.take_covered(now))
    }

    /// The backgrounds that show at `now`, from the bottom up, and how much
    /// of each: what is under one that lets it through, or under none,
    /// fades out as that fades in.
    pub(super) fn shown(&self, now: Instant) -> Vec<(Arc<RenderImage>, f32)> {
        let mut left = 1.;
        let mut shown = Vec::new();
        for (made, by) in self.made.at(now).rev() {
            shown.extend(made.image.clone().map(|image| (image, by * left)));
            if !made.opaque {
                left *= 1. - by;
            }
        }
        shown.reverse();
        shown
    }

    /// Whether they still fade at `now`.
    pub(super) fn fading(&self, now: Instant) -> bool {
        self.made.is_fading(now)
    }

    /// Take the backgrounds that show, to let go of. None shows till it
    /// follows a cover again.
    pub(super) fn take(&mut self) -> Vec<Arc<RenderImage>> {
        images(self.made.take())
    }
}

/// The pictures of `made`, of those that have one.
fn images(made: Vec<Made>) -> Vec<Arc<RenderImage>> {
    made.into_iter().filter_map(|made| made.image).collect()
}

/// `cover` blurred into a background. It is shrunk to
/// `COVER_BACKGROUND_SIDE` texels on its long side, or as many as the
/// cover has, each texel the average of the cover's under it, by how
/// opaque they are. It is blurred by a Gaussian whose deviation is
/// `COVER_BACKGROUND_BLUR` of that side, its edges held, and made more
/// colorful by `COVER_BACKGROUND_SATURATION`. Where the cover is clear, so
/// is the background. It has a `BORDER` around it. None for a cover with no
/// pixels, or none that shows.
pub(super) fn blur(cover: &RenderImage) -> Option<RenderImage> {
    let (texels, (across, down)) = shrink(cover)?;
    if texels.iter().all(|texel| texel[3] <= 0.) {
        return None;
    }
    let deviation = COVER_BACKGROUND_BLUR * across.max(down) as f32;
    let kernel = gaussian(deviation);
    let texels = pass(&texels, (across, down), &kernel, true);
    let texels = pass(&texels, (across, down), &kernel, false);
    let (wide, tall) = (across + 2 * BORDER, down + 2 * BORDER);
    let at_edge = |at: u32, count: u32| at.saturating_sub(BORDER).min(count - 1);
    let bytes = (0..tall)
        .flat_map(|y| (0..wide).map(move |x| (at_edge(x, across), at_edge(y, down))))
        .flat_map(|(x, y)| colorful(texels[(y * across + x) as usize]))
        .collect();
    let image = RgbaImage::from_raw(wide, tall, bytes)?;
    Some(RenderImage::new(vec![Frame::new(image)]))
}

/// `cover` shrunk to `COVER_BACKGROUND_SIDE` texels on its long side, or as
/// many as it has. None for a cover with no pixels.
pub(super) fn shrink(cover: &RenderImage) -> Option<Texels> {
    let size = cover.size(0);
    let width = u32::try_from(size.width.0).ok().filter(|&w| w > 0)?;
    let height = u32::try_from(size.height.0).ok().filter(|&h| h > 0)?;
    let bytes = cover.as_bytes(0)?;
    let (across, down) = shrunk(width, height);
    let mut texels = Vec::with_capacity(across as usize * down as usize);
    for y in 0..down {
        let rows = span(y, down, height);
        for x in 0..across {
            texels.push(average(bytes, width, &span(x, across, width), &rows));
        }
    }
    Some((texels, (across, down)))
}

/// Where a background `image` big, with its border, is drawn to fill
/// `bounds`: its texels within the border cover `bounds`, centered, as few
/// cut off as can be, and its border lies outside, past the edges.
pub(super) fn drawn_at(bounds: Bounds<Pixels>, image: Size<DevicePixels>) -> Bounds<Pixels> {
    let texels = |side: DevicePixels| side.0 as f32;
    let (wide, tall) = (texels(image.width), texels(image.height));
    let border = 2. * BORDER as f32;
    let (across, down) = ((wide - border).max(1.), (tall - border).max(1.));
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let texel = (width / across).max(height / down);
    let drawn = size(px(wide * texel), px(tall * texel));
    let center = bounds.center();
    Bounds::new(
        point(center.x - drawn.width / 2., center.y - drawn.height / 2.),
        drawn,
    )
}

/// How many texels the background has across and down for a cover
/// `width` by `height`: `COVER_BACKGROUND_SIDE` on its long side, or as
/// many as the cover has there, its short side in proportion, at least 1.
pub(super) fn shrunk(width: u32, height: u32) -> (u32, u32) {
    let long = u64::from(width.max(height));
    let side = u64::from(COVER_BACKGROUND_SIDE).min(long);
    let scaled = |length: u32| {
        let scaled = (u64::from(length) * side + long / 2) / long;
        u32::try_from(scaled.max(1)).unwrap_or(u32::MAX)
    };
    (scaled(width), scaled(height))
}

/// Where the cover is read for the background's texel `at` of `count`,
/// along a side `length` long: at most `SAMPLES` places, spread evenly
/// over the cover's texels under it, in the middle of each part.
fn span(at: u32, count: u32, length: u32) -> Vec<u32> {
    let (count, length) = (u64::from(count), u64::from(length));
    let start = u64::from(at) * length / count;
    let end = (u64::from(at) + 1) * length / count;
    let samples = (end - start).min(u64::from(SAMPLES));
    (0..samples)
        .map(|k| start + (2 * k + 1) * (end - start) / (2 * samples))
        .filter_map(|place| u32::try_from(place).ok())
        .collect()
}

/// The average of the cover's texels at `columns` and `rows`, `width`
/// wide, by how opaque each is: blue, green and red, each times the
/// alpha, then the alpha, from 0 to 1. Its bytes are added as they are,
/// and divided once, so texels alike average alike, however many are read.
fn average(bytes: &[u8], width: u32, columns: &[u32], rows: &[u32]) -> [f32; 4] {
    let mut sum = [0u32; 4];
    for &y in rows {
        for &x in columns {
            let at = (y as usize * width as usize + x as usize) * 4;
            let [b, g, r, a] = [0, 1, 2, 3].map(|c| u32::from(bytes[at + c]));
            sum = [sum[0] + b * a, sum[1] + g * a, sum[2] + r * a, sum[3] + a];
        }
    }
    let count = (columns.len() * rows.len()).max(1) as f32;
    let [b, g, r, a] = sum.map(|channel| channel as f32);
    let colors = 255. * 255. * count;
    [b / colors, g / colors, r / colors, a / (255. * count)]
}

/// A Gaussian of `deviation`, from its middle out to three deviations
/// (at least one texel), its weights adding up to 1 both ways.
fn gaussian(deviation: f32) -> Vec<f32> {
    let deviation = deviation.max(0.01);
    let reach = (3. * deviation).ceil().max(1.) as usize;
    let weights: Vec<f32> = (0..=reach)
        .map(|k| (-((k * k) as f32) / (2. * deviation * deviation)).exp())
        .collect();
    let total = weights[0] + 2. * weights[1..].iter().sum::<f32>();
    weights.iter().map(|weight| weight / total).collect()
}

/// `texels`, `across` by `down`, blurred by `kernel` across, or down if
/// not, the texel at the edge held past it.
fn pass(
    texels: &[[f32; 4]],
    (across, down): (u32, u32),
    kernel: &[f32],
    is_across: bool,
) -> Vec<[f32; 4]> {
    let (across, down) = (across as isize, down as isize);
    let mut blurred = Vec::with_capacity(texels.len());
    for y in 0..down {
        for x in 0..across {
            let mut sum = [0f32; 4];
            for (k, &weight) in kernel.iter().enumerate() {
                let k = k as isize;
                let offsets: &[isize] = if k == 0 { &[0] } else { &[-k, k] };
                for &offset in offsets {
                    let (tx, ty) = if is_across {
                        ((x + offset).clamp(0, across - 1), y)
                    } else {
                        (x, (y + offset).clamp(0, down - 1))
                    };
                    let texel = texels[(ty * across + tx) as usize];
                    for (channel, value) in sum.iter_mut().zip(texel) {
                        *channel += value * weight;
                    }
                }
            }
            blurred.push(sum);
        }
    }
    blurred
}

/// `texel`, its colors times its alpha, as gpui keeps it: blue, green, red
/// and alpha, its colors no longer times the alpha, and their difference
/// from its brightness grown by `COVER_BACKGROUND_SATURATION`.
fn colorful([b, g, r, a]: [f32; 4]) -> [u8; 4] {
    let byte = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    if a <= 0. {
        return [0; 4];
    }
    let color = [b, g, r].map(|channel| channel / a);
    let brightness: f32 = color.iter().zip(LUMA).map(|(c, w)| c * w).sum();
    let [b, g, r] =
        color.map(|channel| brightness + (channel - brightness) * COVER_BACKGROUND_SATURATION);
    [byte(b), byte(g), byte(r), byte(a)]
}

#[cfg(test)]
#[path = "tests/cover_background.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "tests/cover_background_properties.rs"]
mod properties;
