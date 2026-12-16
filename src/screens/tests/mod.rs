use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use gpui::{Bounds, DevicePixels, TestAppContext, point, px, size};

use super::hooks::remember;
use super::{beside, connected, list, next_to, on_change, pixels, seen, shows_hdr, watch};
use crate::ui::theme::layout::WINDOW_GAP;

#[cfg(target_os = "macos")]
#[path = "mod+macos.rs"]
mod macos;

#[test]
fn a_window_opens_beside_the_one_it_came_from() {
    let room = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.)));
    let new = size(px(600.), px(400.));
    let at =
        |x: f32, y: f32, width: f32| Bounds::new(point(px(x), px(y)), size(px(width), px(500.)));

    let right = beside(at(100., 100., 800.), new, room);
    assert_eq!(
        right.origin,
        point(px(900.) + WINDOW_GAP, px(100.)),
        "to the right"
    );
    assert_eq!(right.size, new);

    let left = beside(at(1000., 100., 800.), new, room);
    assert_eq!(
        left.origin.x,
        px(400.) - WINDOW_GAP,
        "to the left, with no room right"
    );

    let middle = beside(at(300., 100., 1400.), new, room);
    assert_eq!(
        middle.origin.x,
        px(660.),
        "centered, with room on neither side"
    );

    let low = beside(at(100., 900., 800.), new, room);
    assert_eq!(
        low.origin.y,
        px(680.),
        "up from the bottom, to stay on the screen"
    );

    let wide = beside(at(100., 100., 800.), size(px(2400.), px(400.)), room);
    assert_eq!(
        wide.origin.x,
        px(0.),
        "its left edge on it, when it's wider than that"
    );
}

#[test]
fn a_window_with_no_room_beside_one_it_would_cover_opens_a_step_down_from_it() {
    let room = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.)));
    let new = size(px(960.), px(540.));
    let middle = beside(
        Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(500.))),
        new,
        room,
    );
    assert_eq!(
        next_to(middle, new, room).origin,
        middle.origin + point(WINDOW_GAP * 2., WINDOW_GAP * 2.),
        "not over it, the same size, from its corner"
    );
    let next = next_to(middle, new, room);
    assert_ne!(next_to(next, new, room).origin, next.origin, "nor the next");
    // Beside it, or where `beside` puts one not from its corner, as before.
    let left = Bounds::new(point(px(100.), px(100.)), size(px(800.), px(500.)));
    assert_eq!(next_to(left, new, room), beside(left, new, room));
    let wider = Bounds::new(point(px(300.), px(100.)), size(px(1400.), px(500.)));
    assert_eq!(next_to(wider, new, room), beside(wider, new, room));
    let low = Bounds::new(point(px(480.), px(540.)), new);
    assert_eq!(
        next_to(low, new, room).origin,
        point(px(480.) + WINDOW_GAP * 2., px(540.)),
        "on the screen still"
    );
}

/// The screens connected are heard as they come and go, with no timer to
/// wait for, and what follows them hears each change.
#[gpui::test]
fn the_screens_are_heard_as_they_come_and_go(cx: &mut TestAppContext) {
    let changes = Rc::new(Cell::new(0));
    cx.update(|cx| {
        watch(cx);
        let changes = changes.clone();
        on_change(cx, move |_| changes.set(changes.get() + 1)).detach();
    });
    let ids = |cx: &TestAppContext| -> Vec<u32> {
        cx.update(|cx| connected(cx).iter().map(|screen| screen.id).collect())
    };
    let main = ids(cx);
    let projector = cx.add_display(size(px(1280.), px(720.)));
    assert_eq!(ids(cx), [main.clone(), vec![u32::from(projector)]].concat());
    assert_eq!(changes.get(), 1, "connected");
    cx.remove_display(projector);
    assert_eq!(ids(cx), main);
    assert_eq!(changes.get(), 2, "gone");
}

/// Without a test's hooks, the mouse is where the system says, wherever a
/// test put it. A test's is where it put it, and nowhere till it does.
#[gpui::test]
fn without_a_tests_hooks_the_mouse_is_where_the_system_says(cx: &mut TestAppContext) {
    use super::Hooks;
    use super::hooks::{Hooked, MouseAt};
    use crate::hooks::Unhooked;

    cx.update(|cx| {
        assert_eq!(Hooked::mouse_at(cx), None);
        let at = point(px(10.), px(20.));
        cx.set_global(MouseAt(1, at));
        assert_eq!(<Unhooked as Hooks>::mouse_at(cx), None);
        assert_eq!(Hooked::mouse_at(cx), Some((1, at)));
    });
}

/// A screen that turns HDR on or off, its bounds as they were, is a change
/// heard, and shows HDR as it says; the screens noticed as they were are
/// none.
#[gpui::test]
fn a_screen_turning_hdr_on_or_off_is_a_change_and_one_noticed_as_it_was_is_not(
    cx: &mut TestAppContext,
) {
    let changes = Rc::new(Cell::new(0));
    let screens = cx.update(|cx| {
        let screens = list(cx);
        remember(screens.clone(), cx);
        let changes = changes.clone();
        on_change(cx, move |_| changes.set(changes.get() + 1)).detach();
        screens
    });
    let main = screens[0].clone();
    let noticed = |hdr: &[u32], cx: &mut TestAppContext| {
        let hdr: BTreeSet<u32> = hdr.iter().copied().collect();
        cx.update(|cx| seen(screens.clone(), hdr, cx));
        cx.update(|cx| shows_hdr(&main, cx))
    };
    assert!(noticed(&[main.id], cx));
    assert_eq!(changes.get(), 1, "turned on");
    assert!(noticed(&[main.id], cx));
    assert_eq!(changes.get(), 1, "as it was");
    assert!(!noticed(&[], cx));
    assert_eq!(changes.get(), 2, "turned off");
    assert!(!noticed(&[], cx));
    assert_eq!(changes.get(), 2, "as it was");
    assert_eq!(cx.update(|cx| connected(cx)), screens);
}

/// A screen whose display says its size in pixels, as a Wayland output of
/// 3840×2160 at a scale of 2 does, shows those pixels; one that says no
/// more than its bounds, as on X11, shows those.
#[gpui::test]
fn a_screen_shows_the_pixels_its_display_says_or_else_its_bounds(cx: &mut TestAppContext) {
    let four_k = size(DevicePixels(3840), DevicePixels(2160));
    let scaled = cx.add_display_of(size(px(1920.), px(1080.)), Some(four_k));
    let plain = cx.add_display(size(px(1280.), px(720.)));
    let shown = |id: gpui::DisplayId, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let screens = list(cx);
            let screen = screens.iter().find(|screen| screen.id == u32::from(id));
            pixels(screen.unwrap(), cx)
        })
    };
    assert_eq!(shown(scaled, cx), (3840, 2160));
    assert_eq!(shown(plain, cx), (1280, 720));
}
