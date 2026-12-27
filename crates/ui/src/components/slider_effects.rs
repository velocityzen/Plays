//! Small animations on the track of a slider: sparkles, drawn here, and a
//! wave that runs along it.

use std::cell::RefCell;
use std::f32::consts::PI;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{App, Hsla, Pixels, bounds, canvas, fill, point, size};

use super::slider::Travel;
use super::slider_wave::{Bend, Wave};
use crate::motion;
use crate::theme::controls::{SPARK_REACH, SPARK_SIZE};
use crate::theme::motion::{SPARKS, SPARKS_EVERY};

/// How many sparkles fly as something hits a point, and as a point is
/// dragged a little.
const HIT: u32 = 10;
const RUB: u32 = 3;
/// The most bursts at once, the oldest going first.
const MOST: usize = 12;
/// How far to either side sparkles fly, as an angle from straight back.
const SPREAD: f32 = 0.38 * PI;
/// How far sparkles fall as they go, as a share of their reach.
const FALL: f32 = 0.35;

/// The sparkles and the waves of a slider.
///
/// Store it in the view, because the animations take longer than one frame,
/// and give a clone to [`Slider::effects`](super::Slider::effects). All
/// positions are from 0 to 1. If motion is reduced, nothing starts (see
/// [`motion::reduced`]).
#[derive(Clone, Default)]
pub struct SliderEffects(Rc<RefCell<Running>>);

#[derive(Default)]
struct Running {
    bursts: Vec<Burst>,
    wave: Option<Wave>,
    /// Counts the bursts, so each looks different.
    count: u32,
}

/// Sparkles from one point.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Burst {
    at: f32,
    /// The way they fly: -1 to the left, 1 to the right.
    way: f32,
    sparkles: u32,
    seed: u32,
    started: Instant,
}

/// A sparkle as it's drawn: how far it is right of its point and below it,
/// as a share of how far one flies at most, and how large and bright, from
/// 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sparkle {
    right: f32,
    down: f32,
    size: f32,
    opacity: f32,
}

impl SliderEffects {
    /// Shows sparkles where something hits the point `at` and is held there.
    ///
    /// `moved` is how far it moved: more than 0 to the right, and less than 0
    /// to the left. The sparkles fly back to where it came from.
    pub fn hit(&self, at: f32, moved: f32, cx: &App) {
        self.burst(at, moved, HIT, cx);
    }

    /// Shows a few sparkles behind a point that the user drags to `at`.
    ///
    /// `moved` is how far it moved, as for [`hit`](Self::hit). A point that
    /// did not move has no sparkles.
    pub fn rub(&self, at: f32, moved: f32, cx: &App) {
        let now = crate::now(cx);
        let last = self.0.borrow().bursts.last().map(|burst| burst.started);
        let waits = last.is_some_and(|last| now.duration_since(last) < SPARKS_EVERY);
        if !waits {
            self.burst(at, moved, RUB, cx);
        }
    }

    /// Sends a wave along the track, which bends a little as the wave passes.
    ///
    /// It starts at `from` and ends at `to`. The rest of the track stays
    /// still.
    pub fn wave(&self, from: f32, to: f32, cx: &App) {
        if !motion::reduced(cx) {
            let started = crate::now(cx);
            self.0.borrow_mut().wave = Some(Wave { from, to, started });
        }
    }

    /// Returns `true` if something still moves at the time `now`.
    pub fn is_running(&self, now: Instant) -> bool {
        let running = self.0.borrow();
        let sparks = running.bursts.iter().any(|burst| burst.age(now).is_some());
        sparks || self.bend(now).is_some()
    }

    /// How the wave bends the track at `now`, if one runs.
    pub(super) fn bend(&self, now: Instant) -> Option<Bend> {
        self.0.borrow().wave.and_then(|wave| wave.bend(now))
    }

