use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnchoredPositionMode, AnyElement, App, Corner, ElementId, FocusHandle, KeyDownEvent,
    MouseButton, Pixels, Point, Window, anchored, deferred, div, point, px,
};

use crate as ui;
use crate::fade::{Fade, Fades};
use crate::focus;
use crate::theme::menu;

type DismissHandler = Rc<dyn Fn(&Dismiss, &mut Window, &mut App) + 'static>;

/// The action that dismissed the menu of a popover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dismiss {
    /// A click outside the menu, with the left or the right button.
    Click,
    /// The Escape key. Only a window with keyboard navigation reports it.
    Escape,
}

/// Where the keys go, in a window Tab goes through.
struct Keys {
    /// The popover's, around its trigger and menu: the trigger is the
    /// first tab stop after it.
    popover: FocusHandle,
    /// The menu's, around its rows.
    menu: FocusHandle,
    /// Whether the menu was open, as last drawn.
    open: bool,
}

/// Whether the menu of a popover is open, and how far it has faded in.
///
/// Store it in the view that draws the [`Popover`]. The durations of the fades
/// come from [`Fades::get`].
#[derive(Clone, Copy, Debug, Default)]
pub struct MenuFade(Fade);

impl MenuFade {
    /// Returns `true` if the menu is open. A menu that fades out is not open.
    pub fn is_open(&self) -> bool {
        self.0.is_shown()
    }

    /// Opens or closes the menu. The fade starts from the current opacity.
    pub fn set_open(&mut self, open: bool, cx: &App) {
        self.0.show(open, ui::now(cx), Fades::get(cx));
    }

    /// Closes the menu immediately, without a fade. Use it if the content of
    /// the menu no longer exists.
    pub fn close_now(&mut self) {
        *self = Self::default();
    }

    /// Returns `true` if the menu is visible: it is open, or it still fades
    /// out.
    pub fn is_visible(&self, cx: &App) -> bool {
        self.opacity(cx) > 0.
    }

    /// Returns the current opacity of the menu, from 0 (hidden) to 1.
    pub fn opacity(&self, cx: &App) -> f32 {
        self.0.at(ui::now(cx))
    }

    fn fading(&self, cx: &App) -> bool {
        self.0.is_fading(ui::now(cx))
    }
}

/// A trigger, such as a button, and the menu that it opens.
///
/// The menu is over everything else and stays inside the window. While it is
/// open, a click outside the menu dismisses it and has no other effect. While
/// it fades out, it ignores the mouse. The popover does not size the menu, so
/// set the size on the menu itself, which is usually a
/// [`Panel`](super::Panel).
///
/// In a window with keyboard navigation, the up and down arrows and Tab move
/// through the rows of an open menu. Escape dismisses the menu. When the menu
/// closes, the keyboard focus returns from the menu to the trigger.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    trigger: AnyElement,
    menu: Option<(AnyElement, MenuFade)>,
    anchor: Corner,
    position: Point<Pixels>,
    /// Whether `position` is from the window's top left, not the
    /// trigger's.
    in_window: bool,
    on_dismiss: Option<DismissHandler>,
}

