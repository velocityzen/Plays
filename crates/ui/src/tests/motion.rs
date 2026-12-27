//! Reducing motion, as told and as the system says, on gpui's test
//! platform; reading the system's own setting is `motion+macos.rs`' and
//! `motion+linux.rs`'.

use std::cell::Cell;
use std::rc::Rc;

use futures::channel::mpsc;
use gpui::prelude::*;
use gpui::{Context, TestAppContext, Window, div};

use super::*;

/// What the UI changes by: its fades, gpui's of its tooltips, and a quick
/// change's time.
fn pace(cx: &mut TestAppContext) -> (Fades, (Duration, Duration), Duration) {
    cx.update(|cx| (Fades::get(cx), cx.tooltip_fades(), quick(cx)))
}

const MOVING: (Fades, (Duration, Duration), Duration) =
    (Fades::UI, (Fades::UI.fade_in, Fades::UI.fade_out), QUICK);
const AT_ONCE: (Fades, (Duration, Duration), Duration) = (
    Fades::NONE,
    (Duration::ZERO, Duration::ZERO),
    Duration::ZERO,
);

/// A change takes the time it takes, or none while motion is reduced.
#[gpui::test]
fn a_change_takes_its_time_or_none(cx: &mut TestAppContext) {
    let second = Duration::from_secs(1);
    assert_eq!(cx.update(|cx| duration(second, cx)), second);
    cx.update(|cx| set_reduced(true, cx));
    assert_eq!(cx.update(|cx| duration(second, cx)), Duration::ZERO);
}

/// The UI moves till it's told not to, then changes at once, whatever
/// fades are set meanwhile, till it's told it can move again: as set.
#[gpui::test]
fn reduced_everything_changes_at_once(cx: &mut TestAppContext) {
    cx.update(|cx| Fades::UI.set(cx));
    assert_eq!(pace(cx), MOVING, "as it starts");
    cx.update(|cx| set_reduced(true, cx));
    assert_eq!(pace(cx), AT_ONCE);
    cx.update(|cx| Fades::UI.set(cx));
    assert_eq!(pace(cx), AT_ONCE, "set again");
    cx.update(|cx| set_reduced(false, cx));
    assert_eq!(pace(cx), MOVING, "as set");
}

/// Counts how often it's drawn.
struct Drawn(Rc<Cell<usize>>);

impl Render for Drawn {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.set(self.0.get() + 1);
        div()
    }
}

/// Each change the system says of is taken as it comes, and draws what
/// shows; the same said again, as when another setting for the display
/// changed, draws nothing. Once the system says no more, it stays.
#[gpui::test]
fn the_systems_changes_are_taken_as_they_come(cx: &mut TestAppContext) {
    let count = Rc::new(Cell::new(0));
    let counted = Rc::clone(&count);
    cx.add_window(move |_, _| Drawn(counted));
    let (told, changes) = mpsc::unbounded();
    cx.update(|cx| follow(changes, cx));
    cx.run_until_parked();
    let mut say = |says: bool| {
        count.set(0);
        told.unbounded_send(says).unwrap();
        cx.run_until_parked();
        (cx.update(|cx| reduced(cx)), count.get() > 0)
    };
    assert_eq!(say(false), (false, false), "as it was");
    assert_eq!(say(true), (true, true));
    assert_eq!(say(true), (true, false), "said again");
    assert_eq!(say(false), (false, true));
    assert_eq!(say(true), (true, true));
    drop(told);
    cx.run_until_parked();
    assert!(cx.update(|cx| reduced(cx)), "it stays");
}
