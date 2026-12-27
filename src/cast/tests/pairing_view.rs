//! The sheet that asks for a PIN, in a window of its own, over pairing
//! that's only made up.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::cast::target::{Error, Pairing};
use crate::testing::{self, A_MOMENT, SLOWLY, click, press};
use ui::text_input;
use ui::theme::UiFont;

/// Pairs with any PIN, and counts itself in `going` while it's kept.
struct Counted(Arc<AtomicUsize>);

impl Counted {
    fn new(going: Arc<AtomicUsize>) -> Self {
        going.fetch_add(1, Ordering::SeqCst);
        Self(going)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Pairing for Counted {
    fn finish(self: Box<Self>, _: &str) -> Result<(), Error> {
        Ok(())
    }
}

/// A sheet, its field focused, for the PIN a TV shows, fading slowly.
struct Asking {
    sheet: Entity<PairingSheet>,
    /// How many pairings go on.
    going: Arc<AtomicUsize>,
    /// What it said as it was done with.
    events: Rc<RefCell<Vec<PairingEvent>>>,
}

impl Asking {
    fn going(&self) -> usize {
        self.going.load(Ordering::SeqCst)
    }

    fn typed(&self, cx: &VisualTestContext) -> String {
        self.sheet
            .read_with(cx, |sheet, cx| sheet.input.read(cx).text().to_owned())
    }
}

fn ask(cx: &mut TestAppContext) -> (Asking, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(UiFont("Plays Test".into()));
        cx.set_global(Casting::local(Vec::new()));
        text_input::bind_keys(cx);
        bind_keys(cx);
    });
    let going = Arc::new(AtomicUsize::new(0));
    let start: StartPairing = {
        let going = Arc::clone(&going);
        Arc::new(move || Ok(Box::new(Counted::new(Arc::clone(&going)))))
    };
    let (sheet, cx) =
        cx.add_window_view(|_, cx| PairingSheet::new("Fake TV".into(), Asks::Pin, start, None, cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let said = Rc::clone(&events);
    cx.update(|_, cx| {
        cx.subscribe(&sheet, move |_, event: &PairingEvent, _| {
            said.borrow_mut().push(event.clone());
        })
        .detach();
    });
    cx.executor().advance_clock(PAIRING_POLL);
    testing::draw(cx);
    assert!(sheet.read_with(cx, |sheet, _| sheet.wants_pin()));
    testing::fade_over(cx, SLOWLY);
    let asking = Asking {
        sheet,
        going,
        events,
    };
    (asking, cx)
}

/// Cancelled, it stops pairing then, not once it has faded out, as a window
/// that's covered may not draw it for long; and it says so once.
#[gpui::test]
fn cancelled_it_stops_pairing_at_once_and_then_fades_out(cx: &mut TestAppContext) {
    let (asking, cx) = ask(cx);
    assert_eq!(asking.going(), 1, "till it's typed");
    cx.simulate_input("12");

    press(cx, "escape");
    assert_eq!(asking.going(), 0);
    assert!(matches!(
        asking.events.borrow().as_slice(),
        [PairingEvent::Dismiss]
    ));

    cx.executor().advance_clock(A_MOMENT);
    assert!(testing::shows(cx, "pairing"), "on its way out");
    let gone = |cx: &VisualTestContext| {
        (asking.sheet).read_with(cx, |sheet, cx| sheet.sheet().is_gone(cx))
    };
    assert!(!gone(cx));
    assert_eq!(asking.typed(cx), "12", "as it was");
    click(cx, "pairing-pair");
    click(cx, "pairing-cancel");
    press(cx, "enter escape");
    assert_eq!(asking.events.borrow().len(), 1, "it takes nothing now");
    assert_eq!(asking.going(), 0);

    cx.executor().advance_clock(SLOWLY);
    assert!(gone(cx));
}

#[gpui::test]
fn paired_it_says_so_once_and_fades_out(cx: &mut TestAppContext) {
    let (asking, cx) = ask(cx);
    cx.simulate_input("1234");
    press(cx, "enter");
    cx.executor().advance_clock(PAIRING_POLL);
    cx.run_until_parked();
    let paired = || matches!(asking.events.borrow().as_slice(), [PairingEvent::Paired]);
    assert!(paired());
    assert_eq!(asking.going(), 0);
    assert!(testing::shows(cx, "pairing"), "on its way out");

    click(cx, "pairing-cancel");
    cx.executor().advance_clock(PAIRING_POLL * 3);
    cx.run_until_parked();
    assert!(paired(), "and not dismissed, nor paired again");
}

/// Cancelled just as the TV shows a PIN, before the sheet has drawn its
/// field: the field doesn't take the keys from the window under it.
#[gpui::test]
fn cancelled_as_the_pin_is_shown_it_does_not_take_the_keys(cx: &mut TestAppContext) {
    let (asking, cx) = ask(cx);
    cx.update(|window, cx| {
        window.blur();
        asking.sheet.update(cx, |sheet, cx| {
            sheet.focused = false;
            sheet.done(PairingEvent::Dismiss, cx);
        });
    });
    testing::draw(cx);
    assert!(testing::shows(cx, "pairing"), "on its way out");
    let focused = cx.update(|window, cx| {
        (asking.sheet.read(cx).input)
            .focus_handle(cx)
            .is_focused(window)
    });
    assert!(!focused);
}
