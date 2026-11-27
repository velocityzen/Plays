//! What a scrollable panel too short for what's in it scrolls, and how
//! each look draws under it.

use gpui::prelude::*;
use gpui::{
    Context, Pixels, ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext, Window, div,
    point, px,
};

use super::Panel;
use crate::app;
use crate::ui::testing::find;

const ROWS: usize = 10;
const ROW: Pixels = px(30.);
/// The room inside each panel's top and bottom.
const PADDING: Pixels = px(8.);

/// Two panels side by side, drawn from one place, each `ROWS` rows and at
/// most `tall`, both scrollable or neither.
struct Panels {
    tall: Pixels,
    scrollable: bool,
}

impl Render for Panels {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_start()
            .gap_4()
            .p_4()
            .children(["left", "right"].map(|side| column(side, self.tall, self.scrollable)))
    }
}

/// `side`'s panel, its rows tagged `side-0` and on, reading "side 0" and
/// on.
fn column(side: &'static str, tall: Pixels, scrollable: bool) -> Panel {
    Panel::new()
        .id(side)
        .w(px(120.))
        .max_h(tall)
        .py(PADDING)
        .when(scrollable, Panel::scrollable)
        .children((0..ROWS).map(|at| {
            div()
                .debug_selector(move || format!("{side}-{at}"))
                .h(ROW)
                .child(format!("{side} {at}"))
        }))
}

/// A window of two scrollable panels at most `tall`.
fn open(cx: &mut TestAppContext, tall: Pixels) -> &mut VisualTestContext {
    open_with(cx, tall, true)
}

fn open_with(cx: &mut TestAppContext, tall: Pixels, scrollable: bool) -> &mut VisualTestContext {
    cx.update(app::set_up_for_tests);
    let (_, cx) = cx.add_window_view(move |_, _| Panels { tall, scrollable });
    cx.run_until_parked();
    cx
}

/// Turn the wheel over the middle of the element tagged `over`, `times`
/// times, as if to see further down.
fn wheel(cx: &mut VisualTestContext, over: &'static str, times: usize) {
    for _ in 0..times {
        let position = find(cx, over).center();
        cx.simulate_event(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
            ..ScrollWheelEvent::default()
        });
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_scrollable_panel_too_short_for_whats_in_it_scrolls_to_the_rest(cx: &mut TestAppContext) {
    let cx = open(cx, px(100.));
    let panel = find(cx, "left");
    assert_eq!(panel.size.height, px(100.), "no taller than it may be");
    assert!(
        find(cx, "left-9").top() > panel.bottom(),
        "its last row out of sight"
    );
    wheel(cx, "left", 20);
    assert_eq!(find(cx, "left"), panel, "the panel itself stays put");
    let (first, last) = (find(cx, "left-0"), find(cx, "left-9"));
    assert!(
        panel.top() + PADDING <= last.top() && last.bottom() <= panel.bottom() - PADDING,
        "its last row in sight, inside its padding: {last:?} in {panel:?}"
    );
    assert!(first.bottom() < panel.top(), "its first gone up: {first:?}");
}

#[gpui::test]
fn a_scrollable_panel_shows_what_scrolls_only_inside_its_padding(cx: &mut TestAppContext) {
    let cx = open(cx, px(100.));
    wheel(cx, "left", 1);
    let panel = find(cx, "left");
    let clips: Vec<_> = cx
        .update(|window, _| window.painted_text_clips())
        .into_iter()
        .filter(|(text, _)| text.starts_with("left"))
        .collect();
    assert!(!clips.is_empty(), "its rows are drawn");
    for (text, clip) in clips {
        assert!(
            panel.top() + PADDING <= clip.top() && clip.bottom() <= panel.bottom() - PADDING,
            "{text:?} clipped to {clip:?}, inside {panel:?}'s padding"
        );
    }
}

#[gpui::test]
fn panels_drawn_from_one_place_scroll_on_their_own(cx: &mut TestAppContext) {
    let cx = open(cx, px(100.));
    let right = find(cx, "right-0");
    wheel(cx, "left", 3);
    assert!(
        find(cx, "left-0").top() < right.top(),
        "the left one scrolls"
    );
    assert_eq!(find(cx, "right-0"), right, "the right one doesn't");
}

#[gpui::test]
fn a_panel_not_made_scrollable_keeps_what_doesnt_fit_out_of_sight(cx: &mut TestAppContext) {
    let cx = open_with(cx, px(100.), false);
    let (panel, first) = (find(cx, "left"), find(cx, "left-0"));
    assert_eq!(panel.size.height, px(100.), "no taller than it may be");
    wheel(cx, "left", 20);
    assert_eq!(find(cx, "left-0"), first, "nothing in it moves");
    assert!(
        find(cx, "left-9").top() > panel.bottom(),
        "its last row still out of sight"
    );
}

#[gpui::test]
fn a_scrollable_panel_with_room_for_whats_in_it_stays_put(cx: &mut TestAppContext) {
    let cx = open(cx, px(400.));
    let (panel, first) = (find(cx, "left"), find(cx, "left-0"));
    assert!(panel.size.height < px(400.), "as tall as its rows");
    wheel(cx, "left", 3);
    assert_eq!(find(cx, "left-0"), first);
}

/// How each look draws the picture under an overlay panel, drawn off
/// screen by the renderer windows use on macOS (Linux's has the same
/// shaders in WGSL).
#[cfg(target_os = "macos")]
mod looks {
    use gpui::{
        BackdropStyle, Background, Bounds, Corners, DevicePixels, Pixels, black, hsla, point, px,
        size, white,
    };

    use crate::settings::PanelLook;
    use crate::ui::theme::backdrop;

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

    fn look(look: PanelLook) -> BackdropStyle {
        backdrop::for_look(look).expect("a backdrop")
    }

    /// Draw `under`, then the panel with `style` over it.
    fn draw(under: &[(Bounds<Pixels>, Background)], style: BackdropStyle) -> Picture {
        let panel = (
            rect(LEFT, TOP, 320., BOTTOM - TOP),
            Corners::all(px(16.)),
            style,
        );
        Picture(gpui::render_offscreen(
            size(DevicePixels(WIDTH), DevicePixels(HEIGHT)),
            under,
            &[],
            &[panel],
        ))
    }

    struct Picture(Vec<[f32; 4]>);

    impl Picture {
        fn rgb(&self, x: i32, y: i32) -> [f32; 3] {
            let [r, g, b, _] = self.0[(y * WIDTH + x) as usize];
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
}
