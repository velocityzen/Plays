//! Lookup tables for the signal curves of PQ and HLG.
//!
//! The functions in `light` are too slow for each pixel of a picture. The
//! process makes the tables once, and reads them with interpolation between
//! their steps.

use std::sync::LazyLock;

use crate::{HLG_GAMMA, HLG_PEAK_NITS, PQ_PEAK_NITS, hlg_to_scene, nits_to_pq, pq_to_nits};

/// Steps in each table.
const STEPS: usize = 4096;

/// A table: at each step, its value and how far it goes to the next, the
/// last step's next at 1. One load reads both.
type Table = Box<[[f32; 2]; STEPS]>;

/// Lookup tables for the signal curves of PQ and HLG.
///
/// They replace functions such as [`pq_to_nits`] where speed is important. The
/// results have a small error.
pub struct Tables {
    /// The nits at the PQ signals `0, 1 / STEPS, …, 1`.
    pq_nits: Table,
    /// The PQ signals at light whose fourth root over PQ's peak is `0,
    /// 1 / STEPS, …, 1`: even steps there crowd near black, where PQ bends
    /// most.
    pq_signals: Table,
    /// The scene light at the HLG signals `0, 1 / STEPS, …, 1`.
    hlg_scene: Table,
    /// HLG's OOTF's gain, `HLG_PEAK_NITS · luma^0.2`, at the scene lumas
    /// whose square root is `0, 1 / STEPS, …, 1`: the steps crowd near
    /// black, where the power bends most.
    hlg_gain: Table,
}

impl Tables {
    /// Returns the tables, and makes them on the first call.
    pub fn get() -> &'static Self {
        static TABLES: LazyLock<Tables> = LazyLock::new(|| {
            let table = |at: &dyn Fn(f32) -> f32| -> Table {
                let values: Vec<f32> = (0..=STEPS)
                    .map(|step| at(step as f32 / STEPS as f32))
                    .collect();
                let steps: Box<[[f32; 2]]> = values
                    .windows(2)
                    .map(|pair| [pair[0], pair[1] - pair[0]])
                    .collect();
                steps.try_into().expect("a value at each step")
            };
            Tables {
                pq_nits: table(&pq_to_nits),
                pq_signals: table(&|root| nits_to_pq(PQ_PEAK_NITS * root.powi(4))),
                hlg_scene: table(&hlg_to_scene),
                hlg_gain: table(&|root| HLG_PEAK_NITS * (root * root).powf(HLG_GAMMA - 1.0)),
            }
        });
        &TABLES
    }

    /// Converts a PQ signal from 0 to 1 to brightness in nits.
    #[inline(always)]
    pub fn pq_nits(&self, signal: f32) -> f32 {
        between(&self.pq_nits, signal)
    }

    /// Converts brightness in nits to a PQ signal from 0 to 1.
    #[inline(always)]
    pub fn pq_signal(&self, nits: f32) -> f32 {
        between(
            &self.pq_signals,
            (nits / PQ_PEAK_NITS).max(0.0).sqrt().sqrt(),
        )
    }

    /// Converts an HLG signal to scene light, both from 0 to 1.
    #[inline(always)]
    pub fn hlg_scene(&self, signal: f32) -> f32 {
        between(&self.hlg_scene, signal)
    }

    /// Returns the factor from HLG scene light to nits on the nominal HLG
    /// display.
    ///
    /// `luma` is the BT.2020 luma of the scene light, from 0 to 1. See
    /// [`hlg_scene_to_nits`](crate::hlg_scene_to_nits).
    #[inline(always)]
    pub fn hlg_gain(&self, luma: f32) -> f32 {
        between(&self.hlg_gain, luma.max(0.0).sqrt())
    }
}

/// What `table` holds at `place` in 0..=1, between its steps.
#[inline(always)]
fn between(table: &[[f32; 2]; STEPS], place: f32) -> f32 {
    let place = place.clamp(0.0, 1.0) * STEPS as f32;
    // The step below, or at a step the one before it, a whole rise up.
    let step = nearest(place - 0.5).clamp(0, STEPS as i32 - 1);
    let [low, rise] = table[step as usize];
    low + rise * (place - step as f32)
}

/// `value` within 0 and 1, NaN as 0: where `clamp` keeps NaN, which
/// `nearest` takes past the top.
#[expect(clippy::manual_clamp, reason = "NaN as 0")]
#[inline(always)]
#[cfg(feature = "frames")]
pub(crate) fn unit(value: f32) -> f32 {
    value.max(0.0).min(1.0)
}

/// `value`, within 2²² of 0, rounded to the nearest whole number, halves
/// to even: by its bits, as x86's vectors do it, where they turn floats
/// into integers as Rust's `as` does (saturating) a value at a time.
#[inline(always)]
pub(crate) fn nearest(value: f32) -> i32 {
    // 1.5 · 2²³: its sum with any such value is whole, its bits counting
    // up from the magic's own.
    const MAGIC: f32 = 12_582_912.0;
    (value + MAGIC).to_bits() as i32 - MAGIC.to_bits() as i32
}

#[cfg(test)]
#[path = "tests/tables.rs"]
mod tests;
