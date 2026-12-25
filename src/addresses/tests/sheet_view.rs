use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    Background, Bounds, Modifiers, Point, Size, TestAppContext, VisualTestContext, point, px,
};

use super::super::form_view::Note;
use super::*;
use crate::testing::{self, A_MOMENT, SLOWLY};
use ui::text_input;
use ui::theme::controls::HEIGHT;
use ui::theme::{UiFont, layout, playlist};

/// A sheet to add to a playlist in a window of its own, its field holding
/// `text`, its keys bound, and what it says as it's done with.
fn sheet<'a>(
    cx: &'a mut TestAppContext,
    text: Option<&'static str>,
) -> (
    Entity<AddressSheet>,
    Rc<RefCell<Vec<AddressEvent>>>,
    &'a mut VisualTestContext,
) {
    cx.update(|cx| {
        cx.set_global(UiFont("Plays Test".into()));
        text_input::bind_keys(cx);
        super::super::bind_keys(cx);
    });
    let (sheet, cx) = cx
        .add_window_view(|window, cx| AddressSheet::new(Purpose::AddToPlaylist, text, window, cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let kept = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&sheet, move |_, event: &AddressEvent, _| {
            kept.borrow_mut().push(event.clone());
        })
        .detach();
    });
    cx.run_until_parked();
    (sheet, events, cx)
}

fn holds(cx: &mut VisualTestContext, sheet: &Entity<AddressSheet>) -> String {
    cx.update(|_, cx| {
        sheet
            .read(cx)
            .form
            .read(cx)
            .input
            .read(cx)
            .text()
            .to_owned()
    })
}

fn note(cx: &mut VisualTestContext, sheet: &Entity<AddressSheet>) -> Option<Note> {
    cx.update(|_, cx| sheet.read(cx).form.read(cx).note(cx))
}

#[gpui::test]
fn text_it_opens_with_says_at_once_why_it_wont_do(cx: &mut TestAppContext) {
    let (sheet, events, cx) = sheet(cx, Some("https://a.example/x, hello"));
    assert_eq!(holds(cx, &sheet), "https://a.example/x\nhello\n");
    assert!(matches!(
        note(cx, &sheet),
        Some(Note::Refused(why)) if why.starts_with("hello: ")
    ));
    testing::click(cx, "addresses-cancel");
    assert!(matches!(
        events.borrow().as_slice(),
        [AddressEvent::Dismiss]
    ));
}

#[gpui::test]
fn text_it_opens_with_that_will_do_is_taken_as_it_is(cx: &mut TestAppContext) {
    let (sheet, events, cx) = sheet(cx, Some("https://a.example/x"));
    assert_eq!(note(cx, &sheet), None);
    cx.simulate_keystrokes("secondary-enter");
    let taken = events.borrow();
    let [AddressEvent::Confirm(sources)] = taken.as_slice() else {
        panic!("not confirmed: {taken:?}");
    };
    assert_eq!(sources[0].address(), "https://a.example/x");
}

#[gpui::test]
fn a_click_outside_it_cancels_and_one_in_it_does_not(cx: &mut TestAppContext) {
    let (_, events, cx) = sheet(cx, None);
    testing::click(cx, "text-input");
    assert!(events.borrow().is_empty());
    cx.simulate_click(point(px(2.), px(2.)), Modifiers::none());
    assert!(matches!(
        events.borrow().as_slice(),
        [AddressEvent::Dismiss]
    ));
}

/// How far in it is, from 0 to 1, what it darkens the window with drawn as
/// far in.
fn drawn_in(cx: &mut VisualTestContext, sheet: &Entity<AddressSheet>) -> f32 {
    testing::draw(cx);
    cx.update(|window, cx| {
        let shown = sheet.read(cx).shown.at(ui::now(cx));
        let dark = Background::from(black().opacity(dialog::BACKDROP).opacity(shown));
        let whole = Bounds::new(Point::default(), window.viewport_size());
        assert!(window.painted_quads().contains(&(whole, dark)), "{shown}");
        shown
    })
}

