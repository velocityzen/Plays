//! A menu opened from a button, in a window of its own.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{Context, Corner, TestAppContext, VisualTestContext, Window, div, point, px};

use super::{MenuFade, Popover};
use crate::components::{Button, MenuRow, Panel};
use crate::testing::{
    A_MOMENT, QUICKLY, SLOWLY, click, fade_over, faded, find, lit, opacity_at, open_tabbed, press,
    ringed, set_up, shows,
};
use crate::theme::{Look, PanelLook};

/// A button opening a menu of two items, over something that counts the
/// clicks reaching it.
#[derive(Default)]
struct Menu {
    menu: MenuFade,
    picked: usize,
    other: usize,
    under: usize,
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let item = MenuRow::new("item", "Item").on_click(cx.listener(|this, _, _, cx| {
            this.picked += 1;
            this.menu.set_open(false, cx);
            cx.notify();
        }));
        let other = MenuRow::new("other", "Other").on_click(cx.listener(|this, _, _, cx| {
            this.other += 1;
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
                        .when(self.menu.drawn(cx), |this| {
                            this.menu(
                                Panel::new()
                                    .overlay()
                                    .occlude()
                                    .w(px(120.))
                                    .child(item)
                                    .child(other),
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
    cx.update(set_up);
    cx.update(|cx| {
        let look = Look::get(cx);
        Look {
            panels: PanelLook::Glass,
            ..look
        }
        .set(cx);
    });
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
    cx.executor().advance_clock(A_MOMENT);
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
    cx.executor().advance_clock(A_MOMENT);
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

const ROWS: &[&str] = &["item", "other"];

#[gpui::test]
fn keys_open_its_menu_go_through_its_rows_pick_and_go_back_to_its_button(cx: &mut TestAppContext) {
    let (view, cx) = open_tabbed(cx, |_, _| Menu::default());
    let picked =
        |cx: &mut VisualTestContext| view.read_with(cx, |menu, _| (menu.picked, menu.other));
    fade_over(cx, Duration::ZERO);

    press(cx, "tab space");
    assert!(shows(cx, "item"), "Space on its button opens it");
    assert_eq!(lit(cx, ROWS), None, "no row lit till the keys go down");
    press(cx, "down");
    assert_eq!(lit(cx, ROWS), Some("item"));
    press(cx, "down");
    assert_eq!(lit(cx, ROWS), Some("other"));
    press(cx, "down");
    assert_eq!(lit(cx, ROWS), Some("item"), "the first after the last");
    press(cx, "up");
    assert_eq!(lit(cx, ROWS), Some("other"), "and back");
    press(cx, "tab");
    assert_eq!(lit(cx, ROWS), Some("item"), "Tab stays in it");

    press(cx, "enter");
    assert_eq!(picked(cx), (1, 0));
    assert!(!shows(cx, "item"), "picked, it closes");
    assert_eq!(
        ringed(cx, &["open"]),
        Some("open"),
        "the keys back on its button"
    );

    press(cx, "space up");
    assert_eq!(
        lit(cx, ROWS),
        Some("other"),
        "↑ from its button: the last row"
    );
    press(cx, "escape");
    assert!(!shows(cx, "item"), "Escape closes it");
    assert_eq!(picked(cx), (1, 0), "picking nothing");
    assert_eq!(ringed(cx, &["open"]), Some("open"));
    press(cx, "enter");
    assert!(shows(cx, "item"), "Return opens it too");
}

/// A menu opened at a point in the window, its trigger elsewhere.
struct AtPoint;

impl Render for AtPoint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut shown = MenuFade::default();
        shown.set_open(true, cx);
        div().size_full().relative().child(
            div().absolute().top(px(100.)).left(px(100.)).child(
                Popover::new("backdrop", div().size(px(10.)))
                    .anchor_in_window(Corner::TopLeft, point(px(20.), px(30.)))
                    .menu(div().debug_selector(|| "spot".into()).size(px(40.)), shown),
            ),
        )
    }
}

#[gpui::test]
fn its_menu_opens_at_a_point_in_the_window_where_asked(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (_, cx) = cx.add_window_view(|_, _| AtPoint);
    fade_over(cx, Duration::ZERO);
    let spot = find(cx, "spot");
    assert_eq!(spot.origin, point(px(20.), px(30.)), "not from its trigger");
}
