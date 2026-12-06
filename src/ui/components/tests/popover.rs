//! A menu opened from a button, in a window of its own.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{Context, Corner, TestAppContext, VisualTestContext, Window, div, point, px};

use super::{MenuFade, Popover};
use crate::app;
use crate::settings::{PanelLook, Save, Settings};
use crate::testing::{QUICKLY, SLOWLY, click, fade_over, faded, find, opacity_at, shows};
use crate::ui::components::{Button, MenuRow, Panel};

/// A button opening a menu of one item, over something that counts the
/// clicks reaching it.
#[derive(Default)]
struct Menu {
    menu: MenuFade,
    picked: usize,
    under: usize,
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let item = MenuRow::new("item", "Item").on_click(cx.listener(|this, _, _, cx| {
            this.picked += 1;
            this.menu.set_open(false, cx);
            cx.notify();
        }));
        let trigger = Button::new("open", "Open").on_click(cx.listener(|this, _, _, cx| {
            let open = !this.menu.is_open();
            this.menu.set_open(open, cx);
            cx.notify();
        }));
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .id("under")
                    .debug_selector(|| "under".into())
                    .absolute()
                    .top(px(150.))
                    .left(px(100.))
                    .size(px(200.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.under += 1;
                        cx.notify();
                    })),
            )
            .child(
                div().absolute().top(px(100.)).left(px(100.)).child(
                    Popover::new("backdrop", trigger)
                        .anchor(Corner::TopLeft, point(px(0.), px(40.)))
                        .when(self.menu.drawn(), |this| {
                            this.menu(
                                Panel::new().overlay().occlude().w(px(120.)).child(item),
                                self.menu,
                            )
                        })
                        .on_dismiss(cx.listener(|this, _, _, cx| {
                            this.menu.set_open(false, cx);
                            cx.notify();
                        })),
                ),
            )
    }
}

/// The app as it starts, its panels Glass, with a window of just the menu.
fn open(cx: &mut TestAppContext) -> (gpui::Entity<Menu>, &mut VisualTestContext) {
    cx.update(app::set_up_for_tests);
    cx.update(|cx| Settings::update(cx, Save::Later, |s| s.panels = PanelLook::Glass));
    let (view, cx) = cx.add_window_view(|_, _| Menu::default());
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (view, cx)
}

/// How far in the menu is: none where it isn't drawn.
fn menu_in(cx: &mut VisualTestContext) -> f32 {
    if !shows(cx, "item") {
        return 0.;
    }
    let item = find(cx, "item").center();
    opacity_at(cx, item)
}

fn partway(opacity: f32) -> bool {
    opacity > 0. && opacity < 0.1
}

#[gpui::test]
fn its_menu_fades_in_as_it_opens_and_out_as_it_closes_taking_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let counts =
        |cx: &mut VisualTestContext| view.read_with(cx, |menu, _| (menu.picked, menu.under));

    fade_over(cx, SLOWLY);
    click(cx, "open");
    let coming = menu_in(cx);
    assert!(partway(coming), "{coming}: on its way in");
    assert!(
        cx.update(|window, cx| window.run_next_frame(cx)),
        "asking for the next frame meanwhile"
    );

    fade_over(cx, QUICKLY);
    click(cx, "open");
    faded(cx);
    assert!(!shows(cx, "item"), "gone once out");
    click(cx, "open");
    faded(cx);
    assert_eq!(menu_in(cx), 1., "all the way in");

    // Open, the backdrop takes a click outside it, which closes it.
    fade_over(cx, SLOWLY);
    click(cx, "under");
    assert_eq!(counts(cx), (0, 0));
    let going = menu_in(cx);
    assert!(partway(1. - going), "{going}: on its way out");
    // Closing, it takes nothing, and has no backdrop.
    click(cx, "item");
    assert_eq!(counts(cx), (0, 0), "covered");
    click(cx, "under");
    assert_eq!(counts(cx), (0, 1), "clicks outside it reach what's under");

    // Opened again as it fades out, it comes back from where it got.
    fade_over(cx, QUICKLY);
    click(cx, "open");
    faded(cx);
    assert_eq!(menu_in(cx), 1.);
    click(cx, "item");
    assert_eq!(counts(cx), (1, 1), "picked once in");
    faded(cx);
    assert!(!shows(cx, "item"));

    // With no time to take, at once.
    fade_over(cx, Duration::ZERO);
    click(cx, "open");
    assert_eq!(menu_in(cx), 1.);
    click(cx, "item");
    assert!(!shows(cx, "item"));
}
