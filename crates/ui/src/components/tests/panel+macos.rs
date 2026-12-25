use gpui::{
    BackdropStyle, Background, Bounds, Corners, DevicePixels, Pixels, black, hsla, point, px, size,
    white,
};

use crate::theme::PanelLook;
use crate::theme::backdrop;

const WIDTH: i32 = 400;
const HEIGHT: i32 = 240;
/// The panel, across the middle: its middle row, and the rows of its
/// top and bottom edges.
const LEFT: f32 = 40.;
const TOP: f32 = 100.;
const BOTTOM: f32 = 160.;
const MIDDLE: i32 = 130;

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// `look`'s in dark mode.
fn look(look: PanelLook) -> BackdropStyle {
    backdrop::for_look(look, true).expect("a backdrop")
}

/// The panel, with `style`.
fn panel(style: BackdropStyle) -> (Bounds<Pixels>, Corners<Pixels>, BackdropStyle) {
    (
        rect(LEFT, TOP, 320., BOTTOM - TOP),
        Corners::all(px(16.)),
        style,
    )
}

/// Draw `under`, then the panel with `style` over it.
fn draw(under: &[(Bounds<Pixels>, Background)], style: BackdropStyle) -> Picture {
    Picture(gpui::render_offscreen(
        size(DevicePixels(WIDTH), DevicePixels(HEIGHT)),
        under,
        &[],
        &[panel(style)],
    ))
}

/// Draw `under`, clear `holes` in it as see-through video does, then the
/// panel with `style` over them: the window is clear where nothing's
/// drawn, as a see-through one is.
fn draw_holed(
    under: &[(Bounds<Pixels>, Background)],
    holes: &[Bounds<Pixels>],
    style: BackdropStyle,
) -> Picture {
    let holes: Vec<_> = holes
        .iter()
        .map(|hole| (*hole, Corners::default()))
        .collect();
    Picture(gpui::render_offscreen_holed(
        size(DevicePixels(WIDTH), DevicePixels(HEIGHT)),
        under,
        &holes,
        &[],
        &[panel(style)],
    ))
}

/// The looks drawn with a backdrop.
const BACKDROPS: [PanelLook; 4] = [
    PanelLook::Frosted,
    PanelLook::Glass,
    PanelLook::Glow,
    PanelLook::Tint,
];

/// How much of what's behind the window shows through a panel with
/// `style` where the window under it is clear: as much as it darkens and
/// tints what's drawn.
fn through(style: BackdropStyle) -> f32 {
    (style.brightness * (1. - style.tint.a)).clamp(0., 1.)
}

struct Picture(Vec<[f32; 4]>);

impl Picture {
    /// The pixel at `x`, `y`, as drawn: its colors multiplied by its
    /// alpha.
    fn pixel(&self, x: i32, y: i32) -> [f32; 4] {
        self.0[(y * WIDTH + x) as usize]
    }

    fn rgb(&self, x: i32, y: i32) -> [f32; 3] {
        let [r, g, b, _] = self.pixel(x, y);
        [r, g, b]
    }

    fn luma(&self, x: i32, y: i32) -> f32 {
        let [r, g, b] = self.rgb(x, y);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }
}

/// Black on the left, white from the middle on.
fn black_and_white() -> Vec<(Bounds<Pixels>, Background)> {
    vec![
        (rect(0., 0., 400., 240.), black().into()),
        (rect(200., 0., 200., 240.), white().into()),
    ]
}

#[test]
fn frosted_blurs_and_dims_what_is_under_it_and_only_that() {
    let picture = draw(&black_and_white(), look(PanelLook::Frosted));
    let (dark, light) = (picture.luma(150, MIDDLE), picture.luma(250, MIDDLE));
    let (near_dark, near_light) = (picture.luma(194, MIDDLE), picture.luma(206, MIDDLE));
    assert!(
        light > dark + 0.2,
        "it shows which side is light: {dark} {light}"
    );
    assert!(
        near_light - near_dark < (light - dark) / 2.,
        "the edge under it blurs: {near_dark} {near_light}, sides {dark} {light}"
    );
    assert!(light < 0.8, "and dims: {light}");
    assert!(
        picture.luma(199, 40) < 0.01 && picture.luma(200, 40) > 0.99,
        "the edge above it stays sharp: {} {}",
        picture.luma(199, 40),
        picture.luma(200, 40)
    );
}

#[test]
fn tint_takes_the_colors_around_and_shows_nothing_of_their_shapes() {
    // Red stripes on black, 4 pixels each.
    let mut under = vec![(rect(0., 0., 400., 240.), black().into())];
    under.extend((0..50).map(|i| {
        (
            rect(i as f32 * 8., 0., 4., 240.),
            hsla(0., 1., 0.5, 1.).into(),
        )
    }));
    let picture = draw(&under, look(PanelLook::Tint));
    let reds: Vec<f32> = (100..300).map(|x| picture.rgb(x, MIDDLE)[0]).collect();
    let (low, high) = reds
        .iter()
        .fold((1f32, 0f32), |(low, high), &r| (low.min(r), high.max(r)));
    assert!(high - low < 0.02, "no stripes: reds from {low} to {high}");
    let [r, g, b] = picture.rgb(200, MIDDLE);
    assert!(r > g + 0.1 && r > b + 0.1, "but their color: {r} {g} {b}");
}

