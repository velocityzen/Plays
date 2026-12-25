//! A sheet over a window of its own, with one button on its card.

use gpui::prelude::*;
use gpui::{
    Background, Bounds, Context, Entity, Modifiers, Point, TestAppContext, VisualTestContext,
    Window, black, div, point, px,
};

use super::Sheet;
use crate as ui;
use crate::components::{Button, Panel};
use crate::testing::{A_MOMENT, SLOWLY, click, draw, fade_over, set_up, shows};
use crate::theme::dialog;

/// A sheet with a button, over something that counts the clicks reaching
/// it. It keeps the sheet once gone, as a window wouldn't.
struct Sheeted {
    sheet: Sheet,
    dismissed: usize,
    clicked: usize,
    under: usize,
}

impl Render for Sheeted {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = Panel::new()
            .p_4()
            .child(
                Button::new("on-card", "On the card").on_click(cx.listener(|this, _, _, _| {
                    this.clicked += 1;
                })),
            );
        let over = div().id("sheet").pt(dialog::TOP);
        let dismiss = cx.listener(|this, _, _, cx| {
            this.dismissed += 1;
            this.sheet.close(cx);
            cx.notify();
        });
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .id("under")
                    .size_full()
                    .on_click(cx.listener(|this, _, _, _| this.under += 1)),
            )
            .child(self.sheet.draw(over, card, dismiss, window, cx))
    }
}

impl Sheeted {
    fn open(before: Option<Sheet>, cx: &gpui::App) -> Self {
        Self {
            sheet: Sheet::open(before, cx),
            dismissed: 0,
            clicked: 0,
            under: 0,
        }
    }
}

/// The app as it starts, its sheets with no fade, with a window of just
/// the sheet.
fn open(cx: &mut TestAppContext) -> (Entity<Sheeted>, &mut VisualTestContext) {
    cx.update(set_up);
    let (view, cx) = cx.add_window_view(|_, cx| Sheeted::open(None, cx));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (view, cx)
}

fn click_around(cx: &mut VisualTestContext) {
    cx.simulate_click(point(px(2.), px(2.)), Modifiers::none());
}

/// How often it was dismissed, its button clicked, and what's under it.
fn counts(cx: &VisualTestContext, view: &Entity<Sheeted>) -> [usize; 3] {
    view.read_with(cx, |view, _| [view.dismissed, view.clicked, view.under])
}

fn close(cx: &mut VisualTestContext, view: &Entity<Sheeted>) -> bool {
    view.update(cx, |view, cx| {
        cx.notify();
        view.sheet.close(cx)
    })
}

/// How far in it is, from 0 to 1, what it darkens the window with drawn as
/// far in.
fn drawn_in(cx: &mut VisualTestContext, view: &Entity<Sheeted>) -> f32 {
    draw(cx);
    cx.update(|window, cx| {
        let shown = view.read(cx).sheet.at(ui::now(cx));
        let dark = Background::from(black().opacity(dialog::BACKDROP).opacity(shown));
        let whole = Bounds::new(Point::default(), window.viewport_size());
        assert!(window.painted_quads().contains(&(whole, dark)), "{shown}");
        shown
    })
}

fn asks_for_a_frame(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.run_next_frame(cx))
}

fn gone(cx: &VisualTestContext, view: &Entity<Sheeted>) -> bool {
    view.read_with(cx, |view, cx| view.sheet.gone(cx))
}

fn partway(shown: f32) -> bool {
    shown > 0. && shown < 0.1
}

#[gpui::test]
fn it_fades_in_as_it_opens_and_out_as_it_closes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    fade_over(cx, SLOWLY);
    view.update(cx, |view, cx| *view = Sheeted::open(None, cx));

    cx.executor().advance_clock(A_MOMENT);
    let coming = drawn_in(cx, &view);
    assert!(partway(coming), "{coming}: on its way in");
    assert!(asks_for_a_frame(cx), "drawn frame after frame meanwhile");
    click(cx, "on-card");
    assert_eq!(counts(cx, &view), [0, 1, 0], "it takes clicks meanwhile");

    cx.executor().advance_clock(SLOWLY);
    assert_eq!(drawn_in(cx, &view), 1., "all the way in");
    asks_for_a_frame(cx);
    draw(cx);
    assert!(!asks_for_a_frame(cx), "drawn no more than it changes");

    close(cx, &view);
    cx.executor().advance_clock(A_MOMENT);
    let going = drawn_in(cx, &view);
    assert!(partway(1. - going), "{going}: on its way out");
    assert!(asks_for_a_frame(cx));
    assert!(!gone(cx, &view));

    cx.executor().advance_clock(SLOWLY);
    assert_eq!(drawn_in(cx, &view), 0.);
    assert!(gone(cx, &view));
}

/// Up, it takes every click, those around the card dismissing it; on its
/// way out, the card takes none, and those around it reach what's under.
#[gpui::test]
fn it_takes_the_clicks_over_its_window_till_its_closed(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    click(cx, "on-card");
    assert_eq!(counts(cx, &view), [0, 1, 0]);

    fade_over(cx, SLOWLY);
    click_around(cx);
    assert_eq!(counts(cx, &view), [1, 1, 0], "dismissed");
    cx.executor().advance_clock(A_MOMENT);
    assert!(shows(cx, "on-card"), "on its way out");

    click(cx, "on-card");
    assert_eq!(
        counts(cx, &view),
        [1, 1, 0],
        "for neither the card nor what's under it"
    );
    click_around(cx);
    assert_eq!(counts(cx, &view), [1, 1, 1]);
}

#[gpui::test]
fn it_closes_once(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    fade_over(cx, SLOWLY);
    assert!(close(cx, &view));
    cx.executor().advance_clock(SLOWLY / 2);
    let halfway = drawn_in(cx, &view);
    assert!(!close(cx, &view), "closed already");
    assert_eq!(drawn_in(cx, &view), halfway, "it goes on out from there");
    cx.executor().advance_clock(SLOWLY / 2);
    assert!(gone(cx, &view), "as soon as it would have");
}

/// One that takes the place of another comes in from as far in as that is,
/// so the window under them neither darkens nor lightens at once.
#[gpui::test]
fn one_in_the_place_of_another_goes_on_from_as_far_in(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    fade_over(cx, SLOWLY);
    let replace = |cx: &mut VisualTestContext| {
        view.update(cx, |view, cx| {
            *view = Sheeted::open(Some(view.sheet), cx);
            cx.notify();
        });
    };
    replace(cx);
    assert_eq!(drawn_in(cx, &view), 1., "that one's up");

    close(cx, &view);
    cx.executor().advance_clock(SLOWLY / 2);
    let halfway = drawn_in(cx, &view);
    assert!(halfway > 0. && halfway < 1., "{halfway}");
    replace(cx);
    assert_eq!(drawn_in(cx, &view), halfway, "that one's on its way out");
    assert!(view.read_with(cx, |view, _| view.sheet.is_up()));
    cx.executor().advance_clock(SLOWLY);
    assert_eq!(drawn_in(cx, &view), 1.);
}

#[gpui::test]
fn with_no_fade_it_is_all_in_or_gone(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    assert_eq!(drawn_in(cx, &view), 1.);
    assert!(!gone(cx, &view));
    close(cx, &view);
    assert!(gone(cx, &view));
}
