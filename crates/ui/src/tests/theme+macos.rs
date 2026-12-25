use gpui::{
    BackdropStyle, Background, Bounds, Corners, DevicePixels, Hsla, Pixels, hsla, point, px, size,
};

use crate::theme::{PanelLook, backdrop};

const WIDTH: i32 = 400;
const HEIGHT: i32 = 200;
/// A name across the middle, as tall as a line, and a point just under it
/// and one well away.
const NAME: [f32; 4] = [140., 90., 120., 20.];
const UNDER: (i32, i32) = (200, 113);
const AWAY: (i32, i32) = (200, 180);
const MIDDLE: (i32, i32) = (200, 100);

fn rect([x, y, width, height]: [f32; 4]) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn blue() -> Hsla {
    hsla(2. / 3., 1., 0.5, 1.)
}

/// All of the window `color`.
fn all(color: Hsla) -> Vec<(Bounds<Pixels>, Background)> {
    vec![(rect([0., 0., WIDTH as f32, HEIGHT as f32]), color.into())]
}

/// The name, a pill, glowing with `style`.
fn name(style: BackdropStyle) -> (Bounds<Pixels>, Corners<Pixels>, BackdropStyle) {
    (rect(NAME), Corners::all(px(NAME[3] / 2.)), style)
}

/// Draw `under`, then the name glowing with `style` over it: the window
/// clear where nothing's drawn, as a see-through one is.
fn draw(under: &[(Bounds<Pixels>, Background)], style: BackdropStyle) -> Picture {
    Picture(gpui::render_offscreen_holed(
        size(DevicePixels(WIDTH), DevicePixels(HEIGHT)),
        under,
        &[],
        &[],
        &[name(style)],
    ))
}

/// `under` drawn alone.
fn plain(under: &[(Bounds<Pixels>, Background)]) -> Picture {
    Picture(gpui::render_offscreen_holed(
        size(DevicePixels(WIDTH), DevicePixels(HEIGHT)),
        under,
        &[],
        &[],
        &[],
    ))
}

struct Picture(Vec<[f32; 4]>);

impl Picture {
    /// The pixel at `x`, `y`, as drawn: its colors multiplied by its
    /// alpha.
    fn pixel(&self, (x, y): (i32, i32)) -> [f32; 4] {
        self.0[(y * WIDTH + x) as usize]
    }
}

/// Whether `a` and `b` are the same pixel, as near as drawing comes.
fn same(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
}

#[test]
fn the_name_glows_round_in_the_accent_the_picture_under_it_as_it_is() {
    let gray = all(hsla(0., 0., 0.2, 1.));
    let picture = draw(&gray, backdrop::front_name(blue()));
    let unchanged = plain(&gray).pixel(MIDDLE);
    let [r, g, b, _] = picture.pixel(UNDER);
    assert!(
        b > unchanged[2] + 0.1,
        "a glow under it: {b} over {unchanged:?}"
    );
    assert!(b > r + 0.1 && b > g + 0.1, "blue: {r} {g} {b}");
    assert!(
        same(picture.pixel(AWAY), unchanged),
        "that fades away: {:?}",
        picture.pixel(AWAY)
    );
    assert!(
        same(picture.pixel(MIDDLE), unchanged),
        "the picture under the name as it is: {:?}",
        picture.pixel(MIDDLE)
    );
}

#[test]
fn over_a_colorful_picture_the_name_glows_in_the_accent_not_the_pictures_colors() {
    let red = all(hsla(0., 1., 0.25, 1.));
    let [red_r, _, red_b, _] = plain(&red).pixel(UNDER);
    // What a glow adds to red just under the name: its red and its blue.
    let added = |style| {
        let [r, _, b, _] = draw(&red, style).pixel(UNDER);
        (r - red_r, b - red_b)
    };
    let (r, b) = added(backdrop::front_name(blue()));
    assert!(b > 0.1 && r < 0.01, "blue, not red: {r} {b}");
    // A glow of no color of its own, as Glow panels have, glows red.
    let colorless = BackdropStyle {
        glow_color: Hsla::transparent_black(),
        ..backdrop::front_name(blue())
    };
    let (r, b) = added(colorless);
    assert!(r > 0.05 && b < 0.01, "red, not blue: {r} {b}");
    let glow = BackdropStyle {
        edge: px(0.),
        ..backdrop::for_look(PanelLook::Glow, true).unwrap()
    };
    let (r, b) = added(glow);
    assert!(r > 0.05 && b < 0.01, "as Glow panels do: {r} {b}");
}

#[test]
fn over_a_clear_window_the_name_still_glows_in_the_accent_and_a_colorless_glow_doesnt() {
    let [r, g, b, a] = draw(&[], backdrop::front_name(blue())).pixel(UNDER);
    assert!(a > 0.1, "a glow under it: {a}");
    assert!(b > r + 0.1 && b > g + 0.1, "blue: {r} {g} {b}");
    assert_eq!(
        draw(&[], backdrop::front_name(blue())).pixel(AWAY),
        [0.; 4],
        "the window clear away from it"
    );
    let colorless = BackdropStyle {
        glow_color: Hsla::transparent_black(),
        ..backdrop::front_name(blue())
    };
    let [.., a] = draw(&[], colorless).pixel(UNDER);
    assert!(a < 0.01, "none without a color: {a}");
}
