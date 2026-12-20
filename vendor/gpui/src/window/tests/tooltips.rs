//! Plays: tooltips placed by the element they're for, and fading in and
//! out over the times the app sets.

use super::*;
use crate::{
    AppContext, Context, Empty, InteractiveElement, IntoElement, Modifiers, ParentElement, Point,
    Render, StatefulInteractiveElement, Styled, TestAppContext, VisualTestContext, canvas, div,
    size,
};
use std::{cell::RefCell, rc::Rc};

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// A window 200 by 100, and a tooltip 30 by 10.
fn window() -> Bounds<Pixels> {
    rect(0., 0., 200., 100.)
}

fn tip() -> Size<Pixels> {
    size(px(30.), px(10.))
}

/// A tooltip goes centered under the element it's for, `TOOLTIP_GAP`
/// below it.
#[test]
fn a_tooltip_goes_centered_under_its_element() {
    let at = anchored_tooltip_bounds(rect(50., 10., 40., 20.), tip(), window());
    assert_eq!(at, rect(55., 38., 30., 10.));
}

/// With no room under its element but room over it, a tooltip goes
/// `TOOLTIP_GAP` over it.
#[test]
fn with_no_room_under_its_element_a_tooltip_goes_over_it() {
    let at = anchored_tooltip_bounds(rect(50., 70., 40., 20.), tip(), window());
    assert_eq!(at, rect(55., 52., 30., 10.));
}

/// With room neither under its element nor over it, a tooltip goes under
/// it.
#[test]
fn with_room_neither_under_nor_over_its_element_a_tooltip_goes_under_it() {
    let at = anchored_tooltip_bounds(rect(50., 5., 40., 85.), tip(), window());
    assert_eq!(at, rect(55., 98., 30., 10.));
}

/// A tooltip wider than room by its element's side is kept `TOOLTIP_GAP`
/// inside the window's left and right sides, wherever the window is.
#[test]
fn a_tooltip_is_kept_inside_the_windows_sides() {
    let (tip, window) = (size(px(60.), px(10.)), rect(10., 0., 200., 100.));
    let left = anchored_tooltip_bounds(rect(10., 10., 20., 20.), tip, window);
    assert_eq!(left.origin.x, px(18.));
    let right = anchored_tooltip_bounds(rect(190., 10., 20., 20.), tip, window);
    assert_eq!(right.origin.x, px(142.));
}

/// Draws nothing.
struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// A tooltip fading in, or out if not `shown`, from `from`, since `since`,
/// all the way over `over`.
fn fade(
    shown: bool,
    from: f32,
    since: Instant,
    over: Duration,
    cx: &mut TestAppContext,
) -> TooltipFade {
    TooltipFade {
        view: cx.update(|cx| cx.new(|_| Blank).into()),
        bounds: rect(0., 0., 30., 10.),
        shown,
        from,
        since,
        over,
    }
}

fn about(opacity: f32, wanted: f32) -> bool {
    (opacity - wanted).abs() < 1e-4
}

/// Fading in, a tooltip comes in from as far as it was, all the way over
/// its time, and stays all the way in. Before it set off, it's as far in
/// as it was.
#[crate::test]
fn fading_in_a_tooltip_comes_in_over_its_time_from_where_it_was(cx: &mut TestAppContext) {
    let start = cx.executor().now() + ms(1000);
    let fade = fade(true, 0.25, start, ms(100), cx);
    assert_eq!(fade.opacity(start - ms(10)), 0.25);
    assert_eq!(fade.opacity(start), 0.25);
    assert!(about(fade.opacity(start + ms(50)), 0.75));
    assert_eq!(fade.opacity(start + ms(100)), 1.);
    assert_eq!(fade.opacity(start + ms(1000)), 1.);
}

/// Fading out, a tooltip goes from as far in as it was, all the way over
/// its time, and stays gone.
#[crate::test]
fn fading_out_a_tooltip_goes_over_its_time_from_where_it_was(cx: &mut TestAppContext) {
    let start = cx.executor().now();
    let fade = fade(false, 0.75, start, ms(100), cx);
    assert_eq!(fade.opacity(start), 0.75);
    assert!(about(fade.opacity(start + ms(50)), 0.25));
    assert_eq!(fade.opacity(start + ms(100)), 0.);
    assert_eq!(fade.opacity(start + ms(1000)), 0.);
}

/// With no time to take, a tooltip is all the way in, or gone, at once.
#[crate::test]
fn with_no_time_to_take_a_tooltip_is_in_or_gone_at_once(cx: &mut TestAppContext) {
    let start = cx.executor().now();
    assert_eq!(fade(true, 0., start, Duration::ZERO, cx).opacity(start), 1.);
    assert_eq!(
        fade(false, 1., start, Duration::ZERO, cx).opacity(start),
        0.
    );
}

