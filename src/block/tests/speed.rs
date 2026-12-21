use super::*;
use media::tempo::MAX_SPEED;

fn labels(reel: &Reel) -> Vec<&str> {
    reel.rows.iter().map(|row| row.label.as_str()).collect()
}

/// ] and [ roll a reel of the speeds that stops at either end.
#[test]
fn the_speed_reel_lists_the_speeds_and_has_ends() {
    let reel = speed_reel(1.5, Roll::Forward);
    assert_eq!(
        labels(&reel),
        [
            "0.25×", "0.5×", "0.75×", "1×", "1.25×", "1.5×", "1.75×", "2×", "3×", "4×"
        ]
    );
    assert_eq!((reel.at, reel.roll, reel.ends), (5, Roll::Forward, true));
    assert_eq!(speed_reel(MAX_SPEED, Roll::Still).at, SPEEDS.len() - 1);
    assert_eq!(speed_reel(f64::from(1.25f32), Roll::Still).at, 4);
}

/// A speed set that isn't one of them shows among them, where it goes.
#[test]
fn the_speed_reel_takes_in_a_speed_between() {
    let reel = speed_reel(f64::from(1.1f32), Roll::Still);
    assert_eq!(reel.rows.len(), SPEEDS.len() + 1);
    assert_eq!(reel.at, 4);
    assert_eq!(labels(&reel)[3..6], ["1×", "1.1×", "1.25×"]);
}

/// Cast to a device that plays at its own speed, a block plays on at its
/// own, says why, and tells the device nothing of it.
#[gpui::test]
fn cast_to_a_tv_a_block_keeps_its_speed_and_says_why(cx: &mut gpui::TestAppContext) {
    use std::sync::Arc;

    use crate::block::osd::Osd;
    use crate::cast::fake::{Call, FakeTarget};
    use crate::cast::{Casting, Shows};
    use crate::testing::{self, fixture};

    let (window, mut cx) = testing::start(cx);
    let fake = FakeTarget::default();
    let tv = fake.add("Living Room", Shows::Video);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(fake.clone())])));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    block.update(&mut cx, |block, cx| block.cast_to(Some(tv.clone()), cx));
    testing::wait_until(&mut cx, |_| !fake.screen(&tv).lock().calls.is_empty());
    block.update(&mut cx, |block, cx| block.change_speed(true, cx));
    cx.run_until_parked();
    let (speed, noted) = block.read_with(&cx, |block, _| {
        let noted = block.osd().map(|(osd, _)| match osd {
            Osd::Text(text) => text.to_string(),
            Osd::Reel(_) => "a reel".into(),
        });
        (block.speed(), noted)
    });
    assert_eq!(speed, 1.0);
    assert_eq!(noted.as_deref(), Some("Living Room plays at its own speed"));
    let calls = fake.screen(&tv).lock().calls.clone();
    assert!(
        !calls.iter().any(|call| matches!(call, Call::Played(_))),
        "{calls:?}"
    );
}
