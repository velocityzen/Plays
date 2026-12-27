use std::time::{Duration, Instant};

use gpui::TestAppContext;

use super::{Crossfade, Fade, Fades, faded};
use crate::theme::motion::{FADE_IN, FADE_OUT};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

/// All the way in or out over its time that way, and, turned back
/// partway, back at that way's pace from where it got to.
#[test]
fn it_fades_in_and_out_each_at_its_own_pace() {
    let ms = Duration::from_millis;
    assert!(near(faded(0., true, ms(50), ms(100)), 0.5));
    assert_eq!(faded(0., true, ms(200), ms(100)), 1.);
    assert!(near(faded(1., false, ms(100), ms(400)), 0.75));
    assert_eq!(faded(0.5, false, ms(200), ms(400)), 0.);

    let fades = Fades {
        fade_in: ms(100),
        fade_out: ms(400),
    };
    let mut fade = Fade::default();
    let start = Instant::now();
    assert_eq!(fade.at(start), 0., "gone till shown");
    assert!(!fade.is_fading(start) && !fade.is_shown());
    fade.show(true, start, fades);
    assert!(fade.is_shown());
    assert!(fade.is_fading(start + ms(25)));
    assert!(near(fade.at(start + ms(50)), 0.5));
    fade.show(false, start + ms(50), fades);
    assert!(
        near(fade.at(start + ms(150)), 0.25),
        "out from halfway, slower"
    );
    assert_eq!(fade.at(start + ms(250)), 0.);
    assert!(!fade.is_fading(start + ms(250)));
    fade.show(true, start + ms(250), fades);
    assert_eq!(fade.at(start + ms(350)), 1.);
    assert!(!fade.is_fading(start + ms(350)));
    assert_eq!(Fade::new(true).at(start), 1., "in from the first");
    assert_eq!(Fade::new(false).at(start), 0.);

    let mut fade = Fade::default();
    fade.show(true, start, fades);
    fade.show(true, start + ms(50), Fades::both(Duration::from_secs(60)));
    assert_eq!(fade.at(start + ms(100)), 1., "shown again, at its pace");
}

/// With no time to take, it's all the way in or out at once, and stays so
/// however long later ones take.
#[test]
fn with_no_time_it_shows_and_hides_at_once() {
    let mut fade = Fade::default();
    let now = Instant::now();
    fade.show(true, now, Fades::NONE);
    assert_eq!(fade.at(now), 1.);
    assert!(!fade.is_fading(now));
    fade.show(true, now, Fades::both(Duration::from_secs(60)));
    assert_eq!(fade.at(now), 1., "showing already");
    fade.show(false, now, Fades::NONE);
    assert_eq!(fade.at(now), 0.);
}

/// The app's panels come quicker than they go, its tooltips too, which
/// gpui fades; at once till set, and in tests, unless a test of fading
/// sets them.
#[gpui::test]
fn the_apps_fades_are_quicker_in_than_out(cx: &mut TestAppContext) {
    assert_eq!(
        Fades::UI,
        Fades {
            fade_in: FADE_IN,
            fade_out: FADE_OUT
        }
    );
    assert!(FADE_IN < FADE_OUT);
    let set = |cx: &mut TestAppContext| cx.update(|cx| (Fades::get(cx), cx.tooltip_fades()));
    let zero = Duration::ZERO;
    assert_eq!(set(cx), (Fades::NONE, (zero, zero)), "at once till set");
    cx.update(|cx| Fades::UI.set(cx));
    assert_eq!(set(cx), (Fades::UI, (FADE_IN, FADE_OUT)), "tooltips too");
    cx.update(crate::testing::set_up);
    assert_eq!(set(cx), (Fades::NONE, (zero, zero)), "at once in tests");
}

/// Without a test's hooks, the app's fades are `UI`, whatever a test set,
/// and setting `UI` keeps nothing.
#[gpui::test]
fn without_a_tests_hooks_the_apps_fades_are_the_uis(cx: &mut TestAppContext) {
    use super::Hooks;
    use test_hooks::Unhooked;

    cx.update(|cx| {
        <Unhooked as Hooks>::set(Fades::UI, cx);
        assert!(!cx.has_global::<Fades>(), "kept");
        assert_eq!(<Unhooked as Hooks>::get(cx), Fades::UI);
        Fades::NONE.set(cx);
        assert_eq!(<Unhooked as Hooks>::get(cx), Fades::UI);
    });
}

/// Without a test's hooks, fades other than `UI` are set only by mistake.
#[gpui::test]
#[should_panic(expected = "only tests fade otherwise")]
#[cfg_attr(not(debug_assertions), ignore = "checked in a debug build")]
fn without_a_tests_hooks_other_fades_are_a_mistake(cx: &mut TestAppContext) {
    use super::Hooks;
    use test_hooks::Unhooked;

    cx.update(|cx| <Unhooked as Hooks>::set(Fades::NONE, cx));
}

/// What `crossfade` shows at `now`, from the bottom up, and how far in each
/// is, in hundredths.
fn shown(crossfade: &Crossfade<char>, now: Instant) -> Vec<(char, i32)> {
    let hundredths = |by: f32| (by * 100.).round() as i32;
    let at = crossfade.at(now);
    at.map(|(&shown, by)| (shown, hundredths(by))).collect()
}

/// The first shows at once; each after it fades in over the one before,
/// which goes once it's covered.
#[test]
fn one_fades_in_over_the_other_which_goes_once_covered() {
    let ms = Duration::from_millis;
    let start = Instant::now();
    let mut crossfade = Crossfade::default();
    assert_eq!((shown(&crossfade, start), crossfade.last()), (vec![], None));
    assert!(!crossfade.is_fading(start));
    crossfade.show('a', start, ms(100));
    assert_eq!(shown(&crossfade, start), [('a', 100)], "at once");
    assert!(!crossfade.is_fading(start));

    crossfade.show('b', start, ms(100));
    assert_eq!(crossfade.last(), Some(&'b'));
    assert_eq!(shown(&crossfade, start + ms(25)), [('a', 100), ('b', 25)]);
    assert!(crossfade.is_fading(start + ms(25)));
    assert!(crossfade.take_covered(start + ms(25)).is_empty());
    assert!(!crossfade.is_fading(start + ms(100)));
    assert_eq!(crossfade.take_covered(start + ms(100)), ['a']);
    assert_eq!(shown(&crossfade, start + ms(100)), [('b', 100)]);
    assert_eq!(crossfade.take(), ['b']);
    assert_eq!(crossfade.last(), None);
}

/// Another shown before the last is all the way in fades in over both, as
/// far as they were, so nothing jumps; with no time, it covers them at once.
#[test]
fn another_midway_fades_in_over_both_as_they_are() {
    let ms = Duration::from_millis;
    let start = Instant::now();
    let mut crossfade = Crossfade::default();
    crossfade.show('a', start, ms(100));
    crossfade.show('b', start, ms(100));
    crossfade.show('c', start + ms(50), ms(100));
    let midway = start + ms(50);
    assert_eq!(shown(&crossfade, midway), [('a', 100), ('b', 50), ('c', 0)]);
    let covered = start + ms(100);
    assert_eq!(crossfade.take_covered(covered), ['a'], "under b, all in");
    assert_eq!(shown(&crossfade, covered), [('b', 100), ('c', 50)]);

    crossfade.show('d', covered, Duration::ZERO);
    assert!(!crossfade.is_fading(covered));
    assert_eq!(crossfade.take_covered(covered), ['b', 'c']);
    assert_eq!(shown(&crossfade, covered), [('d', 100)]);
}
