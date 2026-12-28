//! A wave that runs along the track of a slider. Nothing is drawn over the
//! track: the track itself bends as the wave passes.

use std::f32::consts::{PI, TAU};
use std::ops::Range;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{Bounds, ContentMask, Hsla, PathBuilder, Pixels, Window, canvas, fill, point, px};

use super::slider::Travel;
use super::slider_effects::age;
use crate::theme::controls::{SLIDER_NOTCH, WAVE_HEIGHT, WAVE_WIDTH};
use crate::theme::motion::TRACK_WAVE;

/// How near its ends a wave gets lower, as a share of its width, so the
/// track stays still at both.
const FADES: f32 = 0.25;
/// How many times a wave goes up and down on either side of its middle.
const TURNS: f32 = 1.25;

/// A wave along a track, its ends from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wave {
    pub from: f32,
    pub to: f32,
    pub started: Instant,
}

impl Wave {
    /// How it bends the track at `now`, if it isn't over.
    pub(super) fn bend(&self, now: Instant) -> Option<Bend> {
        let age = age(self.started, TRACK_WAVE, now)?;
        Some(Bend {
            left: self.from.min(self.to),
            right: self.from.max(self.to),
            middle: self.middle(age),
            height: Self::height(age),
        })
    }

    /// Where its middle is once `age` of its time is over, from 0 to 1 along
    /// the track: slower as it comes to its end.
    fn middle(&self, age: f32) -> f32 {
        let gone = 1. - (1. - age).powi(2);
        self.from + (self.to - self.from) * gone
    }

    /// How high it is, from 0 to 1: it rises as it starts, and is flat as it
    /// ends.
    fn height(age: f32) -> f32 {
        (age * 6.).min(1.) * (1. - age).sqrt()
    }
}

/// How a track bends: around `middle`, no further than `left` and `right`,
/// up to `height` of the most, all from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Bend {
    left: f32,
    right: f32,
    middle: f32,
    height: f32,
}

impl Bend {
    /// The stretch of the track that bends: the rest is still.
    fn stretch(self, travel: Travel) -> Range<Pixels> {
        let middle = travel.x(self.middle);
        let half = WAVE_WIDTH / 2.;
        let from = (middle - half).max(travel.x(self.left));
        from..(middle + half).min(travel.x(self.right)).max(from)
    }

    /// How far up the track is at `x`, or down, where it's less than 0.
    fn up(self, x: Pixels, travel: Travel) -> Pixels {
        let from_middle = (x - travel.x(self.middle)) / (WAVE_WIDTH / 2.);
        let near = |end: Pixels| smooth(end / (WAVE_WIDTH * FADES));
        let still = near(x - travel.x(self.left)) * near(travel.x(self.right) - x);
        WAVE_HEIGHT * self.height * ripple(from_middle) * still
    }
}

/// How far up a wave is `off` its middle, from -1 to 1 either way: as a
/// ripple, highest in the middle, and flat at its edges.
fn ripple(off: f32) -> f32 {
    let edge = (off.clamp(-1., 1.) * PI / 2.).cos().powi(2);
    edge * (off * TURNS * TAU).cos()
}

/// From 0 to 1 as `share` is, but slowly at either end.
fn smooth(share: f32) -> f32 {
    let share = share.clamp(0., 1.);
    share * share * (3. - 2. * share)
}

/// What the track of a slider shows, each part from 0 to 1 and in its color.
/// At rest, elements draw it.
pub(super) struct Track {
    pub track: Hsla,
    /// Over the track, as bright again.
    pub loaded: Option<Range<f32>>,
    pub value: (f32, Hsla),
    /// Where the fill starts, if not at the left end.
    pub zero: Option<f32>,
    pub notches: (Vec<f32>, Hsla),
    pub part: Option<(Range<f32>, Hsla)>,
}

/// A stretch of a track in one color.
#[derive(Clone, Debug, PartialEq)]
struct Layer {
    along: Range<Pixels>,
    color: Hsla,
    /// Its ends are round.
    round: bool,
}

impl Track {
    /// The stretch that's filled, where it doesn't start at the left end: from
    /// the start of the part marked, or between zero and the value.
    pub(super) fn filled(&self) -> Option<Range<f32>> {
        let (value, _) = self.value;
        let part = self.part.as_ref().map(|(part, _)| part.start..value);
        part.or_else(|| Some(self.zero?).map(|zero| zero.min(value)..zero.max(value)))
    }