#[test]
fn glass_has_a_lit_polished_edge_that_bends_light() {
    let gray = [(rect(0., 0., 400., 240.), hsla(0., 0., 0.3, 1.).into())];
    let picture = draw(&gray, look(PanelLook::Glass));
    let (rim, middle) = (picture.luma(200, TOP as i32), picture.luma(200, MIDDLE));
    assert!(rim > middle + 0.1, "a rim of light: {rim} over {middle}");

    let picture = draw(&black_and_white(), look(PanelLook::Glass));
    let step = |y: i32| picture.luma(200, y) - picture.luma(199, y);
    assert!(
        step(TOP as i32) > 2. * step(MIDDLE),
        "its edge is clear where its top is frosted: {} {}",
        step(TOP as i32),
        step(MIDDLE)
    );

    // A white bar just inside the panel shows at its edge, as the edge
    // magnifies what's under it.
    let under = [
        (rect(0., 0., 400., 240.), black().into()),
        (rect(LEFT + 5., 0., 2., 240.), white().into()),
    ];
    let flat = BackdropStyle {
        refraction: px(0.),
        ..look(PanelLook::Glass)
    };
    let (bent, straight) = (
        draw(&under, look(PanelLook::Glass)).luma(LEFT as i32 + 1, MIDDLE),
        draw(&under, flat).luma(LEFT as i32 + 1, MIDDLE),
    );
    assert!(
        bent > straight + 0.1,
        "the bar shows at the edge: {bent} over {straight}"
    );
}

#[test]
fn glow_lights_up_around_it_with_the_colors_there() {
    let red = hsla(0., 1., 0.25, 1.);
    let under = [(rect(0., 0., 400., 240.), red.into())];
    let (glow, frosted) = (
        draw(&under, look(PanelLook::Glow)),
        draw(&under, look(PanelLook::Frosted)),
    );
    let background = frosted.rgb(200, 230)[0];
    let near = BOTTOM as i32 + 6;
    let [r, g, _] = glow.rgb(200, near);
    assert!(r > background + 0.05, "a red halo: {r} over {background}");
    assert!(r > g + 0.3, "red: {r} {g}");
    assert!(
        (glow.rgb(200, 230)[0] - background).abs() < 0.01,
        "that fades away: {}",
        glow.rgb(200, 230)[0]
    );
    assert!(
        (frosted.rgb(200, near)[0] - background).abs() < 0.01,
        "frosted has none: {}",
        frosted.rgb(200, near)[0]
    );
}

#[test]
fn over_a_clear_window_each_look_lets_what_is_behind_it_show_through_darkened() {
    for panel_look in BACKDROPS {
        let style = look(panel_look);
        let picture = draw_holed(&[], &[], style);
        let [r, g, b, a] = picture.pixel(200, MIDDLE);
        let shown = 1. - through(style);
        assert!(
            (a - shown).abs() < 0.01,
            "{panel_look:?} shows as much as it darkens: {a}, not {shown}"
        );
        assert!(
            r.max(g).max(b) < 0.01,
            "{panel_look:?} is its black tint: {r} {g} {b}"
        );
        assert_eq!(
            picture.pixel(200, 40),
            [0.; 4],
            "{panel_look:?} leaves the window clear around it"
        );
        let [.., halo] = picture.pixel(200, BOTTOM as i32 + 6);
        assert!(halo < 0.01, "{panel_look:?} has no dark halo: {halo}");
    }

    // A tint shows as itself, over what's behind the window.
    let blue = BackdropStyle {
        tint: hsla(2. / 3., 1., 0.5, 0.3),
        ..look(PanelLook::Frosted)
    };
    let [r, g, b, a] = draw_holed(&[], &[], blue).pixel(200, MIDDLE);
    let shown = 1. - through(blue);
    assert!((a - shown).abs() < 0.01, "{a}, not {shown}");
    assert!(
        r.max(g) < 0.01 && (b - 0.3).abs() < 0.01,
        "a third blue: {r} {g} {b}"
    );

    // Glass's rim still lights its edge.
    let picture = draw_holed(&[], &[], look(PanelLook::Glass));
    let (rim, middle) = (picture.luma(200, TOP as i32), picture.luma(200, MIDDLE));
    assert!(rim > middle + 0.1, "a rim of light: {rim} over {middle}");
}

