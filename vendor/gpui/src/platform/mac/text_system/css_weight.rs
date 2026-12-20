//! Plays: fonts weighed on the scale Apple's own weights are on, to be
//! matched by their weights as CSS matches them.

use font_kit::properties::Weight as FontkitWeight;

/// The CSS weight of a font Core Text weighs `core_text`, on the
/// scale Apple's own weights are on (`NSFontWeight`), as Core Text weighs
/// a font from its OS/2 weight: font-kit's put a Medium at 530, and a
/// weight of 500 asked for found the Regular.
pub(super) fn css_weight(core_text: f64) -> FontkitWeight {
    const APPLE: [(f64, f64); 10] = [
        (-0.8, 100.0),
        (-0.6, 200.0),
        (-0.4, 300.0),
        (0.0, 400.0),
        (0.23, 500.0),
        (0.3, 600.0),
        (0.4, 700.0),
        (0.56, 800.0),
        (0.62, 900.0),
        (1.0, 1000.0),
    ];
    let weight = match APPLE.iter().position(|&(at, _)| core_text <= at) {
        Some(0) => APPLE[0].1,
        Some(above) => {
            let ((low, from), (high, to)) = (APPLE[above - 1], APPLE[above]);
            from + (to - from) * (core_text - low) / (high - low)
        }
        None => APPLE[APPLE.len() - 1].1,
    };
    FontkitWeight(weight as f32)
}

#[cfg(test)]
#[path = "tests/css_weight.rs"]
mod tests;