    /// What it shows, from the bottom up, on a slider over `area`, whose
    /// knob's center goes along `travel`.
    fn layers(&self, area: Bounds<Pixels>, travel: Travel) -> Vec<Layer> {
        let across = |share: &Range<f32>| {
            let at = |share: f32| area.left() + area.size.width * share.clamp(0., 1.);
            at(share.start)..at(share.end)
        };
        let round = |share: &Range<f32>, color: Hsla| Layer {
            along: across(share),
            color,
            round: true,
        };
        let square = |along: Range<Pixels>, color: Hsla| Layer {
            along,
            color,
            round: false,
        };
        let (value, fill) = self.value;
        let (notches, gap) = &self.notches;
        let mut layers = vec![round(&(0. ..1.), self.track)];
        layers.extend(self.loaded.as_ref().map(|loaded| round(loaded, self.track)));
        layers.push(match self.filled() {
            Some(filled) => square(travel.x(filled.start)..travel.x(filled.end), fill),
            None => round(&(0. ..value), fill),
        });
        layers.extend(notches.iter().map(|&at| {
            let left = travel.x(at.clamp(0., 1.)) - SLIDER_NOTCH / 2.;
            square(left..left + SLIDER_NOTCH, *gap)
        }));
        layers.extend(
            self.part
                .as_ref()
                .map(|(part, color)| square(travel.x(part.start)..travel.x(part.end), *color)),
        );
        layers.retain(|layer| layer.along.start < layer.along.end);
        layers
    }
}

/// The `track` of a slider as it bends, `bar` high, the knob's center going
/// `inset` from either end.
pub(super) fn render_bent(
    track: Track,
    bend: Bend,
    inset: Pixels,
    bar: Pixels,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |area, (), window, _| {
            let travel = Travel::within(area, inset);
            let layers = track.layers(area, travel);
            // On whole pixels, for the still track to meet it with no seam.
            let scale = window.scale_factor();
            let whole = |x: Pixels| px((f32::from(x) * scale).round() / scale);
            let bent = bend.stretch(travel);
            let bent = whole(bent.start)..whole(bent.end);
            for still in [area.left()..bent.start, bent.end..area.right()] {
                paint_still(&layers, still, area, bar, window);
            }
            let middle = area.center().y;
            for layer in &layers {
                let along = layer.along.start.max(bent.start)..layer.along.end.min(bent.end);
                paint_bent(along, layer.color, bar, window, |x| {
                    middle - bend.up(x, travel)
                });
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The stretch `along` of a track as it is at rest.
fn paint_still(
    layers: &[Layer],
    along: Range<Pixels>,
    area: Bounds<Pixels>,
    bar: Pixels,
    window: &mut Window,
) {
    let bounds = Bounds::from_corners(
        point(along.start, area.top()),
        point(along.end, area.bottom()),
    );
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        let top = area.center().y - bar / 2.;
        for Layer {
            along,
            color,
            round,
        } in layers
        {
            let layer = Bounds::from_corners(point(along.start, top), point(along.end, top + bar));
            // No rounder than it's wide.
            let corner = if *round {
                (bar / 2.).min(layer.size.width / 2.)
            } else {
                px(0.)
            };
            window.paint_quad(fill(layer, *color).corner_radii(corner));
        }
    });
}

/// The stretch `along` of a track, `bar` high, whose middle is at `middle`
/// of each point along it.
fn paint_bent(
    along: Range<Pixels>,
    color: Hsla,
    bar: Pixels,
    window: &mut Window,
    middle: impl Fn(Pixels) -> Pixels,
) {
    if along.start >= along.end {
        return;
    }
    let steps = f32::from(along.end - along.start).ceil() as u16;
    let step = (along.end - along.start) / f32::from(steps);
    let edge = |down: Pixels| {
        let (middle, start) = (&middle, along.start);
        move |index: u16| {
            let x = start + step * f32::from(index);
            point(x, middle(x) + down)
        }
    };
    let (top, bottom) = (edge(-bar / 2.), edge(bar / 2.));
    let outline: Vec<_> = ((0..=steps).map(top))
        .chain((0..=steps).rev().map(bottom))
        .collect();
    let mut path = PathBuilder::fill();
    path.add_polygon(&outline, true);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

#[cfg(test)]
#[path = "tests/slider_wave.rs"]
mod tests;
