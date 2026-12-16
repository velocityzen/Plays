use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use gpui::{DevicePixels, TestAppContext, px, size};
use hegel::TestCase;
use hegel::generators as gs;

use super::hooks::remember;
use super::{Screen, connected, list, on_change, pixels, seen, shows_hdr};

/// Up to four displays, their screens remembered as the app starts.
fn displays(tc: &TestCase) -> (TestAppContext, Vec<Screen>) {
    let cx = TestAppContext::single();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(4)) {
        cx.add_display(size(px(1280.), px(720.)));
    }
    let all = cx.update(|cx| list(cx));
    cx.update(|cx| remember(all.clone(), cx));
    (cx, all)
}

/// Some of `all`, each showing HDR or not.
fn some_of(tc: &TestCase, all: &[Screen]) -> (Vec<Screen>, BTreeSet<u32>) {
    let screens: Vec<_> = (all.iter())
        .filter(|_| tc.draw(gs::booleans()))
        .cloned()
        .collect();
    let hdr = (screens.iter())
        .filter(|_| tc.draw(gs::booleans()))
        .map(|screen| screen.id)
        .collect();
    (screens, hdr)
}

/// Screens that come and go and turn HDR on and off, in any order, are a
/// change heard each time what's seen differs from what was seen last, and
/// only then.
#[hegel::test(test_cases = 200)]
fn a_change_is_heard_whenever_what_is_seen_differs_and_only_then(tc: TestCase) {
    let (cx, all) = displays(&tc);
    let heard = Rc::new(Cell::new(0));
    let hearing = heard.clone();
    cx.update(|cx| on_change(cx, move |_| hearing.set(hearing.get() + 1)).detach());
    let mut last = (all.clone(), BTreeSet::new());
    let mut changes = 0;
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(12)) {
        let now = some_of(&tc, &all);
        cx.update(|cx| seen(now.0.clone(), now.1.clone(), cx));
        changes += usize::from(now != last);
        assert_eq!(heard.get(), changes, "{now:?} after {last:?}");
        last = now;
    }
}

/// Screens that come and go and turn HDR on and off, in any order: those
/// last seen are connected, each showing HDR as it was last seen.
#[hegel::test(test_cases = 200)]
fn the_screens_last_seen_are_connected_showing_hdr_as_seen(tc: TestCase) {
    let (cx, all) = displays(&tc);
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(12)) {
        let (screens, hdr) = some_of(&tc, &all);
        cx.update(|cx| seen(screens.clone(), hdr.clone(), cx));
        assert_eq!(cx.update(|cx| connected(cx)), screens);
        for screen in &screens {
            let shows = cx.update(|cx| shows_hdr(screen, cx));
            assert_eq!(shows, hdr.contains(&screen.id), "{screen:?}");
        }
    }
}

/// A screen shows the pixels its display says, where it says them in
/// whole pixels, else its bounds, rounded.
#[hegel::test(test_cases = 300)]
fn a_screen_shows_the_pixels_its_display_says_else_its_bounds(tc: TestCase) {
    let length = |tc: &TestCase| tc.draw(gs::floats::<f32>().min_value(0.0).max_value(100_000.0));
    let (across, down) = (length(&tc), length(&tc));
    let said = tc.draw(gs::booleans()).then(|| {
        (
            tc.draw(gs::integers::<i32>()),
            tc.draw(gs::integers::<i32>()),
        )
    });
    let cx = TestAppContext::single();
    let display = cx.add_display_of(
        size(px(across), px(down)),
        said.map(|(across, down)| size(DevicePixels(across), DevicePixels(down))),
    );
    let shown = cx.update(|cx| {
        let screens = list(cx);
        let screen = screens
            .iter()
            .find(|screen| screen.id == u32::from(display));
        pixels(screen.unwrap(), cx)
    });
    let expected = match said {
        Some((across, down)) if across >= 0 && down >= 0 => (across as u32, down as u32),
        _ => (across.round() as u32, down.round() as u32),
    };
    assert_eq!(shown, expected);
}