/// The app's tooltips fade in and out at once, till it sets how long each
/// takes.
#[crate::test]
fn the_apps_tooltips_fade_at_once_till_it_sets_how_long(cx: &mut TestAppContext) {
    cx.update(|cx| {
        assert_eq!(cx.tooltip_fades(), (Duration::ZERO, Duration::ZERO));
        cx.set_tooltip_fades(ms(100), ms(300));
        assert_eq!(cx.tooltip_fades(), (ms(100), ms(300)));
    });
}

/// What a tooltip painted: how far in, when, and where.
type Painted = Rc<RefCell<Vec<(f32, Instant, Point<Pixels>)>>>;

/// A tooltip 30 by 10 that writes down how far in it's painted, when and
/// where, each time.
struct Tip(Painted);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let painted = self.0.clone();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let now = cx.background_executor().now();
                painted
                    .borrow_mut()
                    .push((window.element_opacity(), now, bounds.origin));
            },
        )
        .w(px(30.))
        .h(px(10.))
    }
}

/// A button 40 by 20 at 50, 10, with that tooltip.
struct Tipped(Painted);

impl Render for Tipped {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let painted = self.0.clone();
        div().size_full().child(
            div()
                .id("button")
                .absolute()
                .left(px(50.))
                .top(px(10.))
                .w(px(40.))
                .h(px(20.))
                .tooltip(move |_, cx| cx.new(|_| Tip(painted.clone())).into()),
        )
    }
}

/// The window drawn once its clock has moved on by `by`, as its next
/// frame asked: whether it asked for one.
fn next_frame(by: Duration, cx: &mut VisualTestContext) -> bool {
    cx.executor().advance_clock(by);
    let asked = cx.update(|window, cx| window.run_next_frame(cx));
    cx.run_until_parked();
    asked
}

/// A tooltip shows under the element it's for, and fades in over the time
/// set for that, asking for the next frame meanwhile. Drawn again once it
/// goes, it fades out where it was, over the time set for that, from as
/// far in as it got by then, and is gone once out, asking for no more
/// frames. Shown again, it fades in anew.
#[crate::test]
fn a_tooltip_fades_in_as_it_shows_and_out_where_it_was_once_it_goes(cx: &mut TestAppContext) {
    let painted = Painted::default();
    let tipped = Tipped(painted.clone());
    let window = cx.add_window(|_, _| tipped);
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, cx| {
        cx.set_tooltip_fades(ms(400), ms(200));
        window.activate_window();
    });
    cx.run_until_parked();
    let last = || *painted.borrow().last().expect("the tooltip painted");
    let under = point(px(55.), px(38.));

    cx.simulate_mouse_move(point(px(70.), px(20.)), None, Modifiers::none());
    cx.executor().advance_clock(ms(1100));
    cx.run_until_parked();
    let (set_off, shown_at, at) = painted.borrow()[0];
    assert_eq!((set_off, at), (0., under), "setting off, under the button");
    // How far in it is meant to be, `since` it showed.
    let meant = |since: Instant| (since - shown_at).as_secs_f32() / 0.4;
    assert!(next_frame(ms(50), cx));
    let (coming, now, _) = last();
    assert!(
        meant(now) > 0. && meant(now) < 1. && about(coming, meant(now)),
        "{coming}: on its way in"
    );

    cx.simulate_mouse_move(point(px(150.), px(80.)), None, Modifiers::none());
    assert!(next_frame(ms(100), cx));
    let (going, now, at) = last();
    assert!(
        going > coming && going < 1. && about(going, meant(now)),
        "{going}: setting off out from as far as it got"
    );
    assert_eq!(at, under, "where it was");
    assert!(next_frame(ms(100), cx));
    assert!(about(last().0, going - 0.5), "{}: on its way out", last().0);
    let painted_out = painted.borrow().len();
    assert!(next_frame(ms(400), cx));
    assert_eq!(painted.borrow().len(), painted_out, "gone");
    assert!(!next_frame(ms(100), cx), "asking for no more frames");

    // Shown again, it fades in anew, all the way, and then asks for no
    // more frames.
    cx.simulate_mouse_move(point(px(72.), px(20.)), None, Modifiers::none());
    cx.executor().advance_clock(ms(1100));
    cx.run_until_parked();
    assert_eq!(last().0, 0., "setting off anew");
    assert!(next_frame(ms(400), cx));
    assert_eq!(last().0, 1., "all the way in");
    assert!(
        !next_frame(ms(100), cx),
        "asking for no more frames once in"
    );
}