#[test]
fn over_a_hole_in_the_window_a_panel_lets_what_is_behind_it_through_only_there() {
    // White, a hole in its left half.
    let white = [(rect(0., 0., 400., 240.), white().into())];
    let hole = rect(0., 0., 200., 240.);
    for panel_look in BACKDROPS {
        let style = look(panel_look);
        let picture = draw_holed(&white, &[hole], style);
        let (clear, drawn) = (draw_holed(&[], &[], style), draw_holed(&white, &[], style));
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02);
        assert!(
            near(picture.pixel(50, MIDDLE), clear.pixel(50, MIDDLE)),
            "{panel_look:?} over the hole is as over a clear window: {:?} {:?}",
            picture.pixel(50, MIDDLE),
            clear.pixel(50, MIDDLE)
        );
        assert!(
            near(picture.pixel(350, MIDDLE), drawn.pixel(350, MIDDLE)),
            "{panel_look:?} away from it is as it was: {:?} {:?}",
            picture.pixel(350, MIDDLE),
            drawn.pixel(350, MIDDLE)
        );
        let alphas: Vec<f32> = (50..350).map(|x| picture.pixel(x, MIDDLE)[3]).collect();
        assert!(
            alphas.windows(2).all(|pair| pair[1] >= pair[0] - 0.005),
            "{panel_look:?} shows more of itself the less clear the window: {alphas:?}"
        );
    }

    // What's drawn by the hole isn't darkened by it: the white beside it,
    // frosted into it or averaged with what's around, is as bright as far
    // from it, only less of it covering. In the hole, where nothing is
    // under the panel.
    for panel_look in [PanelLook::Frosted, PanelLook::Tint] {
        let style = look(panel_look);
        let picture = draw_holed(&white, &[hole], style);
        let [r, _, _, a] = picture.pixel(185, MIDDLE);
        let drawn = 1. - (1. - a) / through(style);
        assert!(
            drawn > 0.2 && drawn < 0.9,
            "{panel_look:?} partly drawn: {drawn}"
        );
        let far = picture.rgb(350, MIDDLE)[0];
        assert!(
            (r / drawn - far).abs() < 0.03,
            "{panel_look:?} as bright: {} and {far}",
            r / drawn
        );
    }
}

#[test]
fn a_speck_of_color_by_a_clear_window_lights_glow_only_as_far_as_it_covers() {
    // A red speck above the panel, the window clear all round it.
    let speck = [(rect(196., 56., 8., 8.), hsla(0., 1., 0.5, 1.).into())];
    let edge = TOP as i32 + 1;
    let [r, g, b] = draw_holed(&speck, &[], look(PanelLook::Glow)).rgb(200, edge);
    let [clear, ..] = draw_holed(&[], &[], look(PanelLook::Glow)).rgb(200, edge);
    assert!(
        (r - clear).abs() < 0.05,
        "its edge barely red: {r} {g} {b}, {clear} with no speck"
    );
}

#[test]
fn over_what_is_drawn_a_panel_and_an_icon_leave_the_window_opaque_and_no_more() {
    // A window that isn't opaque, as a see-through one, shows what's
    // behind it as much as its alpha is short of 1, and takes it away
    // where it's past 1: a panel shows dark, an icon dim. Black on the
    // left, white from the middle on, a white icon on the black above the
    // panel.
    let icon = (rect(20., 20., 24., 24.), false);
    for panel_look in BACKDROPS {
        let picture = Picture(gpui::render_offscreen_holed(
            size(DevicePixels(WIDTH), DevicePixels(HEIGHT)),
            &black_and_white(),
            &[],
            &[icon],
            &[panel(look(panel_look))],
        ));
        let (least, most) = picture
            .0
            .iter()
            .fold((f32::MAX, f32::MIN), |(least, most), [.., a]| {
                (least.min(*a), most.max(*a))
            });
        assert!(
            (least - 1.).abs() < 1e-3 && (most - 1.).abs() < 1e-3,
            "{panel_look:?} leaves the window opaque: alpha {least} to {most}"
        );
        let [r, g, b, a] = picture.pixel(32, 32);
        assert!(
            [r, g, b, a]
                .iter()
                .all(|channel| (channel - 1.).abs() < 1e-3),
            "{panel_look:?} leaves the icon white: {r} {g} {b} {a}"
        );
    }

    // Half covered, then half of what's left: three quarters, what's
    // behind showing through as much as nothing covers it.
    let half = hsla(0., 0., 0., 0.5);
    let picture = Picture(gpui::render_offscreen(
        size(DevicePixels(WIDTH), DevicePixels(HEIGHT)),
        &[
            (rect(0., 0., 300., 240.), half.into()),
            (rect(100., 0., 300., 240.), half.into()),
        ],
        &[],
        &[],
    ));
    let ([.., once], [.., twice]) = (picture.pixel(50, MIDDLE), picture.pixel(200, MIDDLE));
    assert!((once - 0.5).abs() < 1e-3, "half: {once}");
    assert!((twice - 0.75).abs() < 1e-3, "three quarters: {twice}");
}

#[test]
fn each_look_is_dark_in_dark_mode_and_light_in_light_mode_whatever_is_under_it() {
    for look in BACKDROPS {
        for (dark, right) in [(true, 0.0..0.5), (false, 0.5..1.01)] {
            let picture = draw(&black_and_white(), backdrop::for_look(look, dark).unwrap());
            let (left, bright) = (picture.luma(110, MIDDLE), picture.luma(290, MIDDLE));
            assert!(
                right.contains(&left) && right.contains(&bright),
                "{look:?}, dark {dark}: {left} on black, {bright} on white"
            );
            assert!(
                bright > left,
                "{look:?}, dark {dark}: it shows which is which"
            );
        }
    }
}
