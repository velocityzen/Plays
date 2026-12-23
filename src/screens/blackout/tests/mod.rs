use std::time::Duration;

use gpui::{TestAppContext, VisualTestContext, point, px, size};

use super::hooks::covered;
use super::*;
use crate::settings::Save;
use crate::testing;

fn screen(screen: u32, x: f32) -> Area {
    Area {
        screen,
        bounds: Bounds::new(point(px(x), px(0.)), size(px(1000.), px(800.))),
    }
}

fn on(screen: u32, x: f32) -> Spot {
    Spot {
        screen,
        at: Some(point(px(x), px(400.))),
    }
}

#[test]
fn covers_every_screen_but_those_full_screen_and_the_one_the_mouse_shows() {
    let screens = [screen(1, 0.), screen(2, 0.), screen(3, 0.)];
    let ids =
        |covered: Vec<Area>| -> Vec<u32> { covered.iter().map(|screen| screen.screen).collect() };
    assert_eq!(
        ids(to_cover(&screens, &[], None)),
        [0u32; 0],
        "none full screen"
    );
    assert_eq!(ids(to_cover(&screens, &[on(1, 500.)], None)), [2, 3]);
    assert_eq!(
        ids(to_cover(&screens, &[on(1, 500.), on(3, 500.)], None)),
        [2],
        "full screen on two"
    );
    let mouse = Spot {
        screen: 2,
        at: None,
    };
    assert_eq!(
        ids(to_cover(&screens, &[on(1, 500.)], Some(mouse))),
        [3],
        "the mouse shows the one it is on"
    );

    // X11: monitors side by side on one screen.
    let monitors = [screen(0, 0.), screen(0, 1000.)];
    let covered = to_cover(&monitors, &[on(0, 1500.)], None);
    assert_eq!(covered, [screen(0, 0.)], "the monitor without it");
    let covered = to_cover(&monitors, &[on(0, 1000.)], None);
    assert_eq!(
        covered,
        [screen(0, 0.)],
        "a window over both, centered on their edge, is on the one right of it"
    );
}

#[test]
fn the_mouse_shows_a_screen_from_moving_or_clicking_until_it_rests() {
    let mut peek = Peek::default();
    let start = Instant::now();
    let mouse = |x: f64, busy: bool| Mouse {
        spot: Spot {
            screen: 2,
            at: None,
        },
        at: (x, 0.),
        busy,
    };
    let later = |seconds: f64| start + Duration::from_secs_f64(seconds);

    assert_eq!(peek.showing(None, start), None, "where, unknown");
    assert_eq!(peek.showing(Some(mouse(0., false)), start), None, "resting");
    assert!(
        peek.showing(Some(mouse(5., false)), later(0.1)).is_some(),
        "moved"
    );
    let rested = later(0.1) + PEEK;
    assert!(peek.showing(Some(mouse(5., false)), later(0.2)).is_some());
    assert_eq!(peek.showing(Some(mouse(5., false)), rested), None, "rested");
    assert!(
        peek.showing(Some(mouse(5., true)), rested).is_some(),
        "clicked"
    );
}

/// A screen connected while a window is full screen is covered at once,
/// and its cover goes as it does: the system says so, and Black out hears
/// it, with no wait for it to look.
#[gpui::test]
fn covers_a_screen_as_soon_as_it_connects(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|window, cx| {
        screens::watch(cx);
        watch(|_| true, cx);
        Settings::update(cx, Save::Later, |s| s.black_out_screens = true);
        window.toggle_fullscreen();
    });
    let covers = |cx: &mut VisualTestContext| -> Vec<u32> {
        cx.run_until_parked();
        let covered = cx.update(|_, cx| covered(cx));
        covered.iter().map(|area| area.screen).collect()
    };
    assert_eq!(covers(&mut cx), Vec::<u32>::new(), "the window's screen");
    let projector = cx.add_display(size(px(1280.), px(720.)));
    assert_eq!(covers(&mut cx), [u32::from(projector)], "connected");
    cx.remove_display(projector);
    assert_eq!(covers(&mut cx), Vec::<u32>::new(), "gone");
}

/// A covered screen the mouse moves on shows as Black out looks, till the
/// mouse has rested there `PEEK` by the window's clock, which only the test
/// moves; then it's covered again, not a moment before.
#[gpui::test]
fn a_screen_the_mouse_moved_on_shows_till_it_rests_by_the_windows_clock(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|window, cx| {
        screens::watch(cx);
        watch(|_| true, cx);
        Settings::update(cx, Save::Later, |s| s.black_out_screens = true);
        window.toggle_fullscreen();
    });
    let projector = u32::from(cx.add_display(size(px(1280.), px(720.))));
    let covers_after = |after: Duration, cx: &mut VisualTestContext| -> Vec<u32> {
        cx.executor().advance_clock(after);
        cx.run_until_parked();
        let covered = cx.update(|_, cx| covered(cx));
        covered.iter().map(|area| area.screen).collect()
    };
    let mouse_at = |x: f64, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            cx.global_mut::<Blackout>().native.mouse = Some(Mouse {
                spot: Spot {
                    screen: projector,
                    at: None,
                },
                at: (x, 0.),
                busy: false,
            });
        });
    };
    mouse_at(0., &mut cx);
    assert_eq!(covers_after(POLL, &mut cx), [projector], "resting");
    mouse_at(5., &mut cx);
    assert_eq!(covers_after(POLL, &mut cx), Vec::<u32>::new(), "moved");
    assert_eq!(
        covers_after(PEEK - POLL * 2, &mut cx),
        Vec::<u32>::new(),
        "a moment short of resting"
    );
    assert_eq!(covers_after(POLL * 2, &mut cx), [projector], "rested");
}
