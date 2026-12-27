use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{ClipboardItem, TestAppContext, VisualTestContext};

use super::*;
use crate::{hotkeys, testing};
use ui::text_input;
use ui::theme::UiFont;

const NOT_AN_ADDRESS: &str =
    "That isn't an address; a URL starts with https:// or similar, and a path with / or ~/";

fn url(text: &str) -> Source {
    Source::Url(text.to_owned())
}

/// A form in a window of its own, its keys bound, and what it says as it's
/// done with.
fn form(
    cx: &mut TestAppContext,
) -> (
    Entity<AddressForm>,
    Rc<RefCell<Vec<AddressEvent>>>,
    &mut VisualTestContext,
) {
    cx.update(|cx| {
        cx.set_global(UiFont("Plays Test".into()));
        text_input::bind_keys(cx);
        bind_keys(cx);
    });
    let (form, cx) = cx.add_window_view(|_, cx| AddressForm::new("Open", cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let kept = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&form, move |_, event: &AddressEvent, _| {
            kept.borrow_mut().push(event.clone());
        })
        .detach();
    });
    focus(cx, &form);
    (form, events, cx)
}

/// Focus its field, as showing it does.
fn focus(cx: &mut VisualTestContext, form: &Entity<AddressForm>) {
    cx.update(|window, cx| form.update(cx, |form, cx| form.focus(window, cx)));
    cx.run_until_parked();
}

/// What its field holds.
fn holds(cx: &mut VisualTestContext, form: &Entity<AddressForm>) -> String {
    cx.update(|_, cx| form.read(cx).input.read(cx).text().to_owned())
}

fn note(cx: &mut VisualTestContext, form: &Entity<AddressForm>) -> Option<Note> {
    cx.update(|_, cx| form.read(cx).note(cx))
}

fn says(text: &str) -> Option<Note> {
    Some(Note::Says(text.to_owned()))
}

fn expanded(cx: &mut VisualTestContext, form: &Entity<AddressForm>) -> bool {
    cx.update(|_, cx| form.read(cx).expanded)
}

fn copy(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
}

/// What it opened, if it was done with by opening it.
fn opened(events: &RefCell<Vec<AddressEvent>>) -> Option<Vec<Source>> {
    match events.borrow().as_slice() {
        [AddressEvent::Confirm(sources)] => Some(sources.clone()),
        _ => None,
    }
}

#[gpui::test]
fn one_url_opens_by_return_from_one_line(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    cx.simulate_input("rtsp://viewer:secret@192.0.2.1/live");
    assert_eq!(note(cx, &form), None, "nothing to say of one");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        opened(&events),
        Some(vec![url("rtsp://viewer:secret@192.0.2.1/live")])
    );
}

#[gpui::test]
fn several_on_one_line_are_counted_and_open_in_order(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    cx.simulate_input("https://a.example/one.mp4, rtsp://b.example/live /Movies/a b.mkv");
    assert_eq!(note(cx, &form), says("2 streams and 1 file"));
    assert!(testing::shows(cx, "addresses-note"));
    testing::click(cx, "addresses-confirm");
    assert_eq!(
        opened(&events),
        Some(vec![
            url("https://a.example/one.mp4"),
            url("rtsp://b.example/live"),
            Source::File(PathBuf::from("/Movies/a b.mkv")),
        ])
    );
}

#[gpui::test]
fn several_pasted_go_in_a_line_each_whatever_stood_between_them(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    copy(
        cx,
        "https://a.example/one, rtsp://b.example/two\r\n/Movies/My Film, Part 2.mkv",
    );
    cx.simulate_keystrokes("secondary-v");
    assert!(expanded(cx, &form));
    assert_eq!(
        holds(cx, &form),
        "https://a.example/one\nrtsp://b.example/two\n/Movies/My Film, Part 2.mkv\n"
    );
    assert_eq!(note(cx, &form), says("2 streams and 1 file"));

    // Return goes on to another line, and typing goes on there.
    cx.simulate_keystrokes("enter");
    cx.simulate_input("https://c.example/three");
    assert!(events.borrow().is_empty(), "nothing opened yet");
    assert_eq!(note(cx, &form), says("3 streams and 1 file"));
    cx.simulate_keystrokes("secondary-enter");
    assert_eq!(
        opened(&events),
        Some(vec![
            url("https://a.example/one"),
            url("rtsp://b.example/two"),
            Source::File(PathBuf::from("/Movies/My Film, Part 2.mkv")),
            url("https://c.example/three"),
        ])
    );
}

#[gpui::test]
fn several_pasted_after_another_do_not_run_into_it(cx: &mut TestAppContext) {
    let (form, _, cx) = form(cx);
    cx.simulate_input("https://a.example/one");
    copy(cx, "/b.mkv,/c.mkv");
    cx.simulate_keystrokes("secondary-v");
    assert_eq!(holds(cx, &form), "https://a.example/one\n/b.mkv\n/c.mkv\n");
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(holds(cx, &form), "https://a.example/one", "undone as one");
}

#[gpui::test]
fn one_pasted_stays_on_its_line(cx: &mut TestAppContext) {
    let (form, _, cx) = form(cx);
    copy(cx, "https://a.example/one\n");
    cx.simulate_keystrokes("secondary-v");
    assert!(!expanded(cx, &form));
    assert_eq!(holds(cx, &form), "https://a.example/one");
}