impl Popover {
    /// Creates a popover without a menu.
    ///
    /// `id` is the element id of the invisible backdrop that catches the
    /// clicks around the menu.
    pub fn new(id: impl Into<ElementId>, trigger: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            trigger: trigger.into_any_element(),
            menu: None,
            anchor: Corner::TopLeft,
            position: point(px(0.), px(0.)),
            in_window: false,
            on_dismiss: None,
        }
    }

    /// Sets the menu to draw.
    ///
    /// `shown` gives the opacity of the menu. Call this only while
    /// [`MenuFade::is_visible`] returns `true`.
    pub fn menu(mut self, menu: impl IntoElement, shown: MenuFade) -> Self {
        self.menu = Some((menu.into_any_element(), shown));
        self
    }

    /// Places the menu relative to the trigger.
    ///
    /// The corner `anchor` of the menu goes to `position`, which is relative
    /// to the top left corner of the trigger. By default, the top left corners
    /// of both are at the same point.
    pub fn anchor(mut self, anchor: Corner, position: Point<Pixels>) -> Self {
        self.anchor = anchor;
        self.position = position;
        self
    }

    /// Places the menu relative to the window, for example at the position of
    /// a right click.
    ///
    /// The corner `anchor` of the menu goes to `position`, which is relative
    /// to the top left corner of the window.
    pub fn anchor_in_window(mut self, anchor: Corner, position: Point<Pixels>) -> Self {
        self.anchor = anchor;
        self.position = position;
        self.in_window = true;
        self
    }

    /// Sets the function to call when the user dismisses the menu.
    ///
    /// The popover does not close the menu itself, so call
    /// [`MenuFade::set_open`] in the handler.
    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&Dismiss, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let viewport = window.viewport_size();
        let dismiss = move |how: Dismiss, window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            if let Some(handler) = &self.on_dismiss {
                handler(&how, window, cx);
            }
        };
        let dismiss = Rc::new(dismiss);
        let open = self.menu.as_ref().is_some_and(|(_, shown)| shown.is_open());
        let keys = focus::navigable(window, cx).then(|| keys(&self.id, open, window, cx));
        // As far in as it is; closing, it's covered, so it takes nothing as
        // it fades out.
        let menu = self.menu.map(|(menu, shown)| {
            let opacity = shown.opacity(cx);
            if shown.fading(cx) {
                window.request_animation_frame();
            }
            let cover = div().absolute().top_0().left_0().size_full().occlude();
            let menu = div()
                .relative()
                .opacity(opacity)
                .child(menu)
                .when(!shown.is_open(), |menu| menu.child(cover))
                // Pressed between its rows, the focus stays where it is.
                .when_some(keys.as_ref(), |this, (_, menu)| {
                    this.track_focus(menu)
                        .on_any_mouse_down(|_, window, _| window.prevent_default())
                });
            (menu, shown.is_open())
        });
        let arrows = keys.clone().filter(|_| open).map(|(_, menu)| {
            let dismiss = dismiss.clone();
            move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                let key = &event.keystroke;
                let alone = !key.modifiers.modified();
                let forward = match key.key.as_str() {
                    "escape" if alone => return dismiss(Dismiss::Escape, window, cx),
                    "down" if alone => true,
                    "up" if alone => false,
                    "tab" if !(key.modifiers.secondary() || key.modifiers.alt) => {
                        !key.modifiers.shift
                    }
                    _ => return,
                };
                cx.stop_propagation();
                focus::step_within(&menu, forward, window, cx);
            }
        });
        div()
            .relative()
            .flex_none()
            .when_some(keys, |this, (popover, _)| this.track_focus(&popover))
            .when_some(arrows, |this, arrows| this.on_key_down(arrows))
            .child(self.trigger)
            .when_some(menu, |this, (menu, open)| {
                // Placed from the trigger's top left: left in the flow, the
                // menu's origin would be under the trigger instead.
                this.child(
                    div().absolute().top_0().left_0().child(
                        deferred(
                            anchored()
                                .position_mode(if self.in_window {
                                    AnchoredPositionMode::Window
                                } else {
                                    AnchoredPositionMode::Local
                                })
                                .anchor(self.anchor)
                                .position(self.position)
                                .snap_to_window_with_margin(menu::WINDOW_MARGIN)
                                .child(menu),
                        )
                        .with_priority(2),
                    ),
                )
                // Open, a click anywhere else closes it.
                .when(open, |this| {
                    this.child(
                        deferred(
                            anchored().position(point(px(0.), px(0.))).child(
                                div()
                                    .id(self.id)
                                    .occlude()
                                    .w(viewport.width)
                                    .h(viewport.height)
                                    .on_mouse_down(MouseButton::Left, {
                                        let dismiss = dismiss.clone();
                                        move |_, window, cx| dismiss(Dismiss::Click, window, cx)
                                    })
                                    .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                                        dismiss(Dismiss::Click, window, cx)
                                    }),
                            ),
                        )
                        .with_priority(1),
                    )
                })
            })
    }
}

/// The popover's focus and its menu's, `open` as drawn now. Closing with
/// the keys in the menu, they go back to the trigger once it's drawn.
fn keys(
    id: &ElementId,
    open: bool,
    window: &mut Window,
    cx: &mut App,
) -> (FocusHandle, FocusHandle) {
    let keys = window.use_keyed_state(id.clone(), cx, |_, cx| Keys {
        popover: cx.focus_handle(),
        menu: cx.focus_handle(),
        open: false,
    });
    let (popover, menu, was_open) = {
        let keys = keys.read(cx);
        (keys.popover.clone(), keys.menu.clone(), keys.open)
    };
    keys.update(cx, |keys, _| keys.open = open);
    let left = menu.contains_focused(window, cx) || window.focused(cx).is_none();
    if was_open && !open && left {
        let back = popover.clone();
        window.defer(cx, move |window, _| {
            window.focus(&back);
            window.focus_next();
        });
    }
    (popover, menu)
}

#[cfg(test)]
#[path = "tests/popover.rs"]
mod tests;
