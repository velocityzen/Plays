use gpui::{
    Bounds, Context, CursorStyle, Edges, Modifiers, MouseButton, Point, Render, TestAppContext,
    VisualTestContext, point,
};

use super::*;
use crate::app;
use crate::player_window::TOOLBAR_SPACE;
use crate::testing::{self, click, find, open_about, open_settings, painted, shows};
#[cfg(debug_assertions)]
use crate::ui::gallery::GalleryView;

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

    let mut about = open_about(&mut cx);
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
            .view()
            .read_with(cx, |view, _| view.window_moves())
            .unwrap()
    };
    // Over the empty window's rounded corner, a drag resizes the window
    // rather than moving it, as one from the empty window would.
    let by = point(px(40.), px(40.));
    testing::drag_from(&mut cx, point(EDGE + px(2.), EDGE + px(2.)), by);
    cx.run_until_parked();
    assert_eq!(cx.resized_from(), [ResizeEdge::TopLeft]);
    assert_eq!(moves(&mut cx), 0);
    // Past it, and below the toolbar where there's one, it moves.
    let past = point(CORNER + px(8.), TOOLBAR_SPACE + CORNER + px(8.));
    testing::drag_from(&mut cx, past, by);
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

/// A framed window with nothing in it but its title bar, which resizes if
/// it says so.
struct Titled(bool);

impl Render for Titled {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let bar = title_bar(Some("Title".into()), self.0, window);
        framed(div().size_full().children(bar), self.0, window, &theme)
    }
}

/// A framed window all of which moves it.
struct Moving;

impl Render for Moving {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let all = div()
            .id("moving")
            .debug_selector(|| "moving".into())
            .size_full();
        framed(moves_window(all), true, window, &theme)
    }
}

/// `view` in a window of its own, drawn.
fn open<V: Render>(view: V, cx: &mut TestAppContext) -> VisualTestContext {
    cx.update(app::set_up_for_tests);
    let window = cx.add_window(|_, _| view);
    let cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    cx
}

const BUTTONS: [&str; 3] = ["minimize-window", "zoom-window", "close-window"];

#[gpui::test]
fn where_the_system_draws_the_decorations_there_are_no_buttons_title_bar_or_room_for_them(
    cx: &mut TestAppContext,
) {
    let mut cx = open(Titled(true), cx);
    assert!(!shows(&mut cx, "title-bar"));
    for button in BUTTONS {
        assert!(!shows(&mut cx, button), "{button}");
    }
    cx.update(|window, _| {
        for resizable in [true, false] {
            assert_eq!(buttons_room(resizable, window), px(0.), "{resizable}");
        }
    });
}

#[gpui::test]
fn the_title_bar_shows_the_title_dragging_it_moves_the_window_and_its_buttons_do_what_they_show(
    cx: &mut TestAppContext,
) {
    let mut cx = open(Titled(true), cx);
    decorated(&mut cx, Tiling::default());
    let bar = find(&mut cx, "title-bar");
    assert_eq!(bar.size.height, TOOLBAR_HEIGHT);
    assert!(
        painted(&mut cx)
            .iter()
            .any(|(text, at)| text == "Title" && bar.contains(&at.center())),
        "titled"
    );
    // The buttons follow it, in order, a gap apart.
    let mut left = bar.right();
    for button in BUTTONS {
        let at = find(&mut cx, button);
        assert_eq!(at.left(), left + BUTTONS_GAP, "{button}");
        left = at.right();
    }

    click(&mut cx, "title-bar");
    assert_eq!(cx.moves(), 1);
    click(&mut cx, "minimize-window");
    assert!(cx.is_minimized());
    click(&mut cx, "zoom-window");
    assert!(cx.update(|window, _| window.is_maximized()));
    click(&mut cx, "zoom-window");
    assert!(!cx.update(|window, _| window.is_maximized()));
    assert_eq!(cx.moves(), 1, "the buttons don't move it");

    click(&mut cx, "close-window");
    assert!(cx.windows().is_empty(), "closed");
}

#[gpui::test]
fn a_window_that_doesnt_resize_has_close_alone(cx: &mut TestAppContext) {
    let mut cx = open(Titled(false), cx);
    decorated(&mut cx, Tiling::default());
    assert!(!shows(&mut cx, "minimize-window"));
    assert!(!shows(&mut cx, "zoom-window"));
    let bar = find(&mut cx, "title-bar");
    assert_eq!(
        find(&mut cx, "close-window").left(),
        bar.right() + BUTTONS_GAP
    );
    click(&mut cx, "close-window");
    assert!(cx.windows().is_empty(), "closed");
}

