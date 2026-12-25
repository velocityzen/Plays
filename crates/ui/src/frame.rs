//! The frame of a window whose decorations the app draws, as GNOME has them
//! on Wayland: a margin around it with handles that resize it, its corners
//! rounded, an outline and a shadow, none of them by a side that's tiled
//! (maximized or in full screen, every side is), and the window's buttons
//! at its top right, in the same place in every window. What runs along a
//! window's top moves it, as a title bar does, and leaves the buttons room:
//! the player window's toolbar, Settings' pane title, and the title bar
//! About and the gallery have. In full screen the buttons go with the
//! player window's toolbar, which shows over the video only while the
//! pointer is at the screen's top. Where the system draws the decorations,
//! as macOS, X11 and most other Wayland desktops do, a window is just
//! what's in it.

use gpui::prelude::*;
use gpui::{
    AnyElement, BoxShadow, Corners, CursorStyle, Decorations, Div, Edges, Hsla, MouseButton,
    Pixels, ResizeEdge, SharedString, Size, Stateful, Tiling, Window, black, div, px, size,
};

use crate::components::Button;
use crate::theme::Theme;
use crate::theme::controls::HEIGHT;
use crate::theme::frame::{
    BUTTONS_END, BUTTONS_GAP, CORNER, EDGE, RADIUS, SHADOW_BLUR, SHADOW_OFFSET, SHADOW_OPACITY,
};
use crate::theme::layout::TOOLBAR_HEIGHT;
use crate::theme::text::TextStyle;

/// `content` in its window's frame, which resizes the window if
/// `resizable`, with the window's buttons, but in full screen: minimize and
/// maximize, then close, or close alone if it doesn't resize.
pub fn framed(
    content: impl IntoElement,
    resizable: bool,
    window: &mut Window,
    theme: &Theme,
) -> AnyElement {
    frame(content, resizable, Some(theme), window)
}

/// `content` in its window's frame, as `framed` has it, but with nothing
/// of it drawn: rounded, and in the margin that resizes the window, with
/// no outline, shadow or buttons.
pub fn handles_only(content: impl IntoElement, window: &mut Window) -> AnyElement {
    frame(content, true, None, window)
}

/// `content` in its window's frame, which resizes the window if
/// `resizable`, drawn in `theme`'s colors if any.
fn frame(
    content: impl IntoElement,
    resizable: bool,
    drawn: Option<&Theme>,
    window: &mut Window,
) -> AnyElement {
    let decorations = window.window_decorations();
    let Decorations::Client { tiling } = decorations else {
        return content.into_any_element();
    };
    window.set_client_inset(EDGE);
    window.set_client_corner_radius(RADIUS);
    let margins = margins(decorations);
    let radii = radii(tiling);
    let floating = tiling == Tiling::default();
    let full_screen = window.is_fullscreen();
    let inside = div()
        .debug_selector(|| "framed-window".into())
        .relative()
        .size_full()
        .rounded_tl(radii.top_left)
        .rounded_tr(radii.top_right)
        .rounded_br(radii.bottom_right)
        .rounded_bl(radii.bottom_left)
        .when(floating && drawn.is_some(), |this| {
            this.shadow(vec![shadow()])
        })
        .child(content)
        .when_some(drawn, |this, theme| {
            this.child(outline(tiling, radii, theme.border))
                .when(!full_screen, |this| {
                    this.child(buttons(resizable, false, theme))
                })
        });
    div()
        .id("window-frame")
        .size_full()
        .pt(margins.top)
        .pr(margins.right)
        .pb(margins.bottom)
        .pl(margins.left)
        .child(inside)
        .when(resizable, |this| this.children(handles(tiling)))
        .into_any_element()
}

