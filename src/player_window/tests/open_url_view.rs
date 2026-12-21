use std::cell::RefCell;
use std::rc::Rc;

use gpui::{ClipboardItem, TestAppContext, VisualTestContext};

use super::*;
use crate::testing;
use ui::text_input;
use ui::theme::UiFont;

const NOT_A_URL: &str = "That doesn't look like a URL; it should start with https:// or similar";

fn url(text: &str) -> Source {
    Source::Url(text.to_owned())
}

/// A form in a window of its own, its keys bound, and what it says as it's
/// done with.
fn form(
    cx: &mut TestAppContext,
) -> (
    Entity<UrlForm>,
    Rc<RefCell<Vec<OpenUrlEvent>>>,
    &mut VisualTestContext,
) {
    cx.update(|cx| {
        cx.set_global(UiFont("Plays Test".into()));
        text_input::bind_keys(cx);
        bind_keys(cx);
    });
    let (form, cx) = cx.add_window_view(|_, cx| UrlForm::new(cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let kept = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&form, move |_, event: &OpenUrlEvent, _| {
            kept.borrow_mut().push(event.clone());
        })
        .detach();
    });
    focus(cx, &form);
    (form, events, cx)
}

/// Focus its field, as showing it does.
fn focus(cx: &mut VisualTestContext, form: &Entity<UrlForm>) {
    cx.update(|window, cx| form.update(cx, |form, cx| form.focus(window, cx)));
    cx.run_until_parked();
}

/// What its field holds, and the error it shows, if any.
fn holds(cx: &mut VisualTestContext, form: &Entity<UrlForm>) -> (String, Option<String>) {
    cx.update(|_, cx| {
        let form = form.read(cx);
        let text = form.input.read(cx).text().to_owned();
        (text, form.error.as_ref().map(ToString::to_string))
    })
}

/// The streams it opened, if it was done with by opening them.
fn opened(events: &RefCell<Vec<OpenUrlEvent>>) -> Option<Vec<Source>> {
    match events.borrow().as_slice() {
        [OpenUrlEvent::Open(streams)] => Some(streams.clone()),
        _ => None,
    }
}

#[gpui::test]
fn one_url_opens_by_return_as_before(cx: &mut TestAppContext) {
    let (_, events, cx) = form(cx);
    cx.simulate_input("rtsp://viewer:secret@192.0.2.1/live");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        opened(&events),
        Some(vec![url("rtsp://viewer:secret@192.0.2.1/live")])
    );
}

#[gpui::test]
fn urls_a_space_apart_open_at_once_in_order(cx: &mut TestAppContext) {
    let (_, events, cx) = form(cx);
    cx.simulate_input("https://a.example/one.mp4  rtsp://b.example/live https://c.example/x.m3u8");
    testing::click(cx, "open-url-open");
    assert_eq!(
        opened(&events),
        Some(vec![
            url("https://a.example/one.mp4"),
            url("rtsp://b.example/live"),
            url("https://c.example/x.m3u8"),
        ])
    );
}

#[gpui::test]
fn urls_pasted_a_line_each_stay_apart(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    cx.write_to_clipboard(ClipboardItem::new_string(
        "https://a.example/one\r\nrtsp://b.example/two\n".into(),
    ));
    cx.simulate_keystrokes("secondary-v");
    assert_eq!(
        holds(cx, &form).0,
        "https://a.example/one rtsp://b.example/two"
    );
    cx.simulate_keystrokes("enter");
    assert_eq!(
        opened(&events),
        Some(vec![
            url("https://a.example/one"),
            url("rtsp://b.example/two")
        ])
    );
}

#[gpui::test]
fn a_word_that_wont_do_is_named_and_nothing_opens_till_cancelled(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    cx.simulate_input("https://a.example/one nope");
    cx.simulate_keystrokes("enter");
    assert!(events.borrow().is_empty(), "nothing opened");
    assert_eq!(holds(cx, &form).1, Some(format!("nope: {NOT_A_URL}")));
    assert!(testing::shows(cx, "open-url-error"));
    cx.simulate_input("s");
    assert_eq!(holds(cx, &form).1, None, "typing takes it away");
    cx.simulate_keystrokes("escape");
    assert!(matches!(
        events.borrow().as_slice(),
        [OpenUrlEvent::Dismiss]
    ));
}

#[gpui::test]
fn nothing_typed_opens_nothing_and_says_so(cx: &mut TestAppContext) {
    let (form, events, cx) = form(cx);
    cx.simulate_input("   ");
    cx.simulate_keystrokes("enter");
    assert!(events.borrow().is_empty());
    assert_eq!(
        holds(cx, &form).1,
        Some("Enter the URL of a stream".to_owned())
    );
}

#[gpui::test]
fn an_empty_field_takes_the_clipboard_only_when_it_holds_urls_alone(cx: &mut TestAppContext) {
    let (form, _, cx) = form(cx);
    cx.write_to_clipboard(ClipboardItem::new_string("see https://a.example/x".into()));
    focus(cx, &form);
    assert_eq!(holds(cx, &form).0, "", "words that aren't URLs");

    cx.write_to_clipboard(ClipboardItem::new_string(
        "HTTPS://a.example/X\nrtsp://b.example/live\n".into(),
    ));
    focus(cx, &form);
    assert_eq!(
        holds(cx, &form).0,
        "https://a.example/X rtsp://b.example/live",
        "as they'd open"
    );

    cx.write_to_clipboard(ClipboardItem::new_string("https://c.example/other".into()));
    focus(cx, &form);
    assert_eq!(
        holds(cx, &form).0,
        "https://a.example/X rtsp://b.example/live",
        "not once it holds something"
    );
}
