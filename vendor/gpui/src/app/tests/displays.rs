//! Plays: the app told when the displays change.

use super::*;
use crate::{TestAppContext, px, size};
use std::cell::RefCell;

/// How many displays each handler found, each time it was told.
type Heard = Rc<RefCell<Vec<usize>>>;

fn listen(cx: &mut TestAppContext) -> (Heard, Subscription) {
    let heard = Heard::default();
    let subscription = cx.update(|cx| {
        let heard = heard.clone();
        cx.on_displays_change(move |cx| heard.borrow_mut().push(cx.displays().len()))
    });
    (heard, subscription)
}

/// A handler is told each time a display is connected or disconnected,
/// and finds the displays as they are then.
#[crate::test]
fn a_handler_is_told_each_time_the_displays_change(cx: &mut TestAppContext) {
    let (heard, _subscription) = listen(cx);
    assert!(heard.borrow().is_empty(), "told nothing till they change");
    let second = cx.add_display(size(px(1920.), px(1080.)));
    let third = cx.add_display(size(px(1280.), px(800.)));
    cx.remove_display(second);
    cx.remove_display(third);
    assert_eq!(*heard.borrow(), [2, 3, 2, 1]);
}

/// Every handler is told, and one whose subscription is dropped is told no
/// more.
#[crate::test]
fn a_handler_dropped_is_told_no_more(cx: &mut TestAppContext) {
    let (kept, _kept) = listen(cx);
    let (dropped, subscription) = listen(cx);
    let second = cx.add_display(size(px(1920.), px(1080.)));
    drop(subscription);
    cx.remove_display(second);
    assert_eq!(*kept.borrow(), [2, 1]);
    assert_eq!(*dropped.borrow(), [2]);
}