#[gpui::test]
fn its_buttons_keep_presses_from_what_is_under_them(cx: &mut TestAppContext) {
    let mut cx = open(Moving, cx);
    decorated(&mut cx, Tiling::default());
    click(&mut cx, "moving");
    assert_eq!(cx.moves(), 1);
    click(&mut cx, "zoom-window");
    assert!(cx.update(|window, _| window.is_maximized()));
    assert_eq!(cx.moves(), 1, "what's under it doesn't move the window");
}

/// The player window, Settings, About and, in a debug build, the gallery,
/// the app drawing each one's decorations: each with what runs along its
/// top up to the buttons, and its first button.
fn every_window(cx: &mut TestAppContext) -> Vec<(VisualTestContext, &'static str, &'static str)> {
    let (_, mut player) = testing::start(cx);
    let settings = open_settings(&mut player);
    let about = open_about(&mut player);
    // The toolbar ends in Settings' button; macOS has a menu bar instead.
    let toolbar = cfg!(not(target_os = "macos")).then_some((player, "settings", "minimize-window"));
    let mut windows: Vec<_> = toolbar
        .into_iter()
        .chain([
            (settings, "settings-title", "minimize-window"),
            (about, "title-bar", "close-window"),
        ])
        .collect();
    // Only a debug build has the gallery.
    #[cfg(debug_assertions)]
    windows.push((gallery(cx), "title-bar", "minimize-window"));
    for (window, _, _) in &mut windows {
        decorated(window, Tiling::default());
    }
    windows
}

/// The gallery, opened.
#[cfg(debug_assertions)]
fn gallery(cx: &mut TestAppContext) -> VisualTestContext {
    TestAppContext::update(cx, |cx| GalleryView::open_window(None, cx));
    cx.run_until_parked();
    let gallery: gpui::AnyWindowHandle = TestAppContext::update(cx, |cx| {
        cx.windows()
            .into_iter()
            .find_map(|window| window.downcast::<GalleryView>())
            .expect("a gallery")
            .into()
    });
    VisualTestContext::from_window(gallery, cx)
}

#[gpui::test]
fn every_window_has_its_buttons_in_the_same_place(cx: &mut TestAppContext) {
    for (mut window, top, _) in every_window(cx) {
        let inside = find(&mut window, "framed-window");
        let close = find(&mut window, "close-window");
        assert_eq!(inside.right() - close.right(), BUTTONS_END, "{top}");
        assert_eq!(
            close.center().y - inside.top(),
            TOOLBAR_HEIGHT / 2.,
            "{top}"
        );
    }
}

#[gpui::test]
fn what_runs_along_each_windows_top_leaves_its_buttons_room(cx: &mut TestAppContext) {
    for (mut window, top, first) in every_window(cx) {
        let ends = find(&mut window, top).right();
        assert_eq!(ends + BUTTONS_GAP, find(&mut window, first).left(), "{top}");
    }
}

#[gpui::test]
fn a_window_showing_video_only_keeps_its_margin_and_handles_but_draws_no_frame(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    decorated(&mut cx, Tiling::default());
    let inside = find(&mut cx, "framed-window");
    let drawn = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let outlines = cx
            .update(|window, _| window.painted_borders())
            .into_iter()
            .filter(|(bounds, ..)| *bounds == inside)
            .count();
        let shadows = cx.update(|window, _| window.painted_shadows()).len();
        let buttons = BUTTONS
            .into_iter()
            .filter(|button| shows(cx, button))
            .count();
        (outlines, shadows, buttons)
    };
    let video_only = |on, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
    };
    assert_ne!(drawn(&mut cx), (0, 0, 0), "framed");

    video_only(true, &mut cx);
    assert_eq!(drawn(&mut cx), (0, 0, 0), "nothing of it drawn");
    assert_eq!(
        find(&mut cx, "framed-window"),
        inside,
        "in its margin still"
    );
    assert_eq!(shown(&mut cx), HANDLES, "which resizes it");
    let left = find(&mut cx, name(ResizeEdge::Left)).center();
    press(&mut cx, left);
    assert_eq!(cx.resized_from(), [ResizeEdge::Left]);

    video_only(false, &mut cx);
    assert_ne!(drawn(&mut cx), (0, 0, 0), "framed again");
}
