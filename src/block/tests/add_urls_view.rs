use std::cell::RefCell;
use std::rc::Rc;

use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::testing;
use crate::ui::text_input;
use crate::ui::theme::UiFont;

const NOT_A_URL: &str = "That doesn't look like a URL; it should start with https:// or similar";

fn url(text: &str) -> Source {
    Source::Url(text.to_owned())
}

#[test]
fn urls_are_split_at_spaces_and_line_breaks_in_order() {
    let text =
        " https://a.example/one.mp4\n\nrtsp://b.example/live\r\n\thttp://c.example/x y.example ";
    assert_eq!(
        urls(&text.replace(" y.example", "")),
        Ok(vec![
            url("https://a.example/one.mp4"),
            url("rtsp://b.example/live"),
            url("http://c.example/x"),
        ])
    );
    assert_eq!(
        urls("HTTPS://a.example/One"),
        Ok(vec![url("https://a.example/One")]),
        "as a stream opened by its URL is"
    );
}

#[test]
fn says_which_word_is_not_a_url_or_that_there_is_none() {
    assert_eq!(
        urls("https://a.example/x\nnope https://b.example/y"),
        Err(format!("nope: {NOT_A_URL}"))
    );
    assert_eq!(
        urls("file:///Movies/a.mkv"),
        Err("file:///Movies/a.mkv: file:// streams aren't supported".to_owned())
    );
    assert_eq!(
        urls(" \n\t\r\n"),
        Err("Enter the URL of a stream".to_owned())
    );
    assert_eq!(urls(""), Err("Enter the URL of a stream".to_owned()));
}

#[test]
fn a_long_word_that_wont_do_is_cut_short() {
    let long = format!("é{}", "a".repeat(60));
    let shown = format!("é{}…", "a".repeat(SHOWN_OF_WORD - 1));
    assert_eq!(urls(&long), Err(format!("{shown}: {NOT_A_URL}")));
    let at_most = "a".repeat(SHOWN_OF_WORD);
    assert_eq!(urls(&at_most), Err(format!("{at_most}: {NOT_A_URL}")));
}

/// A sheet in a window of its own, its field holding `text`, its keys
/// bound, and what it says as it's done with.
fn sheet<'a>(
    cx: &'a mut TestAppContext,
    text: Option<&'static str>,
) -> (
    Entity<AddUrlsSheet>,
    Rc<RefCell<Vec<AddUrlsEvent>>>,
    &'a mut VisualTestContext,
) {
    cx.update(|cx| {
        cx.set_global(UiFont("Plays Test".into()));
        text_input::bind_keys(cx);
        bind_keys(cx);
    });
    let (sheet, cx) = cx.add_window_view(|window, cx| AddUrlsSheet::new(text, window, cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let kept = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&sheet, move |_, event: &AddUrlsEvent, _| {
            kept.borrow_mut().push(event.clone());
        })
        .detach();
    });
    cx.run_until_parked();
    (sheet, events, cx)
}

/// What its field holds, and the error it shows, if any.
fn holds(cx: &mut VisualTestContext, sheet: &Entity<AddUrlsSheet>) -> (String, Option<String>) {
    cx.update(|_, cx| {
        let sheet = sheet.read(cx);
        let text = sheet.input.read(cx).text().to_owned();
        (text, sheet.error.as_ref().map(ToString::to_string))
    })
}

/// The streams it was done with, if it added them.
fn added(events: &RefCell<Vec<AddUrlsEvent>>) -> Option<Vec<Source>> {
    match events.borrow().as_slice() {
        [AddUrlsEvent::Add(streams)] => Some(streams.clone()),
        _ => None,
    }
}

#[gpui::test]
fn urls_typed_a_line_each_are_added_by_secondary_return(cx: &mut TestAppContext) {
    let (sheet, events, cx) = sheet(cx, None);
    cx.simulate_input("https://a.example/one");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("rtsp://b.example/two");
    assert!(events.borrow().is_empty(), "Return breaks a line");
    assert_eq!(
        holds(cx, &sheet).0,
        "https://a.example/one\nrtsp://b.example/two"
    );
    cx.simulate_keystrokes("secondary-enter");
    assert_eq!(
        added(&events),
        Some(vec![
            url("https://a.example/one"),
            url("rtsp://b.example/two")
        ])
    );
}

#[gpui::test]
fn a_word_that_wont_do_is_named_and_the_sheet_stays_up_till_cancelled(cx: &mut TestAppContext) {
    let (sheet, events, cx) = sheet(cx, None);
    cx.simulate_input("https://a.example/one nope");
    testing::click(cx, "add-urls-add");
    assert!(events.borrow().is_empty(), "nothing added");
    let why = Some(format!("nope: {NOT_A_URL}"));
    assert_eq!(holds(cx, &sheet).1, why);
    assert!(testing::shows(cx, "add-urls-error"));
    cx.simulate_input("s");
    assert_eq!(holds(cx, &sheet).1, None, "typing takes it away");
    cx.simulate_keystrokes("escape");
    assert!(matches!(
        events.borrow().as_slice(),
        [AddUrlsEvent::Dismiss]
    ));
}

#[gpui::test]
fn nothing_typed_is_not_added(cx: &mut TestAppContext) {
    let (sheet, events, cx) = sheet(cx, None);
    cx.simulate_keystrokes("enter secondary-enter");
    assert!(events.borrow().is_empty());
    let why = Some("Enter the URL of a stream".to_owned());
    assert_eq!(holds(cx, &sheet).1, why);
}

#[gpui::test]
fn text_it_opens_with_says_at_once_why_it_wont_do(cx: &mut TestAppContext) {
    let (sheet, events, cx) = sheet(cx, Some("https://a.example/x\nhello"));
    let why = Some(format!("hello: {NOT_A_URL}"));
    assert_eq!(
        holds(cx, &sheet),
        ("https://a.example/x\nhello".to_owned(), why)
    );
    testing::click(cx, "add-urls-cancel");
    assert!(matches!(
        events.borrow().as_slice(),
        [AddUrlsEvent::Dismiss]
    ));
}

#[gpui::test]
fn text_it_opens_with_that_will_do_is_added_as_it_is(cx: &mut TestAppContext) {
    let (sheet, events, cx) = sheet(cx, Some("https://a.example/x"));
    assert_eq!(holds(cx, &sheet).1, None);
    cx.simulate_keystrokes("secondary-enter");
    assert_eq!(added(&events), Some(vec![url("https://a.example/x")]));
}
