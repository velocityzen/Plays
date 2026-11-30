use gpui::{
    Bounds, CursorStyle, Edges, Modifiers, MouseButton, Point, TestAppContext, VisualTestContext,
    point,
};

use super::*;
use crate::ui::about::AboutView;
use crate::ui::testing::{self, find, open_settings, shows};

/// Every handle, as the window's frame puts them: the sides, then the
/// corners over their ends.
const HANDLES: [ResizeEdge; 8] = [
    ResizeEdge::Top,
    ResizeEdge::Right,
    ResizeEdge::Bottom,
    ResizeEdge::Left,
    ResizeEdge::TopLeft,
    ResizeEdge::TopRight,
    ResizeEdge::BottomRight,
    ResizeEdge::BottomLeft,
];

/// The pointer over each handle, in `HANDLES`' order: the way it resizes.
const POINTERS: [CursorStyle; 8] = [
    CursorStyle::ResizeUpDown,
    CursorStyle::ResizeLeftRight,
    CursorStyle::ResizeUpDown,
    CursorStyle::ResizeLeftRight,
    CursorStyle::ResizeUpLeftDownRight,
    CursorStyle::ResizeUpRightDownLeft,
    CursorStyle::ResizeUpLeftDownRight,
    CursorStyle::ResizeUpRightDownLeft,
];

/// Every way a window's sides can be tiled.
fn tilings() -> impl Iterator<Item = Tiling> {
    (0..16_u8).map(|sides| Tiling {
        top: sides & 1 != 0,
        right: sides & 2 != 0,
        bottom: sides & 4 != 0,
        left: sides & 8 != 0,
    })
}

/// The app draws the window's decorations from now on, its sides tiled so.
fn decorated(cx: &mut VisualTestContext, tiling: Tiling) {
    cx.simulate_decorations(Decorations::Client { tiling });
    cx.run_until_parked();
}

/// All of the window, its frame's margins too.
fn whole(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    Bounds::new(
        Point::default(),
        cx.update(|window, _| window.viewport_size()),
    )
}

/// The handles shown.
fn shown(cx: &mut VisualTestContext) -> Vec<ResizeEdge> {
    HANDLES
        .into_iter()
        .filter(|edge| shows(cx, name(*edge)))
        .collect()
}

/// Where the handle at `edge` goes in a window of `whole` size.
fn placed(edge: ResizeEdge, whole: Size<Pixels>) -> Bounds<Pixels> {
    let (width, height) = (whole.width, whole.height);
    let at = |x, y, size| Bounds::new(point(x, y), size);
    let corner = size(CORNER, CORNER);
    let none = px(0.);
    match edge {
        ResizeEdge::Top => at(none, none, size(width, EDGE)),
        ResizeEdge::Right => at(width - EDGE, none, size(EDGE, height)),
        ResizeEdge::Bottom => at(none, height - EDGE, size(width, EDGE)),
        ResizeEdge::Left => at(none, none, size(EDGE, height)),
        ResizeEdge::TopLeft => at(none, none, corner),
        ResizeEdge::TopRight => at(width - CORNER, none, corner),
        ResizeEdge::BottomRight => at(width - CORNER, height - CORNER, corner),
        ResizeEdge::BottomLeft => at(none, height - CORNER, corner),
    }
}

