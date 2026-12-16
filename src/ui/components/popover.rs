use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnchoredPositionMode, AnyElement, App, Corner, ElementId, FocusHandle, KeyDownEvent,
    MouseButton, Pixels, Point, Window, anchored, deferred, div, point, px,
};

use crate::ui;
use crate::ui::fade::{Fade, Fades};
use crate::ui::focus;
use crate::ui::theme::menu;

type DismissHandler = Rc<dyn Fn(&Dismiss, &mut Window, &mut App) + 'static>;

/// What closes a popover's menu: a click outside it, or Escape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dismiss {
    Click,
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

/// Whether a popover's menu is open, and how far in it is: it fades in as
/// it opens and out as it closes, as the app's `Fades` say.
#[derive(Clone, Copy, Debug, Default)]
pub struct MenuFade(Fade);

impl MenuFade {
    pub fn is_open(&self) -> bool {
        self.0.shown()
    }

    /// Open or close it, fading in or out from as far as it's got.
    pub fn set_open(&mut self, open: bool, cx: &App) {
        self.0.show(open, ui::now(cx), Fades::get(cx));
    }

    /// Close it at once, as what it shows goes with it.
    pub fn close_now(&mut self) {
        *self = Self::default();
    }

    /// Whether it's drawn: open, or still fading out.
    pub fn drawn(&self, cx: &App) -> bool {
        self.opacity(cx) > 0.
    }

    /// How far in it is, from 0 (gone) to 1.
    pub fn opacity(&self, cx: &App) -> f32 {
        self.0.at(ui::now(cx))
    }

    fn fading(&self, cx: &App) -> bool {
        self.0.fading(ui::now(cx))
    }
}

/// What it is attached to (a button, say), and while it is open the menu
/// it opens: over everything else and kept inside the window. A click
/// anywhere else dismisses it, and does nothing else. It has no size of
/// its own: the menu in it (a [`Panel`](super::Panel)) has. The menu fades
/// in as it opens, and out as it closes, taking nothing meanwhile.
///
/// In a window Tab goes through, ↓ and ↑ go through the menu's rows while
/// it's open, from the trigger too, and Escape dismisses it; as it closes,
/// the keys go back to the trigger from the menu.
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
    /// `id` names the backdrop that takes the clicks around the menu.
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

    /// The menu, as far in as `shown` is: set it while `shown` is drawn.
    pub fn menu(mut self, menu: impl IntoElement, shown: MenuFade) -> Self {
        self.menu = Some((menu.into_any_element(), shown));
        self
    }

    /// Which of the menu's corners goes at `position`, from the trigger's
    /// top left.
    pub fn anchor(mut self, anchor: Corner, position: Point<Pixels>) -> Self {
        self.anchor = anchor;
        self.position = position;
        self
    }

    /// Which of the menu's corners goes at `position`, from the window's
    /// top left, as where a right click was.
    pub fn anchor_in_window(mut self, anchor: Corner, position: Point<Pixels>) -> Self {
        self.anchor = anchor;
        self.position = position;
        self.in_window = true;
        self
    }

    /// Called on a click outside the menu while it is open, or Escape, to
    /// close it.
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
