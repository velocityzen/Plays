use gpui::{TestAppContext, VisualTestContext, black, hsla, white};
use hegel::TestCase;
use hegel::generators as gs;

use super::super::cover_background::tests::cover;
use super::*;
use crate::testing;

/// Texels of a cover, blue, green, red and alpha.
const RED: [u8; 4] = [20, 20, 220, 255];
const BLUE: [u8; 4] = [220, 40, 20, 255];
const GREEN: [u8; 4] = [40, 200, 40, 255];
const GRAY: [u8; 4] = [128, 128, 128, 255];

/// The hues of the colors picked of `cover`, in degrees.
fn hues(cover: &RenderImage) -> Option<[i32; 4]> {
    let hue = |color| (Hsla::from(color).h * 360.).round() as i32 % 360;
    pick(cover).map(|colors| colors.map(hue))
}

#[test]
fn a_covers_colors_go_from_left_to_right_as_they_do_in_it() {
    let thirds = |colors: [[u8; 4]; 3]| cover(300, 300, move |x, _| colors[(x / 100) as usize]);
    let [first, .., last] = hues(&thirds([RED, GREEN, BLUE])).unwrap();
    assert_eq!((first, last), (0, 234));
    let [first, .., last] = hues(&thirds([BLUE, GREEN, RED])).unwrap();
    assert_eq!((first, last), (234, 0));
    // Two make four, blended in between.
    let [first, second, third, last] =
        pick(&cover(200, 200, |x, _| if x < 100 { RED } else { BLUE })).unwrap();
    assert!(first.r > second.r && second.r > third.r && third.r > last.r);
    assert!(first.b < second.b && second.b < third.b && third.b < last.b);
}

/// A little of a color on a gray or a black cover is what's picked.
#[test]
fn a_spot_of_color_is_picked_over_gray_and_black() {
    for around in [GRAY, [0, 0, 0, 255]] {
        let spot = cover(200, 200, |x, y| if x < 30 && y < 30 { RED } else { around });
        assert_eq!(hues(&spot), Some([0; 4]), "on {around:?}");
    }
}

#[test]
fn a_gray_or_clear_cover_has_no_colors() {
    assert!(pick(&cover(100, 100, |_, _| GRAY)).is_none());
    assert!(pick(&cover(100, 100, |x, _| [x as u8, x as u8, x as u8, 255])).is_none());
    assert!(
        pick(&cover(100, 100, |_, _| [200, 0, 0, 0])).is_none(),
        "clear"
    );
}

/// Any cover has colors, each a color, or none.
#[hegel::test]
fn any_cover_has_colors_or_none(tc: TestCase) {
    let side = || gs::integers::<u32>().min_value(1).max_value(120);
    let (width, height) = (tc.draw(side()), tc.draw(side()));
    let texel = gs::arrays::<_, u8, 4>(gs::integers::<u8>());
    let texels = tc.draw(gs::vecs(texel).min_size(1).max_size(12));
    let made = cover(width, height, |x, y| {
        texels[(x as usize * 7 + y as usize * 13) % texels.len()]
    });
    for color in pick(&made).into_iter().flatten() {
        for channel in [color.r, color.g, color.b] {
            assert!((0. ..=1.001).contains(&channel), "{color:?}");
        }
    }
}

/// A dark theme, or a light one, black and white.
fn theme(dark: bool, cx: &mut VisualTestContext) -> Theme {
    let theme = cx.update(|window, cx| Theme::get(window, cx));
    let (background, text) = if dark {
        (black(), white())
    } else {
        (white(), black())
    };
    Theme {
        dark,
        background,
        text,
        ..theme
    }
}

#[gpui::test]
fn colors_stand_out_in_dark_and_in_light_mode(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let of = |texel: [u8; 4]| cover(100, 100, move |_, _| texel);
    let covers = [of([60, 0, 0, 255]), of([255, 235, 235, 255]), of(RED)];
    for (dark, [least, most]) in [(true, WAVE_LIGHTNESS), (false, WAVE_LIGHTNESS_LIGHT)] {
        let theme = theme(dark, &mut cx);
        for cover in &covers {
            let mut colors = CoverColors::default();
            colors.follow(Some(cover));
            for color in colors.on(&theme).map(Hsla::from) {
                assert!(color.l > least - 0.01 && color.l < most + 0.01, "{color:?}");
                assert!(color.s > WAVE_SATURATION - 0.01, "{color:?}");
            }
        }
    }
}

/// With no cover, or a gray one, it glows in a gray of the theme's, and
/// once the cover changes, in its colors.
#[gpui::test]
fn colors_follow_the_cover(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let theme = theme(true, &mut cx);
    let gray = [Rgba::from(hsla(0., 0., WAVE_GRAY, 1.)); 4];
    let mut colors = CoverColors::default();
    let close = |[one, ..]: Colors, [other, ..]: Colors| {
        (one.r - other.r).abs() < 0.01 && (one.b - other.b).abs() < 0.01
    };
    assert!(close(colors.on(&theme), gray), "{:?}", colors.on(&theme));
    colors.follow(Some(&cover(50, 50, |_, _| GRAY)));
    assert!(close(colors.on(&theme), gray));
    colors.follow(Some(&cover(50, 50, |_, _| RED)));
    let [red, ..] = colors.on(&theme);
    assert!(red.r > 0.8 && red.b < 0.4, "{red:?}");
    colors.follow(None);
    assert!(close(colors.on(&theme), gray), "its cover gone");
}
