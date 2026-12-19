//! Plays: fonts weighed on Apple's scale.

use super::*;
use crate::{Font, FontWeight, MacTextSystem, PlatformTextSystem, font};

/// Apple's own weights (`NSFontWeight`) are the CSS weights of their names:
/// Ultra Light 100, Thin 200, Light 300, Regular 400, Medium 500, Semibold
/// 600, Bold 700, Heavy 800, Black 900, and the heaviest 1000.
#[test]
fn apples_own_weights_are_the_css_weights_of_their_names() {
    let apple = [-0.8, -0.6, -0.4, 0.0, 0.23, 0.3, 0.4, 0.56, 0.62, 1.0];
    let css = [100., 200., 300., 400., 500., 600., 700., 800., 900., 1000.];
    for (apple, css) in apple.into_iter().zip(css) {
        assert_eq!(css_weight(apple).0, css, "{apple}");
    }
}

/// A weight between two of Apple's is as far between their CSS weights.
#[test]
fn a_weight_between_two_is_as_far_between_theirs() {
    for (apple, css) in [
        (-0.7, 150.),
        (-0.2, 350.),
        (0.115, 450.),
        (0.48, 750.),
        (0.81, 950.),
    ] {
        let weight = css_weight(apple).0;
        assert!((weight - css).abs() < 1e-3, "{apple}: {weight}, not {css}");
    }
}

/// A weight past either end of the scale is the weight at that end.
#[test]
fn a_weight_past_either_end_is_the_weight_at_that_end() {
    assert_eq!(css_weight(-1.0).0, 100.);
    assert_eq!(css_weight(-0.9).0, 100.);
    assert_eq!(css_weight(1.2).0, 1000.);
}

/// A weight of 500 asked for finds a family's Medium, where it found its
/// Regular when fonts were weighed on font-kit's scale, which puts a
/// Medium at 530. 400 still finds the Regular, and 700 the Bold.
#[test]
fn a_weight_of_500_finds_a_familys_medium() {
    let system = MacTextSystem::new();
    let found = |weight: f32| {
        let asked = Font {
            weight: FontWeight(weight),
            ..font("Helvetica Neue")
        };
        let font_id = system.font_id(&asked).unwrap();
        system.0.read().postscript_names_by_font_id[&font_id].clone()
    };
    assert_eq!(found(400.), "HelveticaNeue");
    assert_eq!(found(500.), "HelveticaNeue-Medium");
    assert_eq!(found(700.), "HelveticaNeue-Bold");
}