#[gpui::test]
fn it_fades_in_as_it_opens_and_out_once_done_with_taking_nothing(cx: &mut TestAppContext) {
    cx.update(|cx| Fades::both(SLOWLY).set(cx));
    let (sheet, events, cx) = sheet(cx, None);
    let partway = |shown: f32| shown > 0. && shown < 0.1;
    let asks_for_a_frame =
        |cx: &mut VisualTestContext| cx.update(|window, cx| window.run_next_frame(cx));

    cx.executor().advance_clock(A_MOMENT);
    let coming = drawn_in(cx, &sheet);
    assert!(partway(coming), "{coming}: on its way in");
    assert!(asks_for_a_frame(cx), "drawn frame after frame meanwhile");
    cx.simulate_input("typed");
    assert_eq!(holds(cx, &sheet), "typed", "it takes the keys meanwhile");

    cx.executor().advance_clock(SLOWLY);
    assert_eq!(drawn_in(cx, &sheet), 1., "all the way in");

    testing::click(cx, "addresses-cancel");
    cx.executor().advance_clock(A_MOMENT);
    let going = drawn_in(cx, &sheet);
    assert!(partway(1. - going), "{going}: on its way out");
    assert!(asks_for_a_frame(cx));
    assert!(!cx.update(|_, cx| sheet.read(cx).gone(cx)));

    // Its buttons, a click around it and its keys do nothing now.
    testing::click(cx, "addresses-cancel");
    testing::click(cx, "addresses-confirm");
    cx.simulate_click(point(px(2.), px(2.)), Modifiers::none());
    testing::press(cx, "escape");
    assert!(matches!(
        events.borrow().as_slice(),
        [AddressEvent::Dismiss]
    ));

    cx.executor().advance_clock(SLOWLY);
    assert_eq!(drawn_in(cx, &sheet), 0.);
    assert!(cx.update(|_, cx| sheet.read(cx).gone(cx)));
}

/// Return pressed twice, or a double-click on its button, before it's drawn
/// again: what's typed opens once.
#[gpui::test]
fn it_is_answered_once(cx: &mut TestAppContext) {
    let (sheet, events, cx) = sheet(cx, None);
    let form = cx.update(|_, cx| sheet.read(cx).form.clone());
    form.update(cx, |_, cx| {
        cx.emit(AddressEvent::Confirm(Vec::new()));
        cx.emit(AddressEvent::Confirm(Vec::new()));
        cx.emit(AddressEvent::Dismiss);
    });
    cx.run_until_parked();
    assert!(matches!(
        events.borrow().as_slice(),
        [AddressEvent::Confirm(_)]
    ));
}

/// Expanded in the smallest player window, and in the playlist window as
/// it opens, with a real font: its buttons are in the window, and the
/// field shows two lines at least.
#[test]
fn expanded_it_fits_in_a_small_window() {
    let cx = &mut TestAppContext::with_native_text();
    let (_, _, cx) = sheet(cx, Some("/a.mkv\n/b.mkv\n/c.mkv\n/d.mkv\n/e.mkv\n/f.mkv"));
    let mut fits = |window: Size<Pixels>| {
        cx.simulate_resize(window);
        cx.run_until_parked();
        let field = testing::find(cx, "text-input");
        let note = testing::find(cx, "addresses-note");
        let confirm = testing::find(cx, "addresses-confirm");
        assert!(field.size.height > HEIGHT[2] * 1.5, "{window:?}: {field:?}");
        assert!(note.top() >= field.bottom(), "{window:?}: {note:?}");
        assert!(confirm.top() >= note.bottom(), "{window:?}: {confirm:?}");
        assert!(confirm.bottom() < window.height, "{window:?}: {confirm:?}");
        field.size.height
    };
    let small = fits(layout::WINDOW_MIN_SIZE);
    fits(playlist::WINDOW_SIZE);
    assert!(
        fits(layout::WINDOW_SIZE) > small,
        "all its lines, with room"
    );
}

/// Why a line won't do is wrapped to a small window, with a real font: none
/// of it is past the sheet's edge.
#[test]
fn why_a_line_will_not_do_is_wrapped_in_a_small_window() {
    let cx = &mut TestAppContext::with_native_text();
    let (_, _, cx) = sheet(cx, Some("/a.mkv\nnot an address"));
    for window in [layout::WINDOW_MIN_SIZE, playlist::WINDOW_SIZE] {
        cx.simulate_resize(window);
        cx.run_until_parked();
        let why = testing::find(cx, "addresses-error");
        let lines: Vec<_> = testing::painted(cx)
            .into_iter()
            .filter(|(_, at)| why.contains(&at.origin))
            .collect();
        assert!(!lines.is_empty());
        for (line, at) in lines {
            assert!(at.right() <= why.right(), "{line}: {at:?} in {why:?}");
        }
        assert!(why.right() < window.width, "{why:?} in {window:?}");
    }
}