/// Press the mouse at `at` and let go.
fn press(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

#[test]
fn margins_and_rounding_go_by_the_sides_tiled() {
    let content = size(px(640.), px(360.));
    for tiling in tilings() {
        let decorations = Decorations::Client { tiling };
        let margins = margins(decorations);
        let sides = [margins.top, margins.right, margins.bottom, margins.left];
        let tiled = [tiling.top, tiling.right, tiling.bottom, tiling.left];
        assert_eq!(sides.map(|side| side == EDGE), tiled.map(|side| !side));
        assert!(sides.iter().all(|side| *side == EDGE || *side == px(0.)));

        let radii = radii(tiling);
        let rounded = |corner: Pixels, side: bool, beside: bool| {
            assert_eq!(corner == RADIUS, !side && !beside, "{tiling:?}");
            assert!(corner == RADIUS || corner == px(0.));
        };
        rounded(radii.top_left, tiling.top, tiling.left);
        rounded(radii.top_right, tiling.top, tiling.right);
        rounded(radii.bottom_right, tiling.bottom, tiling.right);
        rounded(radii.bottom_left, tiling.bottom, tiling.left);

        assert_eq!(handles(tiling).len(), {
            let sides = tiled.iter().filter(|side| !**side).count();
            let corners = (0..4).filter(|at| !tiled[*at] && !tiled[(at + 1) % 4]);
            sides + corners.count()
        });
        assert_eq!(
            around(content, decorations),
            size(
                content.width + margins.left + margins.right,
                content.height + margins.top + margins.bottom
            )
        );
    }
    assert_eq!(margins(Decorations::Server), Edges::default());
    assert_eq!(around(content, Decorations::Server), content);
}

#[gpui::test]
fn a_window_the_system_decorates_has_no_frame(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    assert!(!shows(&mut cx, "framed-window"));
    assert_eq!(shown(&mut cx), []);
    let set = cx.update(|window, _| (window.client_inset(), window.client_corner_radius()));
    assert_eq!(set, (None, None));
}

#[gpui::test]
fn the_app_frames_its_window_with_a_margin_that_resizes_it(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    decorated(&mut cx, Tiling::default());
    let whole = whole(&mut cx);
    let inside = find(&mut cx, "framed-window");
    assert_eq!(
        inside,
        Bounds::new(
            point(EDGE, EDGE),
            size(whole.size.width - EDGE * 2., whole.size.height - EDGE * 2.)
        )
    );
    let set = cx.update(|window, _| (window.client_inset(), window.client_corner_radius()));
    assert_eq!(set, (Some(EDGE), Some(RADIUS)));

    // Each handle, in its place, shows which way it resizes, and resizes
    // that way.
    for (edge, expected) in HANDLES.into_iter().zip(POINTERS) {
        let handle = find(&mut cx, name(edge));
        assert_eq!(handle, placed(edge, whole.size), "{edge:?}");
        let at = handle.center();
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.run_until_parked();
        let pointer = cx.update(|window, _| window.hovered_cursor_style());
        assert_eq!(pointer, Some(expected), "{edge:?}");
        press(&mut cx, at);
    }
    assert_eq!(cx.resized_from(), HANDLES);

    // A side's end resizes from the corner, and so does the window's
    // rounded corner, which isn't drawn.
    press(&mut cx, point(CORNER - px(2.), EDGE / 2.));
    press(&mut cx, point(EDGE + px(2.), EDGE + px(2.)));
    // In the window, past its corners, nothing resizes.
    press(&mut cx, point(CORNER + px(2.), EDGE + px(2.)));
    press(&mut cx, inside.center());
    assert_eq!(
        cx.resized_from()[HANDLES.len()..],
        [ResizeEdge::TopLeft, ResizeEdge::TopLeft]
    );
}

#[gpui::test]
fn tiled_sides_have_no_margin_nor_handles(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    // The left half of the screen, as GNOME tiles it.
    let left_half = Tiling {
        top: true,
        bottom: true,
        left: true,
        right: false,
    };
    decorated(&mut cx, left_half);
    let whole = whole(&mut cx);
    assert_eq!(
        find(&mut cx, "framed-window"),
        Bounds::new(
            Point::default(),
            size(whole.size.width - EDGE, whole.size.height)
        )
    );
    assert_eq!(shown(&mut cx), [ResizeEdge::Right]);

    decorated(&mut cx, Tiling::tiled());
    assert_eq!(
        find(&mut cx, "framed-window"),
        whole,
        "maximized or in full screen"
    );
    assert_eq!(shown(&mut cx), []);
}

#[gpui::test]
fn settings_are_resized_by_their_frame_and_about_isnt(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let mut settings = open_settings(&mut cx);
    decorated(&mut settings, Tiling::default());
    assert_eq!(
        find(&mut settings, "framed-window").origin,
        point(EDGE, EDGE)
    );
    assert_eq!(shown(&mut settings), HANDLES);
    let corner = find(&mut settings, "resize-bottom-right").center();
    press(&mut settings, corner);
    assert_eq!(settings.resized_from(), [ResizeEdge::BottomRight]);

    cx.update(|_, cx| AboutView::open_window(cx));
    cx.run_until_parked();
    let about = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<AboutView>())
        .expect("an About window");
    let mut about = VisualTestContext::from_window(about.into(), &cx);
    decorated(&mut about, Tiling::default());
    assert_eq!(find(&mut about, "framed-window").origin, point(EDGE, EDGE));
    assert_eq!(shown(&mut about), [], "About keeps its size");
}

