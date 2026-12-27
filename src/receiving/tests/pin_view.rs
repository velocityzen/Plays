use gpui::{TestAppContext, VisualTestContext};

use super::takes_keyboard;
use crate::player_window::PlayerWindowHandle;
use crate::receiving::Receiving;
use crate::receiving::tests::{app, at, meanwhile, pin_shown};
use crate::testing::{click, fixture, shows, tick_and_check_started, wait_until};

#[gpui::test]
fn the_pin_shows_and_cancel_turns_the_pairing_down(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let at = at(&mut cx);
    let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Den")).unwrap();
    let pin = pin_shown(&mut cx);
    let window = cx.update(|_, cx| Receiving::pin_window(cx)).unwrap();
    let mut shown = VisualTestContext::from_window(window.into(), &cx);
    shown.run_until_parked();
    assert!(shows(&mut shown, "receiving-pin"));

    click(&mut shown, "receiving-pin-cancel");
    assert!(meanwhile(&mut cx, move || pairing.finish(&pin)).is_err());
    wait_until(&mut cx, |cx| {
        cx.update(|cx| Receiving::pin_window(cx).is_none())
    });
    assert!(!cx.update(|_, cx| cx.windows().contains(&window.into())));
    assert!(cx.update(|_, cx| Receiving::paired(cx)).is_empty());
}

/// Asked for as something plays here, it opens all the same, but leaves
/// the keyboard to that.
#[gpui::test]
fn it_leaves_the_keyboard_to_what_plays(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    // Not from within the window, which what plays is looked for in.
    let takes = |cx: &VisualTestContext| TestAppContext::update(cx, |cx| takes_keyboard(cx));
    assert!(takes(&cx));
    let window = cx.windows().into_iter().find_map(PlayerWindowHandle::of);
    let window = window.unwrap();
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx);
        })
        .unwrap();
    wait_until(&mut cx, |cx| tick_and_check_started(window, 1, cx));
    let blocks = window.read_with(&cx, |player_window, _| player_window.all_blocks());
    let block = blocks.unwrap().remove(0);
    for playing in [true, false] {
        block.update(&mut cx, |block, _| {
            if playing {
                block.play();
            } else {
                block.pause();
            }
        });
        assert_eq!(takes(&cx), !playing);
        let at = at(&mut cx);
        let pairing = meanwhile(&mut cx, move || peers::pair(&[at], "Den")).unwrap();
        pin_shown(&mut cx);
        drop(pairing);
        wait_until(&mut cx, |cx| {
            cx.update(|cx| Receiving::pin_window(cx).is_none())
        });
    }
}

/// The text drawn in what `selector` tags, a line each, as it reads.
fn text_in(cx: &mut VisualTestContext, selector: &'static str) -> String {
    let bounds = cx.debug_bounds(selector).expect("drawn");
    crate::testing::painted(cx)
        .into_iter()
        .filter(|(_, at)| bounds.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

#[gpui::test]
fn it_names_the_plays_that_asks_as_it_says_or_another_where_it_says_none(cx: &mut TestAppContext) {
    let (_, mut cx) = app(cx, true);
    let at = at(&mut cx);
    for (said, shown) in [("Den", "Den"), (" ", "Another Plays")] {
        let pairing = meanwhile(&mut cx, move || peers::pair(&[at], said)).unwrap();
        pin_shown(&mut cx);
        let window = cx.update(|_, cx| Receiving::pin_window(cx)).unwrap();
        let mut window = VisualTestContext::from_window(window.into(), &cx);
        window.run_until_parked();
        let title = text_in(&mut window, "receiving-pin-title");
        assert_eq!(title, format!("Pair with {shown}"), "{said:?}");
        let asks = text_in(&mut window, "receiving-pin-asks");
        assert_eq!(
            asks,
            format!("{shown} asks to cast here. Type this PIN on it."),
            "{said:?}"
        );

        // It goes, as a cancel has the next wait.
        drop(pairing);
        wait_until(&mut cx, |cx| {
            cx.update(|cx| Receiving::pin_window(cx).is_none())
        });
    }
}
