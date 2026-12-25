//! The colors of a sound file's cover: the few it has the most of, apart
//! from each other, for the visualizer in front of it.

use gpui::{Hsla, ImageId, RenderImage, Rgba};

use super::cover_background::shrink;
use ui::theme::Theme;
use ui::theme::player::{GLOW_GRAY, GLOW_LIGHTNESS, GLOW_LIGHTNESS_LIGHT, GLOW_SATURATION};

/// The colors picked, from left to right, each blended into the next.
pub(super) type Colors = [Rgba; 4];

/// The hues told apart: a circle of them, 15 degrees each.
const HUES: usize = 24;
/// How many hues apart two colors picked are, at least.
const APART: usize = 3;
/// How colorful a cover is on the whole, at least, in the hue it has the
/// most of, to have colors: a gray one has none.
const LEAST: f32 = 0.004;
/// How much of a hue there is, at least, as a part of the one there's the
/// most of, to be picked.
const ENOUGH: f32 = 0.12;

/// The colors of a block's cover, kept while that cover shows.
#[derive(Default)]
pub(super) struct CoverColors {
    /// The cover they're of, and its colors: none for a gray one.
    picked: Option<(ImageId, Option<Colors>)>,
}

impl CoverColors {
    /// Have the colors of `cover` from now on, or none for none. They're
    /// picked once for each cover.
    pub(super) fn follow(&mut self, cover: Option<&RenderImage>) {
        if self.picked.as_ref().map(|(id, _)| *id) != cover.map(|cover| cover.id) {
            self.picked = cover.map(|cover| (cover.id, pick(cover)));
        }
    }

    /// The colors of the cover, as they show on `theme`: as light, or in
    /// light mode as dark, as it takes to stand out. Gray, with no cover or
    /// a gray one.
    pub(super) fn on(&self, theme: &Theme) -> Colors {
        let Some(colors) = self.picked.as_ref().and_then(|(_, colors)| *colors) else {
            let gray = theme.background.blend(theme.text.opacity(GLOW_GRAY));
            return [Rgba::from(gray); 4];
        };
        let [least, most] = if theme.dark {
            GLOW_LIGHTNESS
        } else {
            GLOW_LIGHTNESS_LIGHT
        };
        colors.map(|color| {
            let color = Hsla::from(color);
            Rgba::from(Hsla {
                s: color.s.max(GLOW_SATURATION),
                l: color.l.clamp(least, most),
                ..color
            })
        })
    }
}

/// What a cover has of one hue: how much, and the sum of its colors and of
/// how far right they are, each counted by how colorful it is.
#[derive(Clone, Copy, Default)]
struct Hue {
    weight: f32,
    color: [f32; 3],
    across: f32,
}

impl Hue {
    fn and(self, other: Self) -> Self {
        let color = [0, 1, 2].map(|c| self.color[c] + other.color[c]);
        Self {
            weight: self.weight + other.weight,
            color,
            across: self.across + other.across,
        }
    }

    /// Its color, on the whole.
    fn mean(self) -> Rgba {
        let [r, g, b] = self.color.map(|sum| sum / self.weight);
        Rgba { r, g, b, a: 1. }
    }
}

/// The colors `cover` has the most of, up to four, `APART` hues apart, from
/// the one the furthest left in it to the one the furthest right; the ones
/// between them blended where there are fewer. None for a cover with no
/// color to speak of.
fn pick(cover: &RenderImage) -> Option<Colors> {
    let (texels, (across, _)) = shrink(cover)?;
    let mut hues = [Hue::default(); HUES];
    for (at, &[b, g, r, a]) in texels.iter().enumerate() {
        if a <= 0. {
            continue;
        }
        // Each is times its alpha, and so is how colorful it is.
        let weight = r.max(g).max(b) - r.min(g).min(b);
        let color = [r, g, b].map(|channel| channel / a);
        let [red, green, blue] = color;
        let hue = Hsla::from(Rgba {
            r: red,
            g: green,
            b: blue,
            a: 1.,
        })
        .h;
        let hue = &mut hues[(hue * HUES as f32) as usize % HUES];
        *hue = hue.and(Hue {
            weight,
            color: color.map(|channel| channel * weight),
            across: (at as u32 % across) as f32 / across as f32 * weight,
        });
    }
    // Each with the ones next to it, so that a color across two of them
    // counts as one.
    let around = |at: usize| {
        let next = [HUES - 1, 0, 1].map(|by| hues[(at + by) % HUES]);
        next.into_iter().fold(Hue::default(), Hue::and)
    };
    let mut most: Vec<(usize, Hue)> = (0..HUES).map(|at| (at, around(at))).collect();
    most.sort_by(|(_, one), (_, other)| other.weight.total_cmp(&one.weight));
    let enough = (most[0].1.weight * ENOUGH).max(LEAST * texels.len() as f32);
    let mut picked: Vec<(usize, Hue)> = Vec::new();
    for (at, hue) in most.into_iter().filter(|(_, hue)| hue.weight >= enough) {
        let apart = |&(other, _): &(usize, Hue)| {
            let between = usize::abs_diff(at, other);
            between.min(HUES - between) >= APART
        };
        if picked.len() < 4 && picked.iter().all(apart) {
            picked.push((at, hue));
        }
    }
    picked.sort_by(|(_, one), (_, other)| {
        (one.across / one.weight).total_cmp(&(other.across / other.weight))
    });
    let last = picked.len().checked_sub(1)?;
    Some([0, 1, 2, 3].map(|stop| {
        let along = stop as f32 / 3. * last as f32;
        let from = along as usize;
        let [one, other] = [from, (from + 1).min(last)].map(|at| picked[at].1.mean());
        blended(one, other, along.fract())
    }))
}

/// `one` and `other` blended, `by` of the other.
fn blended(one: Rgba, other: Rgba, by: f32) -> Rgba {
    let mix = |one: f32, other: f32| one + (other - one) * by;
    Rgba {
        r: mix(one.r, other.r),
        g: mix(one.g, other.g),
        b: mix(one.b, other.b),
        a: 1.,
    }
}

#[cfg(test)]
#[path = "tests/cover_colors.rs"]
mod tests;
