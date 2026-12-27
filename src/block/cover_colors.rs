//! The main colors of the cover of a sound file.
//!
//! These are the few colors that cover the largest part of the picture and are
//! clearly different from each other. The visualizer uses them.

use std::time::{Duration, Instant};

use gpui::{Hsla, ImageId, RenderImage, Rgba};

use super::cover_background::shrink;
use ui::fade::Crossfade;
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
const MIN_COLORFULNESS: f32 = 0.004;
/// How much of a hue there is, at least, as a part of the one there's the
/// most of, to be picked.
const ENOUGH: f32 = 0.12;

/// The colors of a block's cover, kept while that cover shows, and then
/// till they've faded into the next one's.
#[derive(Default)]
pub(super) struct CoverColors {
    /// The covers they're of, none for no cover, and the colors of each:
    /// none for a gray one, or no cover.
    picked: Crossfade<(Option<ImageId>, Option<Colors>)>,
}

impl CoverColors {
    /// Have the colors of `cover` from `now` on, or gray for no cover,
    /// fading into them from what they are now for `over`; at once, from
    /// none. They're picked once for each cover.
    pub(super) fn follow(&mut self, cover: Option<&RenderImage>, now: Instant, over: Duration) {
        let id = cover.map(|cover| cover.id);
        if self.picked.last().is_none_or(|&(of, _)| of != id) {
            self.picked.show((id, cover.and_then(pick)), now, over);
        }
        self.picked.take_covered(now);
    }

    /// Have none from now on, till it follows a cover again.
    pub(super) fn clear(&mut self) {
        self.picked.take();
    }

    /// Whether they still fade at `now`.
    pub(super) fn fading(&self, now: Instant) -> bool {
        self.picked.is_fading(now)
    }

    /// The colors of the cover at `now`, as they show on `theme`, part of
    /// the way from those of the one before as they fade.
    pub(super) fn on(&self, theme: &Theme, now: Instant) -> Colors {
        let picked = self.picked.at(now);
        picked.fold(shown_on(theme, None), |under, (&(_, colors), by)| {
            let over = shown_on(theme, colors);
            [0, 1, 2, 3].map(|stop| blended(under[stop], over[stop], by))
        })
    }
}

/// `colors` as they show on `theme`: as light, or in light mode as dark, as
/// it takes to stand out. Gray, for none.
fn shown_on(theme: &Theme, colors: Option<Colors>) -> Colors {
    let Some(colors) = colors else {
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
    let enough = (most[0].1.weight * ENOUGH).max(MIN_COLORFULNESS * texels.len() as f32);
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
