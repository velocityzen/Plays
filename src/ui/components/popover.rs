use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    AnchoredPositionMode, AnyElement, App, Corner, ElementId, MouseButton, MouseDownEvent, Pixels,
    Point, Window, anchored, deferred, div, point, px,
};

use crate::ui::fade::{Fade, Fades};
use crate::ui::theme::menu;

type DismissHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;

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
        self.0.show(open, Instant::now(), Fades::get(cx));
    }

    /// Close it at once, as what it shows goes with it.
    pub fn close_now(&mut self) {
        *self = Self::default();
    }

    /// Whether it's drawn: open, or still fading out.
    pub fn drawn(&self) -> bool {
        self.opacity() > 0.
    }

    /// How far in it is, from 0 (gone) to 1.
    pub fn opacity(&self) -> f32 {
        self.0.at(Instant::now())
    }

    fn fading(&self) -> bool {
        self.0.fading(Instant::now())
    }
}

/// What it is attached to (a button, say), and while it is open the menu
/// it opens: over everything else and kept inside the window. A click
/// anywhere else dismisses it, and does nothing else. It has no size of
/// its own: the menu in it (a [`Panel`](super::Panel)) has. The menu fades
/// in as it opens, and out as it closes, taking nothing meanwhile.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    trigger: AnyElement,
    menu: Option<(AnyElement, MenuFade)>,
    anchor: Corner,
    position: Point<Pixels>,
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

    /// Called on a click outside the menu while it is open, to close it.
    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let viewport = window.viewport_size();
        let dismiss = move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            if let Some(handler) = &self.on_dismiss {
                handler(event, window, cx);
            }
        };
        let dismiss = Rc::new(dismiss);
        // As far in as it is; closing, it's covered, so it takes nothing as
        // it fades out.
        let menu = self.menu.map(|(menu, shown)| {
            let opacity = shown.opacity();
            if shown.fading() {
                window.request_animation_frame();
            }
            let cover = div().absolute().top_0().left_0().size_full().occlude();
            let menu = div()
                .relative()
                .opacity(opacity)
                .child(menu)
                .when(!shown.is_open(), |menu| menu.child(cover));
            (menu, shown.is_open())
        });
        div()
            .relative()
            .flex_none()
            .child(self.trigger)
            .when_some(menu, |this, (menu, open)| {
                // Placed from the trigger's top left: left in the flow, the
                // menu's origin would be under the trigger instead.
                this.child(
                    div().absolute().top_0().left_0().child(
                        deferred(
                            anchored()
                                .position_mode(AnchoredPositionMode::Local)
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
                                        move |event, window, cx| dismiss(event, window, cx)
                                    })
                                    .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                                        dismiss(event, window, cx)
                                    }),
                            ),
                        )
                        .with_priority(1),
                    )
                })
            })
    }
}

#[cfg(test)]
#[path = "tests/popover.rs"]
mod tests;