/// Whether the app draws `window`'s decorations.
pub fn drawn_by_app(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// `element`, pressing which moves its window, as a title bar does.
pub fn moves_window<E: InteractiveElement>(element: E) -> E {
    element.on_mouse_down(MouseButton::Left, |_, window, _| {
        window.start_window_move();
    })
}

/// How much of the end of a window's top row its buttons take, with the
/// gap before them, where the app draws its decorations: the room that row
/// leaves them. None where the system draws them.
pub fn buttons_room(resizable: bool, window: &Window) -> Pixels {
    if !drawn_by_app(window) {
        return px(0.);
    }
    let count = if resizable { 3. } else { 1. };
    // Each a medium icon button, a square.
    (HEIGHT[1] + BUTTONS_GAP) * count + BUTTONS_END
}

/// A strip across the top of a window with no other title bar, where the
/// app draws its decorations: `title`, if any, where dragging moves the
/// window, then room for its buttons.
pub fn title_bar(title: Option<SharedString>, resizable: bool, window: &Window) -> Option<Div> {
    drawn_by_app(window).then(|| {
        let title = div()
            .id("title-bar")
            .debug_selector(|| "title-bar".into())
            .flex_1()
            .h_full()
            .flex()
            .items_center()
            .px_4()
            .text_title()
            .children(title);
        div()
            .flex()
            .flex_none()
            .h(TOOLBAR_HEIGHT)
            .pr(buttons_room(resizable, window))
            .child(moves_window(title))
    })
}

/// The size a window takes for `content`: with its frame's margins.
pub fn around(content: Size<Pixels>, decorations: Decorations) -> Size<Pixels> {
    let margins = margins(decorations);
    size(
        content.width + margins.left + margins.right,
        content.height + margins.top + margins.bottom,
    )
}

/// How big what's in a window `outside` big is, inside its frame's margins.
pub fn inside(outside: Size<Pixels>, decorations: Decorations) -> Size<Pixels> {
    outside - around(Size::default(), decorations)
}

/// The margin on each side of a window: `EDGE` on each that isn't tiled
/// where the app draws its decorations, none where the system does.
pub fn margins(decorations: Decorations) -> Edges<Pixels> {
    let Decorations::Client { tiling } = decorations else {
        return Edges::default();
    };
    let side = |tiled: bool| if tiled { px(0.) } else { EDGE };
    Edges {
        top: side(tiling.top),
        right: side(tiling.right),
        bottom: side(tiling.bottom),
        left: side(tiling.left),
    }
}

/// Each corner's radius: `RADIUS` where neither side by it is tiled, as
/// gpui clips the window to.
pub fn radii(tiling: Tiling) -> Corners<Pixels> {
    let corner = |side: bool, beside: bool| if side || beside { px(0.) } else { RADIUS };
    Corners {
        top_left: corner(tiling.top, tiling.left),
        top_right: corner(tiling.top, tiling.right),
        bottom_right: corner(tiling.bottom, tiling.right),
        bottom_left: corner(tiling.bottom, tiling.left),
    }
}

/// The handles a window is resized by, each tagged `resize-<edge>`: along
/// each side that isn't tiled, then at each corner neither side by which
/// is, over the ends of the sides' and the window's rounded corner.
pub fn handles(tiling: Tiling) -> Vec<Stateful<Div>> {
    use ResizeEdge::{Bottom, BottomLeft, BottomRight, Left, Right, Top, TopLeft, TopRight};
    let sides = [
        (Top, tiling.top),
        (Right, tiling.right),
        (Bottom, tiling.bottom),
        (Left, tiling.left),
    ];
    let corners = [
        (TopLeft, tiling.top || tiling.left),
        (TopRight, tiling.top || tiling.right),
        (BottomRight, tiling.bottom || tiling.right),
        (BottomLeft, tiling.bottom || tiling.left),
    ];
    sides
        .into_iter()
        .chain(corners)
        .filter(|(_, tiled)| !tiled)
        .map(|(edge, _)| handle(edge))
        .collect()
}

/// The handle at `edge`, in the margin: the pointer over it shows which way
/// it resizes, and pressing it hands the resize to the compositor.
fn handle(edge: ResizeEdge) -> Stateful<Div> {
    use ResizeEdge::{Bottom, BottomLeft, BottomRight, Left, Right, Top, TopLeft, TopRight};
    let name = name(edge);
    let placed = div()
        .id(name)
        .debug_selector(move || name.into())
        .absolute()
        .cursor(cursor(edge))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(edge);
        });
    match edge {
        Top => placed.top_0().left_0().w_full().h(EDGE),
        Bottom => placed.bottom_0().left_0().w_full().h(EDGE),
        Left => placed.top_0().left_0().h_full().w(EDGE),
        Right => placed.top_0().right_0().h_full().w(EDGE),
        TopLeft => placed.top_0().left_0().size(CORNER),
        TopRight => placed.top_0().right_0().size(CORNER),
        BottomRight => placed.bottom_0().right_0().size(CORNER),
        BottomLeft => placed.bottom_0().left_0().size(CORNER),
    }
}

/// What a handle is tagged.
pub fn name(edge: ResizeEdge) -> &'static str {
    match edge {
        ResizeEdge::Top => "resize-top",
        ResizeEdge::TopRight => "resize-top-right",
        ResizeEdge::Right => "resize-right",
        ResizeEdge::BottomRight => "resize-bottom-right",
        ResizeEdge::Bottom => "resize-bottom",
        ResizeEdge::BottomLeft => "resize-bottom-left",
        ResizeEdge::Left => "resize-left",
        ResizeEdge::TopLeft => "resize-top-left",
    }
}

/// The pointer over a handle: the way it resizes.
pub fn cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// The window's buttons, at the top right of what they're in, over it,
/// which they keep presses from: minimize and maximize if it resizes, then
/// close. In full screen, leaving it takes maximize's place.
pub fn buttons(resizable: bool, full_screen: bool, theme: &Theme) -> Div {
    let button =
        |id: &'static str, icon: &'static str| Button::icon(id, icon).icon_color(theme.text_muted);
    let middle = if full_screen {
        button("leave-full-screen", "minimize").on_click(|_, window, _| window.toggle_fullscreen())
    } else {
        button("zoom-window", "window-max").on_click(|_, window, _| window.zoom_window())
    };
    div()
        .absolute()
        .top_0()
        .right_0()
        .h(TOOLBAR_HEIGHT)
        .pr(BUTTONS_END)
        .flex()
        .items_center()
        .gap(BUTTONS_GAP)
        .occlude()
        .when(resizable, |this| {
            this.child(
                button("minimize-window", "window-min")
                    .on_click(|_, window, _| window.minimize_window()),
            )
            .child(middle)
        })
        .child(button("close-window", "close").on_click(|_, window, _| window.remove_window()))
}

/// The window's outline, over what's in it, on each side that isn't tiled.
fn outline(tiling: Tiling, radii: Corners<Pixels>, color: Hsla) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded_tl(radii.top_left)
        .rounded_tr(radii.top_right)
        .rounded_br(radii.bottom_right)
        .rounded_bl(radii.bottom_left)
        .border_color(color)
        .when(!tiling.top, Styled::border_t_1)
        .when(!tiling.right, Styled::border_r_1)
        .when(!tiling.bottom, Styled::border_b_1)
        .when(!tiling.left, Styled::border_l_1)
}

/// The shadow under a window that floats, in the margin.
fn shadow() -> BoxShadow {
    BoxShadow {
        color: black().opacity(SHADOW_OPACITY),
        offset: SHADOW_OFFSET,
        blur_radius: SHADOW_BLUR,
        spread_radius: px(0.),
    }
}

#[cfg(test)]
#[path = "tests/frame.rs"]
mod tests;
