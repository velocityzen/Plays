//! Window frames for systems where the app draws the window decorations.
//!
//! On some Linux desktops, such as GNOME on Wayland, the app must draw the
//! frame of its windows. [`framed`] adds everything that such a window needs:
//!
//! - a margin with handles that resize the window
//! - rounded corners, an outline and a shadow
//! - the window buttons at the top right
//!
//! A tiled side touches the edge of the screen or another window. It has none
//! of the margins, handles and outlines. In a maximized or full-screen window,
//! all sides are tiled.
//!
//! The content must provide an area at the top that moves the window. Use
//! [`title_bar`], or [`moves_window`] with [`buttons_room`] for a toolbar of
//! your own.
//!
//! Where the system draws the decorations, such as on macOS and X11, these
//! functions change nothing.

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

/// Puts the content of a window in its frame.
///
/// If the system draws the decorations, this returns the content without
/// changes. If `resizable` is `true`, the frame has resize handles and the
/// buttons to minimize, maximize and close. Otherwise it has only the close
/// button. In full screen, the frame has no buttons.
pub fn framed(
    content: impl IntoElement,
    resizable: bool,
    window: &mut Window,
    theme: &Theme,
) -> AnyElement {
    frame(content, resizable, Some(theme), window)
}

/// Puts the content of a window in a frame that is not visible.
///
/// The frame has rounded corners and a margin that resizes the window, but no
/// outline, shadow or buttons.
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

/// Returns `true` if the app draws the decorations of the window.
pub fn drawn_by_app(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// Lets the user move the window with this element, as with a title bar.
pub fn moves_window<E: InteractiveElement>(element: E) -> E {
    element.on_mouse_down(MouseButton::Left, |_, window, _| {
        window.start_window_move();
    })
}

/// Returns the width that the window buttons need at the end of the top row,
/// including the gap before them.
///
/// Leave this space empty in your own title bar or toolbar. The width is 0 if
/// the system draws the decorations.
pub fn buttons_room(resizable: bool, window: &Window) -> Pixels {
    if !drawn_by_app(window) {
        return px(0.);
    }
    let count = if resizable { 3. } else { 1. };
    // Each a medium icon button, a square.
    (HEIGHT[1] + BUTTONS_GAP) * count + BUTTONS_END
}

/// Returns a title bar for a window that has no other bar at the top.
///
/// The user can move the window with it. It leaves space for the window
/// buttons. Returns `None` if the system draws the decorations.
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

/// Returns the size of a window for a content size, which includes the margins
/// of the frame.
pub fn around(content: Size<Pixels>, decorations: Decorations) -> Size<Pixels> {
    let margins = margins(decorations);
    size(
        content.width + margins.left + margins.right,
        content.height + margins.top + margins.bottom,
    )
}

/// Returns the content size of a window, without the margins of the frame.
/// `outside` is the size of the window.
pub fn inside(outside: Size<Pixels>, decorations: Decorations) -> Size<Pixels> {
    outside - around(Size::default(), decorations)
}

/// Returns the margins of the frame.
///
/// Each side that is not tiled has the margin [`EDGE`]. The margins are 0 if
/// the system draws the decorations.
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

/// Returns the corner radii of the window.
///
/// A corner has the radius [`RADIUS`] if neither of its two sides is tiled.
/// Otherwise its radius is 0.
pub fn radii(tiling: Tiling) -> Corners<Pixels> {
    let corner = |side: bool, beside: bool| if side || beside { px(0.) } else { RADIUS };
    Corners {
        top_left: corner(tiling.top, tiling.left),
        top_right: corner(tiling.top, tiling.right),
        bottom_right: corner(tiling.bottom, tiling.right),
        bottom_left: corner(tiling.bottom, tiling.left),
    }
}

/// Returns the handles that resize the window.
///
/// Each side that is not tiled has a handle. Each corner between two such sides
/// also has one, which covers the ends of the side handles. [`handle_selector`]
/// returns the debug selector of a handle.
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
    let name = handle_selector(edge);
    let placed = div()
        .id(name)
        .debug_selector(move || name.into())
        .absolute()
        .cursor(handle_cursor(edge))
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

/// Returns the debug selector of a resize handle, such as `resize-top-left`.
pub fn handle_selector(edge: ResizeEdge) -> &'static str {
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

/// Returns the mouse cursor for a resize handle, which shows the direction of
/// the resize.
pub fn handle_cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// Returns the window buttons, which are at the top right of their parent.
///
/// The buttons are minimize, maximize and close, or only close if `resizable`
/// is `false`. If `full_screen` is `true`, a button to leave full screen
/// replaces the maximize button.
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