#[gpui::test]
fn a_handle_takes_the_press_from_the_window_under_it(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    decorated(&mut cx, Tiling::default());
    let moves = |cx: &mut VisualTestContext| {
        window
            .read_with(cx, |workspace, _| workspace.window_moves())
            .unwrap()
    };
    // Over the empty window's rounded corner, a drag resizes the window
    // rather than moving it, as one from the empty window would.
    let by = point(px(40.), px(40.));
    testing::drag_from(&mut cx, point(EDGE + px(2.), EDGE + px(2.)), by);
    cx.run_until_parked();
    assert_eq!(cx.resized_from(), [ResizeEdge::TopLeft]);
    assert_eq!(moves(&mut cx), 0);
    testing::drag_from(&mut cx, point(CORNER + px(8.), CORNER + px(8.)), by);
    cx.run_until_parked();
    assert_eq!(moves(&mut cx), 1, "past the corner, it moves");
    assert_eq!(cx.resized_from(), [ResizeEdge::TopLeft]);
}

#[gpui::test]
fn a_floating_window_has_a_rounded_outline_and_a_shadow(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    let border = cx.update(|window, cx| Theme::get(window, cx).border);
    decorated(&mut cx, Tiling::default());
    let inside = find(&mut cx, "framed-window");
    // gpui draws a border as a quad for each side, each cut to that side.
    let outlines = |cx: &mut VisualTestContext| {
        let mut outlines = cx
            .update(|window, _| window.painted_borders())
            .into_iter()
            .filter(|(bounds, ..)| *bounds == inside)
            .collect::<Vec<_>>();
        outlines.dedup();
        outlines
    };
    let shadows = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.painted_shadows())
            .into_iter()
            .map(|(bounds, radii, blur, color)| (bounds, radii, blur, color.a))
            .collect::<Vec<_>>()
    };
    let one = px(1.);
    assert_eq!(
        outlines(&mut cx),
        [(inside, Edges::all(one), border, Corners::all(RADIUS))]
    );
    // Over what fills the window, as video does to its edges.
    let quads = cx.update(|window, _| window.painted_quads());
    let last = |filled: bool| {
        quads
            .iter()
            .rposition(|(bounds, background)| {
                *bounds == inside && background.is_transparent() != filled
            })
            .expect("a quad")
    };
    assert!(last(true) < last(false), "the outline is over what's in it");
    assert_eq!(
        shadows(&mut cx),
        [(
            Bounds::new(inside.origin + SHADOW_OFFSET, inside.size),
            Corners::all(RADIUS),
            SHADOW_BLUR,
            SHADOW_OPACITY
        )]
    );

    // Tiled left, the outline isn't by the left, nor rounded there, and
    // there's no shadow.
    let tiling = Tiling {
        left: true,
        ..Tiling::default()
    };
    decorated(&mut cx, tiling);
    let inside = find(&mut cx, "framed-window");
    let none = px(0.);
    let outline = cx
        .update(|window, _| window.painted_borders())
        .into_iter()
        .find(|(bounds, ..)| *bounds == inside);
    assert_eq!(
        outline,
        Some((
            inside,
            Edges {
                left: none,
                ..Edges::all(one)
            },
            border,
            Corners {
                top_left: none,
                bottom_left: none,
                ..Corners::all(RADIUS)
            }
        ))
    );
    assert_eq!(shadows(&mut cx), []);
}