#[gpui::test]
fn its_button_gives_the_field_several_lines_and_one_again(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    let height = |cx: &mut VisualTestContext| testing::find(cx, "text-input").size.height;
    let one = height(cx);
    testing::click(cx, "addresses-expand");
    assert!(height(cx) > one * 3.);
    assert_eq!(note(cx, &form), says(EMPTY));

    // The field has the keys again: Return breaks a line.
    cx.simulate_input("https://a.example/one");
    cx.simulate_keystrokes("enter");
    assert!(events.borrow().is_empty());
    assert_eq!(note(cx, &form), says("1 stream"));
    testing::click(cx, "addresses-expand");
    assert_eq!(height(cx), one);
    assert_eq!(holds(cx, &form), "https://a.example/one");
    cx.simulate_keystrokes("enter");
    assert_eq!(opened(&events), Some(vec![url("https://a.example/one")]));
}

#[gpui::test]
fn expanded_with_several_each_gets_a_line_and_it_stays_expanded(cx: &mut TestAppContext) {
    let (form, _, cx) = form(cx);
    cx.simulate_input("https://a.example/one rtsp://b.example/two");
    testing::click(cx, "addresses-expand");
    let lines = "https://a.example/one\nrtsp://b.example/two\n";
    assert_eq!(holds(cx, &form), lines);
    testing::click(cx, "addresses-expand");
    assert!(expanded(cx, &form), "they don't go back on one line");
    assert_eq!(holds(cx, &form), lines);
}

#[gpui::test]
fn shift_return_goes_on_to_a_line_of_its_own(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    cx.simulate_keystrokes("shift-enter");
    assert!(expanded(cx, &form));
    assert_eq!(holds(cx, &form), "", "nothing to leave a line for");
    cx.simulate_input("/a.mkv");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("/b.mkv");
    assert_eq!(holds(cx, &form), "/a.mkv\n/b.mkv");
    assert!(events.borrow().is_empty());
}

#[gpui::test]
fn shift_return_after_several_on_one_line_leaves_one_line_empty(cx: &mut TestAppContext) {
    let (form, _, cx) = form(cx);
    cx.simulate_input("/a.mkv, /b.mkv");
    cx.simulate_keystrokes("shift-enter");
    assert_eq!(holds(cx, &form), "/a.mkv\n/b.mkv\n");
}

#[gpui::test]
fn one_that_wont_do_is_named_and_nothing_opens_till_cancelled(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    cx.simulate_input("https://a.example/one nope");
    assert_eq!(note(cx, &form), None, "not while it's typed on one line");
    cx.simulate_keystrokes("enter");
    assert!(events.borrow().is_empty(), "nothing opened");
    let why = format!("nope: {NOT_AN_ADDRESS}");
    assert_eq!(note(cx, &form), Some(Note::Refused(why)));
    assert!(testing::shows(cx, "addresses-error"));
    cx.simulate_input("s");
    assert!(
        !testing::shows(cx, "addresses-error"),
        "typing takes it away"
    );
    cx.simulate_keystrokes("escape");
    assert!(matches!(
        events.borrow().as_slice(),
        [AddressEvent::Dismiss]
    ));
}

#[gpui::test]
fn several_lines_say_which_wont_do_as_they_are_typed(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    copy(cx, "/a.mkv\nnope\n/b.mkv");
    cx.simulate_keystrokes("secondary-v");
    let why = format!("nope: {NOT_AN_ADDRESS}");
    assert_eq!(note(cx, &form), says(&why));
    assert!(!testing::shows(cx, "addresses-error"), "not refused yet");
    cx.simulate_keystrokes("secondary-enter");
    assert!(events.borrow().is_empty());
    assert_eq!(note(cx, &form), Some(Note::Refused(why)));
}

/// A line filled in that's no address is named, its breaks gone, as the
/// field has one line.
#[gpui::test]
fn a_line_filled_in_that_wont_do_is_named(cx: &mut TestAppContext) {
    let (form, _, cx) = form(cx);
    form.update(cx, |form, cx| form.fill("\nnope\n", cx));
    assert_eq!(holds(cx, &form), "nope");
    assert!(matches!(note(cx, &form), Some(Note::Refused(_))));
}

#[gpui::test]
fn nothing_typed_opens_nothing_and_says_so(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    cx.simulate_input("   ");
    cx.simulate_keystrokes("enter");
    assert!(events.borrow().is_empty());
    let why = "Enter the URL of a stream or the path of a file".to_owned();
    assert_eq!(note(cx, &form), Some(Note::Refused(why)));
}

#[gpui::test]
fn an_empty_field_takes_the_clipboard_only_when_it_holds_addresses_alone(cx: &mut TestAppContext) {
    let (form, _, cx) = form(cx);
    for other in ["see https://a.example/x", "// a note"] {
        copy(cx, other);
        focus(cx, &form);
        assert_eq!(holds(cx, &form), "", "{other}");
    }

    copy(cx, "https://a.example/x\n");
    focus(cx, &form);
    assert_eq!(holds(cx, &form), "https://a.example/x");
    assert!(!expanded(cx, &form));
    copy(cx, "https://b.example/other");
    focus(cx, &form);
    assert_eq!(
        holds(cx, &form),
        "https://a.example/x",
        "not once it holds something"
    );

    cx.simulate_keystrokes("secondary-a backspace");
    copy(cx, "https://a.example/x, ~/Movies/a b.mkv");
    focus(cx, &form);
    assert!(expanded(cx, &form));
    assert_eq!(holds(cx, &form), "https://a.example/x\n~/Movies/a b.mkv\n");
    // All of it selected, typed over.
    cx.simulate_input("/");
    assert_eq!(holds(cx, &form), "/");
}

#[test]
fn the_key_that_opens_is_shown_as_hotkeys_are() {
    assert_eq!(CONFIRM_SHOWN, hotkeys::display(CONFIRM_KEY));
}
