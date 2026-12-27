use std::time::Duration;

use gpui::TestAppContext;
use hegel::TestCase;
use hegel::generators as gs;

use super::{Burst, FALL, HIT, MOST, RUB, SliderEffects, Sparkle};
use crate::motion;
use crate::testing::set_up;
use crate::theme::motion::{SPARKS, SPARKS_EVERY, TRACK_WAVE};

fn bursts(effects: &SliderEffects) -> Vec<Burst> {
    effects.0.borrow().bursts.clone()
}

/// The sparkles of the last burst, halfway through their time.
fn halfway(effects: &SliderEffects) -> Vec<Sparkle> {
    let last = *bursts(effects).last().expect("a burst");
    last.sparkles(0.5).collect()
}

#[gpui::test]
fn sparkles_fly_back_to_where_what_moves_came_from(cx: &mut TestAppContext) {
    cx.update(set_up);
    cx.update(|cx| {
        let effects = SliderEffects::default();
        effects.hit(0.5, 0.1, cx);
        let sparkles = halfway(&effects);
        assert_eq!(sparkles.len(), HIT as usize);
        assert!(sparkles.iter().all(|sparkle| sparkle.right < 0.));
        effects.hit(0.5, -0.1, cx);
        assert!(halfway(&effects).iter().all(|sparkle| sparkle.right > 0.));
        assert_eq!(bursts(&effects).len(), 2);
        let looks = bursts(&effects).iter().map(|burst| burst.seed).max();
        assert_eq!(looks, Some(2), "each its own");

        let effects = SliderEffects::default();
        effects.rub(0.5, -0.01, cx);
        let sparkles = halfway(&effects);
        assert_eq!(sparkles.len(), RUB as usize);
        assert!(sparkles.iter().all(|sparkle| sparkle.right > 0.));
    });
}

#[gpui::test]
fn what_did_not_move_throws_no_sparkles(cx: &mut TestAppContext) {
    cx.update(set_up);
    cx.update(|cx| {
        let effects = SliderEffects::default();
        effects.hit(0.5, 0., cx);
        effects.rub(0.5, 0., cx);
        assert!(bursts(&effects).is_empty());
        assert!(!effects.is_running(crate::now(cx)));
    });
}

#[gpui::test]
fn a_drag_throws_them_now_and_then_however_often_the_mouse_moves(cx: &mut TestAppContext) {
    cx.update(set_up);
    let effects = SliderEffects::default();
    for _ in 0..5 {
        cx.update(|cx| effects.rub(0.5, 0.01, cx));
    }
    assert_eq!(bursts(&effects).len(), 1);
    // However long it's dragged, those over go, and there are never too many.
    for _ in 0..100 {
        cx.executor().advance_clock(SPARKS_EVERY);
        cx.update(|cx| effects.rub(0.5, 0.01, cx));
        assert!(bursts(&effects).len() <= MOST);
    }
    assert!(bursts(&effects).len() > 1);
    cx.executor().advance_clock(SPARKS);
    cx.update(|cx| effects.rub(0.5, 0.01, cx));
    assert_eq!(bursts(&effects).len(), 1);
}

#[gpui::test]
fn they_run_for_their_time_and_no_longer(cx: &mut TestAppContext) {
    cx.update(set_up);
    let runs = |effects: &SliderEffects, cx: &mut TestAppContext| {
        cx.update(|cx| effects.is_running(crate::now(cx)))
    };
    let ms = Duration::from_millis(1);
    let effects = SliderEffects::default();
    assert!(!runs(&effects, cx));
    cx.update(|cx| effects.hit(0.5, 1., cx));
    cx.executor().advance_clock(SPARKS - ms);
    assert!(runs(&effects, cx));
    cx.executor().advance_clock(ms);
    assert!(!runs(&effects, cx));

    cx.update(|cx| effects.wave(0.2, 0.8, cx));
    cx.executor().advance_clock(TRACK_WAVE - ms);
    assert!(runs(&effects, cx));
    cx.executor().advance_clock(ms);
    assert!(!runs(&effects, cx));
}

#[gpui::test]
fn with_motion_reduced_nothing_starts(cx: &mut TestAppContext) {
    cx.update(set_up);
    cx.update(|cx| {
        motion::set_reduced(true, cx);
        let effects = SliderEffects::default();
        effects.hit(0.5, 1., cx);
        effects.rub(0.5, 1., cx);
        effects.wave(0.2, 0.8, cx);
        assert!(!effects.is_running(crate::now(cx)));
        assert!(effects.0.borrow().wave.is_none());

        motion::set_reduced(false, cx);
        effects.wave(0.2, 0.8, cx);
        assert!(effects.is_running(crate::now(cx)));
    });
}

fn share(tc: &TestCase) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(0.).max_value(1.))
}

/// Whatever a burst looks like, its sparkles stay on their side, and near,
/// and fade away.
#[hegel::test]
fn sparkles_stay_near_and_on_their_side(tc: TestCase) {
    let way = if tc.draw(gs::booleans()) { 1. } else { -1. };
    let burst = Burst {
        at: share(&tc),
        way,
        sparkles: tc.draw(gs::integers::<u32>().max_value(HIT)),
        seed: tc.draw(gs::integers::<u32>()),
        started: std::time::Instant::now(),
    };
    let age = share(&tc);
    let sparkles: Vec<Sparkle> = burst.sparkles(age).collect();
    assert_eq!(sparkles.len(), burst.sparkles as usize);
    for sparkle in sparkles {
        assert!(sparkle.right * way >= 0., "{sparkle:?}");
        assert!(sparkle.right.abs() <= 1. && sparkle.down.abs() <= 1. + FALL);
        assert!((0. ..=1.).contains(&sparkle.size), "{sparkle:?}");
        assert!((0. ..=1.).contains(&sparkle.opacity), "{sparkle:?}");
    }
}