    fn burst(&self, at: f32, moved: f32, sparkles: u32, cx: &App) {
        if motion::reduced(cx) || moved == 0. {
            return;
        }
        let started = crate::now(cx);
        let running = &mut *self.0.borrow_mut();
        running.bursts.retain(|burst| burst.age(started).is_some());
        if running.bursts.len() == MOST {
            running.bursts.remove(0);
        }
        running.count = running.count.wrapping_add(1);
        running.bursts.push(Burst {
            at,
            way: -moved.signum(),
            sparkles,
            seed: running.count,
            started,
        });
    }
}

/// How far along something that takes `over` is at `now`, from 0 to 1, and
/// none once it's over.
pub(super) fn age(started: Instant, over: Duration, now: Instant) -> Option<f32> {
    let age = now.duration_since(started).as_secs_f32() / over.as_secs_f32();
    (age < 1.).then_some(age)
}

/// A number from 0 to 1 that looks random, the same for the same `seed` and
/// `index`.
fn scattered(seed: u32, index: u32) -> f32 {
    let mut bits = seed.wrapping_mul(0x9E37_79B9) ^ index.wrapping_mul(0x85EB_CA6B);
    bits = (bits ^ (bits >> 15)).wrapping_mul(0x2C1B_3C6D);
    bits = (bits ^ (bits >> 12)).wrapping_mul(0x297A_2D39);
    (bits >> 16) as f32 / f32::from(u16::MAX)
}

impl Burst {
    fn age(&self, now: Instant) -> Option<f32> {
        age(self.started, SPARKS, now)
    }

    /// Its sparkles once `age` of their time is over: a fan, each somewhere
    /// in its own part of it, fast at first, then slower, falling, and
    /// fading away.
    fn sparkles(self, age: f32) -> impl Iterator<Item = Sparkle> {
        let gone = 1. - (1. - age).powi(3);
        (0..self.sparkles).map(move |index| {
            let across = (index as f32 + scattered(self.seed, index * 3)) / self.sparkles as f32;
            let angle = (across * 2. - 1.) * SPREAD;
            let reach = 0.4 + 0.6 * scattered(self.seed, index * 3 + 1);
            Sparkle {
                right: self.way * angle.cos() * reach * gone,
                down: angle.sin() * reach * gone + FALL * age * age,
                size: (0.5 + 0.5 * scattered(self.seed, index * 3 + 2)) * (1. - 0.5 * age),
                opacity: 1. - age * age,
            }
        })
    }
}

/// The sparkles over the track of a slider, whose knob's center stays
/// `inset` from either end, taking turns with `colors`. They start at the
/// edge of a `dot` that wide. It asks for the next frame while any of the
/// effects runs.
pub(super) fn render_effects(
    effects: SliderEffects,
    inset: Pixels,
    dot: Pixels,
    colors: [Hsla; 2],
) -> impl IntoElement {
    let running = effects.clone();
    canvas(
        move |_, window, cx| {
            if running.is_running(crate::now(cx)) {
                window.request_animation_frame();
            }
        },
        move |area, (), window, cx| {
            let now = crate::now(cx);
            let travel = Travel::within(area, inset);
            let middle = area.center().y;
            let running = effects.0.borrow();
            for burst in &running.bursts {
                let Some(age) = burst.age(now) else {
                    continue;
                };
                let from = point(travel.x(burst.at) + dot / 2. * burst.way, middle);
                for (sparkle, &color) in burst.sparkles(age).zip(colors.iter().cycle()) {
                    let across = SPARK_SIZE * sparkle.size;
                    let center =
                        from + point(sparkle.right, sparkle.down).map(|by| SPARK_REACH * by);
                    let corner = center - point(across / 2., across / 2.);
                    let dot = fill(
                        bounds(corner, size(across, across)),
                        color.opacity(sparkle.opacity),
                    );
                    window.paint_quad(dot.corner_radii(across / 2.));
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[cfg(test)]
#[path = "tests/slider_effects.rs"]
mod tests;
