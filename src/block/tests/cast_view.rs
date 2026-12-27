use gpui::{TestAppContext, px, size};

use crate::testing::{self, fixture};

#[gpui::test]
fn the_cast_button_says_nothing_over_its_menu(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    // A second screen to play on, so the button shows.
    cx.add_display(size(px(2560.), px(1440.)));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let view = (window.view())
        .read_with(&cx, |view, _| view.views()[0].clone())
        .unwrap();
    testing::assert_tooltip_hidden_over_menu(
        &mut cx,
        "cast",
        "screen-0",
        &["Play On"],
        |cx, open| {
            view.update(cx, |view, cx| {
                view.controls.cast_menu.set_open(open, cx);
                cx.notify();
            });
            cx.run_until_parked();
        },
    );
}

/// Another Plays is listed by its name, with "Plays" beside it, as an
/// AirPlay device is with "AirPlay": what it can do shows in Settings,
/// though it can do everything.
#[gpui::test]
fn another_plays_is_listed_by_its_name_and_plays_alone(cx: &mut TestAppContext) {
    use std::sync::Arc;

    use peers::fake::Fake;
    use peers::{Capabilities, Codec, Hdr};

    use crate::cast::plays::PlaysTarget;
    use crate::cast::{Casting, PlaysPairings};
    use crate::files::Folder;

    let (window, mut cx) = testing::start(cx);
    let fake = Fake::start();
    let everything = Capabilities {
        decodes: Codec::ALL.into(),
        hdr: Hdr::ALL.into(),
        screen: Some((3840, 2160)),
        channels: Some(8),
    };
    let pairings = Arc::new(PlaysPairings::load(&Folder::default(), None));
    let target = PlaysTarget::with(vec![fake.peer("PlayCast", everything)], pairings);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(target)])));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let view = (window.view())
        .read_with(&cx, |view, _| view.views()[0].clone())
        .unwrap();
    view.update(&mut cx, |view, cx| {
        view.controls.cast_menu.set_open(true, cx);
        cx.notify();
    });
    cx.run_until_parked();
    let row = testing::find(&mut cx, "cast-0");
    let said: Vec<_> = testing::painted(&mut cx)
        .into_iter()
        .filter(|(_, bounds)| row.contains(&bounds.center()))
        .map(|(text, _)| text.to_string())
        .collect();
    assert_eq!(said, ["PlayCast", "Plays"]);
}
